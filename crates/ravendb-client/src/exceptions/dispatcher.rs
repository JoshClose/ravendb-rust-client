//! Port of `Raven.Client/Exceptions/ExceptionDispatcher.cs`: turns the server's JSON error
//! bodies into [`Error`] values.
//!
//! The server answers failed requests with a body like
//! `{"Url":"…","Type":"Raven.Client.Exceptions.Database.DatabaseDoesNotExistException","Message":"…","Error":"…"}`.
//! [`throw`] reads it the way C#'s `ExceptionDispatcher.Throw` does (for error statuses the
//! command can't handle) and [`get`] the way `ExceptionDispatcher.Get` does (for failed
//! nodes during failover).

use super::{ConcurrencyViolation, Error};
use crate::http::{RavenResponse, status_code_name};
use http::StatusCode;
use serde::Deserialize;
use serde_json::Value;

/// Port of `ExceptionDispatcher.ExceptionSchema`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct ExceptionSchema {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(rename = "Type", default)]
    pub type_name: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// A schema whose required fields are all present (`GetExceptionSchema` succeeded).
struct ValidSchema {
    type_name: String,
    message: String,
    error: String,
}

/// Port of `ExceptionDispatcher.Get(ExceptionSchema, HttpStatusCode, …)`, used for the errors
/// recorded per failed node.
pub(crate) fn get(schema: ExceptionSchema, status: StatusCode) -> Error {
    let message = schema.message.unwrap_or_default();
    let type_name = schema.type_name.unwrap_or_default();

    if status == StatusCode::CONFLICT {
        if type_name.contains("DocumentConflictException") {
            return Error::DocumentConflict {
                message,
                doc_id: None,
                largest_etag: 0,
            };
        }
        return Error::Concurrency {
            message,
            id: None,
            expected_change_vector: None,
            actual_change_vector: None,
        };
    }

    // C# throws the same error for different status codes: GatewayTimeout, RequestTimeout,
    // BadGateway and ServiceUnavailable.
    let error = format!(
        "{}\nThe server at {} responded with status code: {}.",
        schema.error.unwrap_or_default(),
        schema.url.unwrap_or_default(),
        status_code_name(status)
    );
    from_type_name(&type_name, error.clone()).unwrap_or(Error::Server {
        type_name,
        message: error,
        status,
    })
}

/// Port of `ExceptionDispatcher.Get(BlittableJsonReaderObject, HttpStatusCode, …)`: parses
/// the body, maps it with [`get`] and fills the type-specific fields.
pub(crate) fn get_from_json(body: &[u8], status: StatusCode, url: &str) -> Error {
    let json: Value = match serde_json::from_slice(body) {
        Ok(json) => json,
        Err(_) => {
            return get(
                ExceptionSchema {
                    url: Some(url.to_owned()),
                    type_name: Some("Unparsable Server Response".to_owned()),
                    message: Some("Got unrecognized response from the server".to_owned()),
                    error: Some(String::from_utf8_lossy(body).into_owned()),
                },
                status,
            );
        }
    };
    let schema: ExceptionSchema = serde_json::from_value(json.clone()).unwrap_or_default();
    let mut error = get(schema, status);
    fill_exception(&mut error, &json);
    error
}

/// Port of `ExceptionDispatcher.Throw`: reads an error response and returns the error the
/// command fails with.
pub(crate) async fn throw(response: RavenResponse) -> Error {
    let status = response.status();
    match response.bytes().await {
        Ok(body) => from_response_body(status, &body),
        Err(error) => error,
    }
}

/// The synchronous part of [`throw`], once the body has been read.
pub(crate) fn from_response_body(status: StatusCode, body: &[u8]) -> Error {
    let json: Value = match serde_json::from_slice(body) {
        Ok(json) => json,
        Err(e) => {
            return Error::InvalidOperation {
                message: format!(
                    "Cannot parse the '{}' response. Content: {} ({e})",
                    status_code_name(status),
                    String::from_utf8_lossy(body)
                ),
            };
        }
    };
    let schema = match exception_schema(status, &json) {
        Ok(schema) => schema,
        Err(error) => return error,
    };

    if status == StatusCode::CONFLICT {
        return conflict(&schema, &json);
    }

    let mut error = match from_type_name(&schema.type_name, schema.error.clone()) {
        Some(error) => error,
        // C#: RavenException.Generic(schema.Error, json) for unknown types, or a
        // RavenException wrapping a non-Raven type such as System.ArgumentException.
        None => Error::Server {
            type_name: schema.type_name,
            message: schema.error,
            status,
        },
    };
    fill_exception(&mut error, &json);
    error
}

/// Port of `GetExceptionSchema`: `Message`, `Error` and `Type` must all be present.
fn exception_schema(status: StatusCode, json: &Value) -> Result<ValidSchema, Error> {
    let schema: ExceptionSchema = match serde_json::from_value(json.clone()) {
        Ok(schema) => schema,
        Err(e) => {
            return Err(Error::InvalidOperation {
                message: format!(
                    "Cannot deserialize the {} response. JSON: {json} ({e})",
                    status_code_name(status)
                ),
            });
        }
    };
    let missing = |property: &str| Error::BadResponse {
        message: format!(
            "After deserialization the {} response property '{property}' is null. JSON: {json}",
            status_code_name(status)
        ),
    };
    Ok(ValidSchema {
        message: schema.message.ok_or_else(|| missing("Message"))?,
        error: schema.error.ok_or_else(|| missing("Error"))?,
        type_name: schema.type_name.ok_or_else(|| missing("Type"))?,
    })
}

/// Port of `ThrowConflict`.
fn conflict(schema: &ValidSchema, json: &Value) -> Error {
    let string = |name: &str| json.get(name).and_then(Value::as_str).map(str::to_owned);

    if schema.type_name.contains("DocumentConflictException") {
        // Port of DocumentConflictException.From(json).
        let missing = |name: &str| Error::InvalidData {
            message: format!(
                "Expected to find property named {name} in the exception received from the server, but didn't find it. This is probably a bug and should be reported."
            ),
            source: None,
        };
        let Some(doc_id) = string("DocId") else {
            return missing("DocId");
        };
        let Some(message) = string("Message") else {
            return missing("Message");
        };
        let Some(largest_etag) = json.get("LargestEtag").and_then(Value::as_i64) else {
            return missing("LargestEtag");
        };
        return Error::DocumentConflict {
            message,
            doc_id: Some(doc_id),
            largest_etag,
        };
    }

    if schema
        .type_name
        .contains("ClusterTransactionConcurrencyException")
    {
        let concurrency_violations = json
            .get("ConcurrencyViolations")
            .and_then(Value::as_array)
            .map(|violations| {
                violations
                    .iter()
                    .filter_map(|v| ConcurrencyViolation::deserialize(v).ok())
                    .collect()
            })
            .unwrap_or_default();
        return Error::ClusterTransactionConcurrency {
            message: schema.message.clone(),
            id: string("Id"),
            expected_change_vector: string("ExpectedChangeVector"),
            actual_change_vector: string("ActualChangeVector"),
            concurrency_violations,
        };
    }

    // C# also attaches `new RavenException(schema.Error)` as the inner exception.
    Error::Concurrency {
        message: schema.message.clone(),
        id: string("Id"),
        expected_change_vector: string("ExpectedChangeVector"),
        actual_change_vector: string("ActualChangeVector"),
    }
}

/// Port of `FillException`: copies the type-specific properties of the error body.
fn fill_exception(error: &mut Error, json: &Value) {
    let string = |name: &str| json.get(name).and_then(Value::as_str).map(str::to_owned);
    match error {
        Error::IndexCompilation {
            index_definition_property,
            problematic_text,
            ..
        } => {
            *index_definition_property = string("IndexDefinitionProperty");
            *problematic_text = string("ProblematicText");
        }
        Error::RavenTimeout {
            fail_immediately, ..
        } => {
            *fail_immediately = json
                .get("FailImmediately")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        }
        Error::BackupAlreadyRunning {
            operation_id,
            node_tag,
            ..
        } => {
            *operation_id = json.get("OperationId").and_then(Value::as_i64);
            *node_tag = string("NodeTag");
        }
        Error::LicenseLimit { limit_type, .. } => {
            *limit_type = string("LimitType");
        }
        _ => {}
    }
}

/// Port of `ExceptionDispatcher.GetType` plus `Activator.CreateInstance`: maps a .NET type
/// name from the server to the variant with the given message. `None` for types without a
/// variant (including non-Raven types such as `System.ArgumentException`).
pub(crate) fn from_type_name(type_name: &str, message: String) -> Option<Error> {
    let error = match type_name {
        "Raven.Client.Exceptions.BadRequestException" => Error::BadRequest { message },
        "Raven.Client.Exceptions.BadResponseException" => Error::BadResponse { message },
        "Raven.Client.Exceptions.ClientVersionMismatchException" => {
            Error::ClientVersionMismatch { message }
        }
        "Raven.Client.Exceptions.ClusterTransactionConcurrencyException" => {
            Error::ClusterTransactionConcurrency {
                message,
                id: None,
                expected_change_vector: None,
                actual_change_vector: None,
                concurrency_violations: Vec::new(),
            }
        }
        "Raven.Client.Exceptions.CompareExchangeInvalidKeyException" => {
            Error::CompareExchangeInvalidKey { message }
        }
        "Raven.Client.Exceptions.CompareExchangeKeyTooBigException" => {
            Error::CompareExchangeKeyTooBig { message }
        }
        "Raven.Client.Exceptions.ConcurrencyException" => Error::Concurrency {
            message,
            id: None,
            expected_change_vector: None,
            actual_change_vector: None,
        },
        "Raven.Client.Exceptions.InvalidNetworkTopologyException" => {
            Error::InvalidNetworkTopology { message }
        }
        "Raven.Client.Exceptions.InvalidQueryException" => Error::InvalidQuery { message },
        "Raven.Client.Exceptions.LegacyReplicationViolationException" => {
            Error::LegacyReplicationViolation { message }
        }
        "Raven.Client.Exceptions.RavenTimeoutException" => Error::RavenTimeout {
            message,
            fail_immediately: false,
        },
        "Raven.Client.Exceptions.ReplicationHubNotFoundException" => {
            Error::ReplicationHubNotFound { message }
        }
        "Raven.Client.Exceptions.RequestedNodeUnavailableException" => {
            Error::RequestedNodeUnavailable { message }
        }
        "Raven.Client.Exceptions.AllTopologyNodesDownException" => Error::AllTopologyNodesDown {
            message,
            failed_topology: None,
            inner: Vec::new(),
        },
        "Raven.Client.Exceptions.UnsuccessfulRequestException" => Error::UnsuccessfulRequest {
            message,
            source: None,
        },
        "Raven.Client.Exceptions.Changes.ChangeProcessingException" => {
            Error::ChangeProcessing { message }
        }
        "Raven.Client.Exceptions.Cluster.CommandExecutionException" => {
            Error::CommandExecution { message }
        }
        "Raven.Client.Exceptions.Cluster.NoLeaderException" => Error::NoLeader { message },
        "Raven.Client.Exceptions.Cluster.NodeIsPassiveException" => {
            Error::NodeIsPassive { message }
        }
        "Raven.Client.Exceptions.Commercial.LicenseActivationException" => {
            Error::LicenseActivation { message }
        }
        "Raven.Client.Exceptions.Commercial.LicenseLimitException" => Error::LicenseLimit {
            message,
            limit_type: None,
        },
        "Raven.Client.Exceptions.Commercial.PortInUseException" => Error::PortInUse { message },
        "Raven.Client.Exceptions.Corax.NotImplementedInCoraxException" => {
            Error::NotImplementedInCorax { message }
        }
        "Raven.Client.Exceptions.Corax.NotSupportedInCoraxException" => {
            Error::NotSupportedInCorax { message }
        }
        "Raven.Client.Exceptions.Database.BackupAlreadyRunningException" => {
            Error::BackupAlreadyRunning {
                message,
                operation_id: None,
                node_tag: None,
            }
        }
        "Raven.Client.Exceptions.Database.DatabaseConcurrentLoadTimeoutException" => {
            Error::DatabaseConcurrentLoadTimeout { message }
        }
        "Raven.Client.Exceptions.Database.DatabaseDisabledException" => {
            Error::DatabaseDisabled { message }
        }
        "Raven.Client.Exceptions.Database.DatabaseDoesNotExistException" => {
            Error::DatabaseDoesNotExist { message }
        }
        "Raven.Client.Exceptions.Database.DatabaseIdleException" => Error::DatabaseIdle { message },
        "Raven.Client.Exceptions.Database.DatabaseLoadFailureException" => {
            Error::DatabaseLoadFailure { message }
        }
        "Raven.Client.Exceptions.Database.DatabaseLoadTimeoutException" => {
            Error::DatabaseLoadTimeout { message }
        }
        "Raven.Client.Exceptions.Database.DatabaseNotRelevantException" => {
            Error::DatabaseNotRelevant { message }
        }
        "Raven.Client.Exceptions.Database.DatabaseRestoringException" => {
            Error::DatabaseRestoring { message }
        }
        "Raven.Client.Exceptions.Database.DatabaseSchemaErrorException" => {
            Error::DatabaseSchemaError { message }
        }
        "Raven.Client.Exceptions.Documents.Analyzers.AnalyzerDoesNotExistException" => {
            Error::AnalyzerDoesNotExist { message }
        }
        "Raven.Client.Exceptions.Documents.Attachments.AttachmentDoesNotExistException" => {
            Error::AttachmentDoesNotExist { message }
        }
        "Raven.Client.Exceptions.Documents.Attachments.InvalidAttachmentRangeException" => {
            Error::InvalidAttachmentRange { message }
        }
        "Raven.Client.Exceptions.Documents.BulkInsert.BulkInsertAbortedException" => {
            Error::BulkInsertAborted { message }
        }
        "Raven.Client.Exceptions.Documents.BulkInsert.BulkInsertInvalidOperationException" => {
            Error::BulkInsertInvalidOperation { message }
        }
        "Raven.Client.Exceptions.Documents.BulkInsert.BulkInsertProtocolViolationException" => {
            Error::BulkInsertProtocolViolation { message }
        }
        "Raven.Client.Exceptions.Documents.Compilation.AnalyzerCompilationException" => {
            Error::AnalyzerCompilation { message }
        }
        "Raven.Client.Exceptions.Documents.Compilation.IndexCompilationException" => {
            Error::IndexCompilation {
                message,
                index_definition_property: None,
                problematic_text: None,
            }
        }
        "Raven.Client.Exceptions.Documents.Compilation.SorterCompilationException" => {
            Error::SorterCompilation { message }
        }
        "Raven.Client.Exceptions.Documents.Counters.CounterOverflowException" => {
            Error::CounterOverflow { message }
        }
        "Raven.Client.Exceptions.Documents.DocumentCollectionMismatchException" => {
            Error::DocumentCollectionMismatch { message }
        }
        "Raven.Client.Exceptions.Documents.DocumentConflictException" => Error::DocumentConflict {
            message,
            doc_id: None,
            largest_etag: 0,
        },
        "Raven.Client.Exceptions.Documents.DocumentDoesNotExistException" => {
            Error::DocumentDoesNotExist { message }
        }
        "Raven.Client.Exceptions.Documents.Indexes.IndexAlreadyExistException" => {
            Error::IndexAlreadyExist { message }
        }
        "Raven.Client.Exceptions.Documents.Indexes.IndexCompactionInProgressException" => {
            Error::IndexCompactionInProgress { message }
        }
        "Raven.Client.Exceptions.Documents.Indexes.IndexCreationException" => {
            Error::IndexCreation { message }
        }
        "Raven.Client.Exceptions.Documents.Indexes.IndexDeletionException" => {
            Error::IndexDeletion { message }
        }
        "Raven.Client.Exceptions.Documents.Indexes.IndexDoesNotExistException" => {
            Error::IndexDoesNotExist { message }
        }
        "Raven.Client.Exceptions.Documents.Indexes.IndexInvalidException" => {
            Error::IndexInvalid { message }
        }
        "Raven.Client.Exceptions.Documents.Indexes.PendingRollingIndexException" => {
            Error::PendingRollingIndex { message }
        }
        "Raven.Client.Exceptions.Documents.Patching.JavaScriptException" => {
            Error::JavaScript { message }
        }
        "Raven.Client.Exceptions.Documents.Patching.JavaScriptParseException" => {
            Error::JavaScriptParse { message }
        }
        "Raven.Client.Exceptions.Documents.Revisions.RevisionsDisabledException" => {
            Error::RevisionsDisabled { message }
        }
        "Raven.Client.Exceptions.Documents.Session.NonUniqueObjectException" => {
            Error::NonUniqueObject { message }
        }
        "Raven.Client.Exceptions.Documents.Sorters.SorterDoesNotExistException" => {
            Error::SorterDoesNotExist { message }
        }
        "Raven.Client.Exceptions.Documents.Subscriptions.DocumentUnderActiveMigrationException" => {
            Error::DocumentUnderActiveMigration { message }
        }
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriberErrorException" => {
            Error::SubscriberError { message }
        }
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionChangeVectorUpdateConcurrencyException" => {
            Error::SubscriptionChangeVectorUpdateConcurrency { message }
        }
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionClosedException" => {
            Error::SubscriptionClosed { message }
        }
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionConnectionDownException" => {
            Error::SubscriptionConnectionDown { message }
        }
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionCreationException" => {
            Error::SubscriptionCreation { message }
        }
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionDoesNotBelongToNodeException" => {
            Error::SubscriptionDoesNotBelongToNode {
                message,
                appropriate_node: None,
                reasons: Default::default(),
            }
        }
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionDoesNotExistException" => {
            Error::SubscriptionDoesNotExist { message }
        }
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionInUseException" => {
            Error::SubscriptionInUse { message }
        }
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionInvalidStateException" => {
            Error::SubscriptionInvalidState { message }
        }
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionMessageTypeException" => {
            Error::SubscriptionMessageType { message }
        }
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionNameException" => {
            Error::SubscriptionName { message }
        }
        "Raven.Client.Exceptions.Routing.RouteNotFoundException" => {
            Error::RouteNotFound { message }
        }
        "Raven.Client.Exceptions.Security.AuthenticationException" => {
            Error::Authentication { message }
        }
        "Raven.Client.Exceptions.Security.AuthorizationException" => {
            Error::Authorization { message }
        }
        "Raven.Client.Exceptions.Security.CertificateNameMismatchException" => {
            Error::CertificateNameMismatch { message }
        }
        "Raven.Client.Exceptions.Security.InsufficientTransportLayerProtectionException" => {
            Error::InsufficientTransportLayerProtection { message }
        }
        "Raven.Client.Exceptions.Server.ServerLoadFailureException" => {
            Error::ServerLoadFailure { message }
        }
        "Raven.Client.Exceptions.Sharding.ExecutionForShardException" => {
            Error::ExecutionForShard { message }
        }
        "Raven.Client.Exceptions.Sharding.NotSupportedInShardingException" => {
            Error::NotSupportedInSharding { message }
        }
        "Raven.Client.Exceptions.Sharding.ShardMismatchException" => {
            Error::ShardMismatch { message }
        }
        "Raven.Client.Exceptions.Sharding.ShardedBatchBehaviorViolationException" => {
            Error::ShardedBatchBehaviorViolation { message }
        }
        "Raven.Client.Exceptions.Sharding.ShardedPatchBehaviorViolationException" => {
            Error::ShardedPatchBehaviorViolation { message }
        }
        _ => return None,
    };
    Some(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Bodies have the shape the server sends (`Url`, `Type`, `Message`, `Error`, plus
    // type-specific properties), as seen in the integration tests.

    const MISSING_DATABASE: &str = r#"{"Url":"/databases/nope/docs?id=a","Type":"Raven.Client.Exceptions.Database.DatabaseDoesNotExistException","Message":"Database 'nope' does not exist.","Error":"Raven.Client.Exceptions.Database.DatabaseDoesNotExistException: Database 'nope' does not exist.\n   at Raven.Server.Routing.RouteInformation.CreateDatabase(RequestHandlerContext context)"}"#;

    #[test]
    fn maps_known_types_with_the_error_text_as_message() {
        let error =
            from_response_body(StatusCode::SERVICE_UNAVAILABLE, MISSING_DATABASE.as_bytes());
        match error {
            Error::DatabaseDoesNotExist { message, .. } => {
                assert!(message.starts_with(
                    "Raven.Client.Exceptions.Database.DatabaseDoesNotExistException: Database 'nope' does not exist."
                ));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn unknown_and_system_types_become_server_errors() {
        let body = r#"{"Url":"/x","Type":"System.ArgumentException","Message":"bad","Error":"System.ArgumentException: bad"}"#;
        match from_response_body(StatusCode::INTERNAL_SERVER_ERROR, body.as_bytes()) {
            Error::Server {
                type_name,
                message,
                status,
                ..
            } => {
                assert_eq!(type_name, "System.ArgumentException");
                assert_eq!(message, "System.ArgumentException: bad");
                assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn conflicts_use_the_short_message_and_fill_change_vectors() {
        let body = r#"{"Url":"/databases/db/docs?id=users%2F1","Type":"Raven.Client.Exceptions.ConcurrencyException","Message":"Document users/1 has change vector A:2-x, but Put was called with A:1-x","Error":"Raven.Client.Exceptions.ConcurrencyException: ...","Id":"users/1","ExpectedChangeVector":"A:1-x","ActualChangeVector":"A:2-x"}"#;
        let error = from_response_body(StatusCode::CONFLICT, body.as_bytes());
        assert!(error.is_conflict());
        match error {
            Error::Concurrency {
                message,
                id,
                expected_change_vector,
                actual_change_vector,
                ..
            } => {
                assert_eq!(
                    message,
                    "Document users/1 has change vector A:2-x, but Put was called with A:1-x"
                );
                assert_eq!(id.as_deref(), Some("users/1"));
                assert_eq!(expected_change_vector.as_deref(), Some("A:1-x"));
                assert_eq!(actual_change_vector.as_deref(), Some("A:2-x"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn document_conflicts_require_their_properties() {
        let body = r#"{"Type":"Raven.Client.Exceptions.Documents.DocumentConflictException","Message":"Conflict on users/1","Error":"...","DocId":"users/1","LargestEtag":7}"#;
        match from_response_body(StatusCode::CONFLICT, body.as_bytes()) {
            Error::DocumentConflict {
                doc_id,
                largest_etag,
                message,
                ..
            } => {
                assert_eq!(doc_id.as_deref(), Some("users/1"));
                assert_eq!(largest_etag, 7);
                assert_eq!(message, "Conflict on users/1");
            }
            other => panic!("{other:?}"),
        }
        let body = r#"{"Type":"Raven.Client.Exceptions.Documents.DocumentConflictException","Message":"m","Error":"e"}"#;
        assert!(matches!(
            from_response_body(StatusCode::CONFLICT, body.as_bytes()),
            Error::InvalidData { message, .. } if message.contains("DocId")
        ));
    }

    #[test]
    fn cluster_transaction_conflicts_carry_violations() {
        let body = r#"{"Type":"Raven.Client.Exceptions.ClusterTransactionConcurrencyException","Message":"Failed","Error":"e","ConcurrencyViolations":[{"Id":"rvn-atomic/users/1","Type":"CompareExchange","Expected":5,"Actual":6}]}"#;
        match from_response_body(StatusCode::CONFLICT, body.as_bytes()) {
            Error::ClusterTransactionConcurrency {
                concurrency_violations,
                ..
            } => {
                assert_eq!(concurrency_violations.len(), 1);
                assert_eq!(
                    concurrency_violations[0].id.as_deref(),
                    Some("rvn-atomic/users/1")
                );
                assert_eq!(
                    concurrency_violations[0].violation_type.as_deref(),
                    Some("CompareExchange")
                );
                assert_eq!(concurrency_violations[0].expected, 5);
                assert_eq!(concurrency_violations[0].actual, 6);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn fills_type_specific_properties() {
        let body = r#"{"Type":"Raven.Client.Exceptions.Documents.Compilation.IndexCompilationException","Message":"m","Error":"e","IndexDefinitionProperty":"Maps","ProblematicText":"from x"}"#;
        match from_response_body(StatusCode::BAD_REQUEST, body.as_bytes()) {
            Error::IndexCompilation {
                index_definition_property,
                problematic_text,
                ..
            } => {
                assert_eq!(index_definition_property.as_deref(), Some("Maps"));
                assert_eq!(problematic_text.as_deref(), Some("from x"));
            }
            other => panic!("{other:?}"),
        }
        let body = r#"{"Type":"Raven.Client.Exceptions.RavenTimeoutException","Message":"m","Error":"e","FailImmediately":true}"#;
        assert!(matches!(
            from_response_body(StatusCode::REQUEST_TIMEOUT, body.as_bytes()),
            Error::RavenTimeout {
                fail_immediately: true,
                ..
            }
        ));
    }

    #[test]
    fn rejects_bodies_without_required_properties_or_json() {
        let body = r#"{"Type":"X","Error":"e"}"#;
        assert!(matches!(
            from_response_body(StatusCode::INTERNAL_SERVER_ERROR, body.as_bytes()),
            Error::BadResponse { message, .. } if message.contains("'Message' is null")
        ));
        assert!(matches!(
            from_response_body(StatusCode::INTERNAL_SERVER_ERROR, b"<html>oops</html>"),
            Error::InvalidOperation { message, .. }
                if message.starts_with("Cannot parse the 'InternalServerError' response. Content: <html>oops</html>")
        ));
    }

    #[test]
    fn get_appends_the_status_for_failed_nodes() {
        let schema: ExceptionSchema = serde_json::from_str(MISSING_DATABASE).unwrap();
        match get(schema, StatusCode::SERVICE_UNAVAILABLE) {
            Error::DatabaseDoesNotExist { message, .. } => {
                assert!(message.ends_with(
                    "\nThe server at /databases/nope/docs?id=a responded with status code: ServiceUnavailable."
                ));
            }
            other => panic!("{other:?}"),
        }
        let error = get_from_json(b"not json", StatusCode::BAD_GATEWAY, "http://a/x");
        assert!(
            matches!(error, Error::Server { type_name, .. } if type_name == "Unparsable Server Response")
        );
    }
}
