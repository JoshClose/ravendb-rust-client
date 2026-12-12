//! Port of `Raven.Client/Exceptions/ExceptionDispatcher.cs`: turns the server's JSON error
//! bodies into [`Error`] values.
//!
//! The server answers failed requests with a body like
//! `{"Url":"…","Type":"Raven.Client.Exceptions.Database.DatabaseDoesNotExistException","Message":"…","Error":"…"}`.
//! [`throw`] reads it the way C#'s `ExceptionDispatcher.Throw` does (for error statuses the
//! command can't handle) and [`get_from_json`] the way `RequestExecutor.ReadExceptionFromServer`
//! and `ExceptionDispatcher.Get` do (for failed nodes during failover).
//!
//! C# finds the exception type with `Type.GetType(schema.Type)`, which only sees `Raven.Client`
//! and `System.Private.CoreLib`, and creates it with `Activator.CreateInstance(type, message)`.
//! [`resolve`] reproduces that: [`RAVEN_TYPES`] are the `RavenException` subclasses C# can
//! create, [`WRAPPED_TYPES`] and [`CORELIB_EXCEPTION_TYPES`] the other exceptions it can create
//! (it wraps those in a `RavenException`), and every other name is unresolved.
//!
//! `Environment.NewLine` in C#'s messages is written as `\n` on every platform.

use super::{ConcurrencyViolation, Error, LimitType, ViolationOnType};
use crate::http::{RavenResponse, status_code_name};
use crate::serde::parse_time_span;
use http::StatusCode;
use serde_json::{Map, Value};

/// Port of `ExceptionDispatcher.ExceptionSchema`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ExceptionSchema {
    pub url: Option<String>,
    pub type_name: Option<String>,
    pub message: Option<String>,
    pub error: Option<String>,
}

impl ExceptionSchema {
    /// Port of `JsonDeserializationClient.ExceptionSchema`. Values that aren't strings are kept
    /// as their JSON text; `null` and missing properties are `None`.
    fn from_json(json: &Map<String, Value>) -> Self {
        let string = |name: &str| match json.get(name) {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.clone()),
            Some(other) => Some(other.to_string()),
        };
        Self {
            url: string("Url"),
            type_name: string("Type"),
            message: string("Message"),
            error: string("Error"),
        }
    }
}

/// A schema whose required fields are all present (`GetExceptionSchema` succeeded).
struct ValidSchema {
    url: Option<String>,
    type_name: String,
    message: String,
    error: String,
}

/// How C# resolves a type name from the server (`GetType` plus `Activator.CreateInstance`).
enum Resolved {
    /// A `RavenException` subclass: thrown as it is.
    Raven(CreateError),
    /// An exception C# creates but that isn't a `RavenException`: wrapped in a
    /// `RavenException`.
    Wrapped,
    /// `Type.GetType` returns null, or the type can't be created from a message.
    Unresolved,
}

/// Port of `ExceptionDispatcher.GetType` plus the `Activator.CreateInstance` call after it.
fn resolve(type_name: &str) -> Resolved {
    if let Some((_, create)) = RAVEN_TYPES.iter().find(|(name, _)| *name == type_name) {
        return Resolved::Raven(*create);
    }
    if WRAPPED_TYPES.contains(&type_name)
        || CORELIB_EXCEPTION_TYPES.binary_search(&type_name).is_ok()
    {
        return Resolved::Wrapped;
    }
    Resolved::Unresolved
}

/// Port of `ExceptionDispatcher.Get(ExceptionSchema, HttpStatusCode, …)`, used for the errors
/// recorded per failed node.
pub(crate) fn get(schema: ExceptionSchema, status: StatusCode) -> Error {
    let message = schema.message.unwrap_or_default();
    let type_name = schema.type_name.unwrap_or_default();

    if status == StatusCode::CONFLICT {
        if type_name.contains("DocumentConflictException") {
            // DocumentConflictException.From(message)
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
    match resolve(&type_name) {
        Resolved::Raven(create) => create(error),
        // `new RavenException(error, inner)`, `new RavenException(error)` and
        // `new RavenException(error, exception)` all have the same message.
        Resolved::Wrapped | Resolved::Unresolved => Error::Server {
            type_name,
            message: error,
            status,
        },
    }
}

/// Port of `RequestExecutor.ReadExceptionFromServer` for a response: parses the body and maps
/// it with `ExceptionDispatcher.Get(BlittableJsonReaderObject, …)`. A body that isn't an error
/// object becomes an "Unparsable Server Response" with the body as its error text.
pub(crate) fn get_from_json(body: &[u8], status: StatusCode, url: &str) -> Error {
    if let Some(json) = parse_object(body)
        && let Ok(schema) = exception_schema(status, &json, body)
    {
        let mut error = get(
            ExceptionSchema {
                url: schema.url,
                type_name: Some(schema.type_name),
                message: Some(schema.message),
                error: Some(schema.error),
            },
            status,
        );
        fill_exception(&mut error, &json);
        return error;
    }
    get(
        ExceptionSchema {
            url: Some(url.to_owned()),
            type_name: Some("Unparsable Server Response".to_owned()),
            message: Some("Got unrecognized response from the server".to_owned()),
            error: Some(body_text(body)),
        },
        status,
    )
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

/// The synchronous part of [`throw`], once the body has been read (with
/// `CommandUnsuccessfulResponseBehavior.WrapException`, the behavior of every executor the
/// client creates).
pub(crate) fn from_response_body(status: StatusCode, body: &[u8]) -> Error {
    // Port of GetJson.
    let Some(json) = parse_object(body) else {
        return Error::InvalidOperation {
            message: format!(
                "Cannot parse the '{}' response. Content: {}",
                status_code_name(status),
                body_text(body)
            ),
        };
    };
    let schema = match exception_schema(status, &json, body) {
        Ok(schema) => schema,
        Err(error) => return error,
    };

    if status == StatusCode::CONFLICT {
        return conflict(&schema, &json);
    }

    match resolve(&schema.type_name) {
        Resolved::Raven(create) => {
            let mut error = create(schema.error);
            fill_exception(&mut error, &json);
            error
        }
        // new RavenException(schema.Error, exception)
        Resolved::Wrapped => Error::Server {
            type_name: schema.type_name,
            message: schema.error,
            status,
        },
        // RavenException.Generic(schema.Error, json)
        Resolved::Unresolved => Error::Server {
            message: format!("{}. Response: {}", schema.error, json_text(body)),
            type_name: schema.type_name,
            status,
        },
    }
}

/// The body as a JSON object, or `None` when it isn't one (C#'s `ReadForMemoryAsync` only
/// reads objects).
fn parse_object(body: &[u8]) -> Option<Map<String, Value>> {
    serde_json::from_slice(body).ok()
}

/// The body as text, as C#'s `StreamReader` reads it (UTF-8, byte order mark skipped).
fn body_text(body: &[u8]) -> String {
    let body = body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(body);
    String::from_utf8_lossy(body).into_owned()
}

/// The JSON object as C#'s `BlittableJsonReaderObject.ToString()` writes it. The server sends
/// compact JSON, so that is the body without surrounding white space.
fn json_text(body: &[u8]) -> String {
    body_text(body).trim().to_owned()
}

/// Port of `GetExceptionSchema`: `Message`, `Error` and `Type` must all be present.
fn exception_schema(
    status: StatusCode,
    json: &Map<String, Value>,
    body: &[u8],
) -> Result<ValidSchema, Error> {
    let schema = ExceptionSchema::from_json(json);
    let missing = |property: &str| Error::BadResponse {
        message: format!(
            "After deserialization the {} response property '{property}' is null. JSON: {}",
            status_code_name(status),
            json_text(body)
        ),
    };
    Ok(ValidSchema {
        message: schema.message.ok_or_else(|| missing("Message"))?,
        error: schema.error.ok_or_else(|| missing("Error"))?,
        type_name: schema.type_name.ok_or_else(|| missing("Type"))?,
        url: schema.url,
    })
}

fn get_string(json: &Map<String, Value>, name: &str) -> Option<String> {
    json.get(name).and_then(Value::as_str).map(str::to_owned)
}

/// A JSON number, or a string holding one (C#'s `TryGet(name, out long)`).
fn get_i64(json: &Map<String, Value>, name: &str) -> Option<i64> {
    match json.get(name)? {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// Port of `ThrowConflict`.
fn conflict(schema: &ValidSchema, json: &Map<String, Value>) -> Error {
    if schema.type_name.contains("DocumentConflictException") {
        // Port of DocumentConflictException.From(json).
        let missing = |name: &str| Error::InvalidData {
            message: format!(
                "Expected to find property named {name} in the exception received from the server, but didn't find it. This is probably a bug and should be reported."
            ),
            source: None,
        };
        let Some(doc_id) = get_string(json, "DocId") else {
            return missing("DocId");
        };
        let Some(message) = get_string(json, "Message") else {
            return missing("Message");
        };
        let Some(largest_etag) = get_i64(json, "LargestEtag") else {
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
        // C# keeps a null slot for an entry that isn't an object; it is left out here.
        let concurrency_violations = json
            .get("ConcurrencyViolations")
            .and_then(Value::as_array)
            .map(|violations| {
                violations
                    .iter()
                    .filter_map(Value::as_object)
                    .map(concurrency_violation)
                    .collect()
            })
            .unwrap_or_default();
        return Error::ClusterTransactionConcurrency {
            message: schema.message.clone(),
            id: get_string(json, "Id"),
            expected_change_vector: get_string(json, "ExpectedChangeVector"),
            actual_change_vector: get_string(json, "ActualChangeVector"),
            concurrency_violations,
        };
    }

    // C# also attaches `new RavenException(schema.Error)` as the inner exception.
    Error::Concurrency {
        message: schema.message.clone(),
        id: get_string(json, "Id"),
        expected_change_vector: get_string(json, "ExpectedChangeVector"),
        actual_change_vector: get_string(json, "ActualChangeVector"),
    }
}

/// One entry of `ConcurrencyViolations`, read property by property as `ThrowConflict` does.
fn concurrency_violation(violation: &Map<String, Value>) -> ConcurrencyViolation {
    ConcurrencyViolation {
        violation_type: match violation.get("Type") {
            Some(Value::String(name)) => ViolationOnType::parse(name),
            Some(Value::Number(number)) => ViolationOnType::parse(&number.to_string()),
            _ => ViolationOnType::Document,
        },
        id: get_string(violation, "Id"),
        expected: get_i64(violation, "Expected").unwrap_or_default(),
        actual: get_i64(violation, "Actual").unwrap_or_default(),
    }
}

/// Port of `FillException`: copies the type-specific properties of the error body.
fn fill_exception(error: &mut Error, json: &Map<String, Value>) {
    match error {
        Error::RateLimit {
            status_code,
            retry_after,
            ..
        } => {
            *status_code = Some(StatusCode::TOO_MANY_REQUESTS);
            // C#'s TimeSpan.TryParse; the server writes the constant ("c") format.
            if let Some(value) = get_string(json, "RetryAfter")
                && let Ok(value) = parse_time_span(&value)
            {
                *retry_after = Some(value);
            }
        }
        Error::UnsuccessfulAiRequest { status_code, .. }
        | Error::TooManyRequests { status_code, .. }
        | Error::InsufficientQuota { status_code, .. }
        | Error::TooManyTokens { status_code, .. } => {
            // Only a string: C#'s TryGet(name, out string) ignores a JSON number.
            if let Some(code) = get_string(json, "StatusCode")
                && let Some(parsed) = parse_http_status_code(&code)
            {
                *status_code = parsed;
            }
        }
        Error::RefusedToAnswer {
            refusal,
            finish_reason,
            ..
        } => {
            *refusal = get_string(json, "Refusal");
            *finish_reason = get_string(json, "FinishReason");
        }
        Error::IndexCompilation {
            index_definition_property,
            problematic_text,
            ..
        } => {
            *index_definition_property = get_string(json, "IndexDefinitionProperty");
            *problematic_text = get_string(json, "ProblematicText");
        }
        Error::RavenTimeout {
            fail_immediately, ..
        } => {
            if let Some(value) = json.get("FailImmediately").and_then(Value::as_bool) {
                *fail_immediately = value;
            }
        }
        Error::BackupAlreadyRunning {
            operation_id,
            node_tag,
            ..
        } => {
            *operation_id = get_i64(json, "OperationId");
            *node_tag = get_string(json, "NodeTag");
        }
        Error::LicenseLimit { limit_type, .. } => match json.get("LimitType") {
            Some(Value::String(name)) => *limit_type = LimitType::parse(name),
            Some(Value::Number(number)) => *limit_type = LimitType::parse(&number.to_string()),
            _ => {}
        },
        _ => {}
    }
}

/// .NET's `HttpStatusCode` names, aliases included (`Enum.GetNames` on .NET 10).
const HTTP_STATUS_CODES: &[(&str, u16)] = &[
    ("Continue", 100),
    ("SwitchingProtocols", 101),
    ("Processing", 102),
    ("EarlyHints", 103),
    ("OK", 200),
    ("Created", 201),
    ("Accepted", 202),
    ("NonAuthoritativeInformation", 203),
    ("NoContent", 204),
    ("ResetContent", 205),
    ("PartialContent", 206),
    ("MultiStatus", 207),
    ("AlreadyReported", 208),
    ("IMUsed", 226),
    ("MultipleChoices", 300),
    ("Ambiguous", 300),
    ("MovedPermanently", 301),
    ("Moved", 301),
    ("Found", 302),
    ("Redirect", 302),
    ("SeeOther", 303),
    ("RedirectMethod", 303),
    ("NotModified", 304),
    ("UseProxy", 305),
    ("Unused", 306),
    ("TemporaryRedirect", 307),
    ("RedirectKeepVerb", 307),
    ("PermanentRedirect", 308),
    ("BadRequest", 400),
    ("Unauthorized", 401),
    ("PaymentRequired", 402),
    ("Forbidden", 403),
    ("NotFound", 404),
    ("MethodNotAllowed", 405),
    ("NotAcceptable", 406),
    ("ProxyAuthenticationRequired", 407),
    ("RequestTimeout", 408),
    ("Conflict", 409),
    ("Gone", 410),
    ("LengthRequired", 411),
    ("PreconditionFailed", 412),
    ("RequestEntityTooLarge", 413),
    ("RequestUriTooLong", 414),
    ("UnsupportedMediaType", 415),
    ("RequestedRangeNotSatisfiable", 416),
    ("ExpectationFailed", 417),
    ("MisdirectedRequest", 421),
    ("UnprocessableEntity", 422),
    ("UnprocessableContent", 422),
    ("Locked", 423),
    ("FailedDependency", 424),
    ("UpgradeRequired", 426),
    ("PreconditionRequired", 428),
    ("TooManyRequests", 429),
    ("RequestHeaderFieldsTooLarge", 431),
    ("UnavailableForLegalReasons", 451),
    ("InternalServerError", 500),
    ("NotImplemented", 501),
    ("BadGateway", 502),
    ("ServiceUnavailable", 503),
    ("GatewayTimeout", 504),
    ("HttpVersionNotSupported", 505),
    ("VariantAlsoNegotiates", 506),
    ("InsufficientStorage", 507),
    ("LoopDetected", 508),
    ("NotExtended", 510),
    ("NetworkAuthenticationRequired", 511),
];

/// Port of `Enum.TryParse<HttpStatusCode>(code, out status)`: `None` when it fails, and
/// otherwise the parsed value, itself `None` when [`StatusCode`] can't hold it (outside
/// 100-999; C# keeps such numbers, 0 included).
///
/// Like .NET it accepts a case-sensitive name, several names separated by commas (OR-ed
/// together) or an integer, with white space around each part.
fn parse_http_status_code(value: &str) -> Option<Option<StatusCode>> {
    let trimmed = value.trim();
    let number = if trimmed.starts_with(|c: char| c.is_ascii_digit() || c == '+' || c == '-') {
        trimmed.parse::<i32>().ok()?
    } else {
        let mut number = 0;
        for name in trimmed.split(',') {
            let name = name.trim();
            let (_, code) = HTTP_STATUS_CODES.iter().find(|(known, _)| *known == name)?;
            number |= i32::from(*code);
        }
        number
    };
    Some(
        u16::try_from(number)
            .ok()
            .and_then(|code| StatusCode::from_u16(code).ok()),
    )
}

/// Creates the error for a message (C#'s `Activator.CreateInstance(type, message)`).
pub(crate) type CreateError = fn(String) -> Error;

/// The `RavenException` subclasses in `Raven.Client` that C# can create from a message, by
/// full type name. Abstract base classes (`ConflictException`, `CompilationException`,
/// `SecurityException`, `SubscriptionException`, `BulkInsertClientException`) and the classes
/// without a message constructor (`DocumentConflictException`, `ExecutionForShardException`)
/// are missing on purpose: C# can't create them either.
pub(crate) const RAVEN_TYPES: &[(&str, CreateError)] = &[
    (
        "Raven.Client.Exceptions.AiAgentParameterCollisionException",
        |message| Error::AiAgentParameterCollision { message },
    ),
    ("Raven.Client.Exceptions.AiException", |message| Error::Ai {
        message,
    }),
    ("Raven.Client.Exceptions.BadRequestException", |message| {
        Error::BadRequest { message }
    }),
    ("Raven.Client.Exceptions.BadResponseException", |message| {
        Error::BadResponse { message }
    }),
    (
        "Raven.Client.Exceptions.ClientVersionMismatchException",
        |message| Error::ClientVersionMismatch { message },
    ),
    (
        "Raven.Client.Exceptions.ClusterTransactionConcurrencyException",
        |message| Error::ClusterTransactionConcurrency {
            message,
            id: None,
            expected_change_vector: None,
            actual_change_vector: None,
            concurrency_violations: Vec::new(),
        },
    ),
    (
        "Raven.Client.Exceptions.CompareExchangeInvalidKeyException",
        |message| Error::CompareExchangeInvalidKey { message },
    ),
    (
        "Raven.Client.Exceptions.CompareExchangeKeyTooBigException",
        |message| Error::CompareExchangeKeyTooBig { message },
    ),
    ("Raven.Client.Exceptions.ConcurrencyException", |message| {
        Error::Concurrency {
            message,
            id: None,
            expected_change_vector: None,
            actual_change_vector: None,
        }
    }),
    (
        "Raven.Client.Exceptions.InsufficientQuotaException",
        |message| Error::InsufficientQuota {
            message,
            status_code: Some(StatusCode::TOO_MANY_REQUESTS),
        },
    ),
    ("Raven.Client.Exceptions.InvalidQueryException", |message| {
        Error::InvalidQuery { message }
    }),
    (
        "Raven.Client.Exceptions.MissingAiAgentParameterException",
        |message| Error::MissingAiAgentParameter { message },
    ),
    (
        "Raven.Client.Exceptions.QueryToolFailedException",
        |message| Error::QueryToolFailed { message },
    ),
    ("Raven.Client.Exceptions.RateLimitException", |message| {
        Error::RateLimit {
            message,
            status_code: Some(StatusCode::TOO_MANY_REQUESTS),
            retry_after: None,
        }
    }),
    ("Raven.Client.Exceptions.RavenTimeoutException", |message| {
        Error::RavenTimeout {
            message,
            fail_immediately: false,
        }
    }),
    (
        "Raven.Client.Exceptions.RefusedToAnswerException",
        |message| Error::RefusedToAnswer {
            message,
            refusal: None,
            finish_reason: None,
        },
    ),
    (
        "Raven.Client.Exceptions.ReplicationHubNotFoundException",
        |message| Error::ReplicationHubNotFound { message },
    ),
    (
        "Raven.Client.Exceptions.TooManyRequestsException",
        |message| Error::TooManyRequests {
            message,
            status_code: Some(StatusCode::TOO_MANY_REQUESTS),
        },
    ),
    (
        "Raven.Client.Exceptions.TooManyTokensException",
        |message| Error::TooManyTokens {
            message,
            status_code: Some(StatusCode::TOO_MANY_REQUESTS),
        },
    ),
    (
        "Raven.Client.Exceptions.UnsuccessfulAiRequestException",
        |message| Error::UnsuccessfulAiRequest {
            message,
            status_code: None,
        },
    ),
    (
        "Raven.Client.Exceptions.UnsupportedAiQueryParameterException",
        |message| Error::UnsupportedAiQueryParameter { message },
    ),
    (
        "Raven.Client.Exceptions.Changes.ChangeProcessingException",
        |message| Error::ChangeProcessing { message },
    ),
    (
        "Raven.Client.Exceptions.Cluster.CommandExecutionException",
        |message| Error::CommandExecution { message },
    ),
    (
        "Raven.Client.Exceptions.Cluster.NoLeaderException",
        |message| Error::NoLeader { message },
    ),
    (
        "Raven.Client.Exceptions.Cluster.NodeIsPassiveException",
        |message| Error::NodeIsPassive { message },
    ),
    (
        "Raven.Client.Exceptions.Commercial.LicenseActivationException",
        |message| Error::LicenseActivation { message },
    ),
    (
        "Raven.Client.Exceptions.Commercial.LicenseLimitException",
        |message| Error::LicenseLimit {
            message,
            limit_type: LimitType::InvalidLicense,
        },
    ),
    (
        "Raven.Client.Exceptions.Commercial.PortInUseException",
        |message| Error::PortInUse { message },
    ),
    (
        "Raven.Client.Exceptions.Corax.NotImplementedInCoraxException",
        |message| Error::NotImplementedInCorax { message },
    ),
    (
        "Raven.Client.Exceptions.Corax.NotSupportedInCoraxException",
        |message| Error::NotSupportedInCorax { message },
    ),
    (
        "Raven.Client.Exceptions.Database.BackupAlreadyRunningException",
        |message| Error::BackupAlreadyRunning {
            message,
            operation_id: None,
            node_tag: None,
        },
    ),
    (
        "Raven.Client.Exceptions.Database.DatabaseConcurrentLoadTimeoutException",
        |message| Error::DatabaseConcurrentLoadTimeout { message },
    ),
    (
        "Raven.Client.Exceptions.Database.DatabaseDisabledException",
        |message| Error::DatabaseDisabled { message },
    ),
    (
        "Raven.Client.Exceptions.Database.DatabaseDoesNotExistException",
        |message| Error::DatabaseDoesNotExist { message },
    ),
    (
        "Raven.Client.Exceptions.Database.DatabaseIdleException",
        |message| Error::DatabaseIdle { message },
    ),
    (
        "Raven.Client.Exceptions.Database.DatabaseLoadFailureException",
        |message| Error::DatabaseLoadFailure { message },
    ),
    (
        "Raven.Client.Exceptions.Database.DatabaseLoadTimeoutException",
        |message| Error::DatabaseLoadTimeout { message },
    ),
    (
        "Raven.Client.Exceptions.Database.DatabaseNotRelevantException",
        |message| Error::DatabaseNotRelevant { message },
    ),
    (
        "Raven.Client.Exceptions.Database.DatabaseRestoringException",
        |message| Error::DatabaseRestoring { message },
    ),
    (
        "Raven.Client.Exceptions.Database.DatabaseSchemaErrorException",
        |message| Error::DatabaseSchemaError { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Analyzers.AnalyzerDoesNotExistException",
        |message| Error::AnalyzerDoesNotExist { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Attachments.AttachmentDoesNotExistException",
        |message| Error::AttachmentDoesNotExist { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Attachments.InvalidAttachmentRangeException",
        |message| Error::InvalidAttachmentRange { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.BulkInsert.BulkInsertAbortedException",
        |message| Error::BulkInsertAborted { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.BulkInsert.BulkInsertInvalidOperationException",
        |message| Error::BulkInsertInvalidOperation { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.BulkInsert.BulkInsertProtocolViolationException",
        |message| Error::BulkInsertProtocolViolation { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Compilation.AnalyzerCompilationException",
        |message| Error::AnalyzerCompilation { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Compilation.IndexCompilationException",
        |message| Error::IndexCompilation {
            message,
            index_definition_property: None,
            problematic_text: None,
        },
    ),
    (
        "Raven.Client.Exceptions.Documents.Compilation.SorterCompilationException",
        |message| Error::SorterCompilation { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Counters.CounterOverflowException",
        |message| Error::CounterOverflow { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.DocumentCollectionMismatchException",
        |message| Error::DocumentCollectionMismatch { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.DocumentDoesNotExistException",
        |message| Error::DocumentDoesNotExist { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Indexes.IndexAlreadyExistException",
        |message| Error::IndexAlreadyExist { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Indexes.IndexCompactionInProgressException",
        |message| Error::IndexCompactionInProgress { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Indexes.IndexCreationException",
        |message| Error::IndexCreation { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Indexes.IndexDeletionException",
        |message| Error::IndexDeletion { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Indexes.IndexDoesNotExistException",
        |message| Error::IndexDoesNotExist { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Indexes.IndexInvalidException",
        |message| Error::IndexInvalid { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Indexes.PendingRollingIndexException",
        |message| Error::PendingRollingIndex { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Patching.JavaScriptException",
        |message| Error::JavaScript { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Patching.JavaScriptParseException",
        |message| Error::JavaScriptParse { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Revisions.RevisionsDisabledException",
        |message| Error::RevisionsDisabled { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Session.NonUniqueObjectException",
        |message| Error::NonUniqueObject { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Sorters.SorterDoesNotExistException",
        |message| Error::SorterDoesNotExist { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Subscriptions.DocumentUnderActiveMigrationException",
        |message| Error::DocumentUnderActiveMigration { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriberErrorException",
        |message| Error::SubscriberError {
            message,
            source: None,
        },
    ),
    (
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionChangeVectorUpdateConcurrencyException",
        |message| Error::SubscriptionChangeVectorUpdateConcurrency { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionClosedException",
        |message| Error::SubscriptionClosed {
            message,
            can_reconnect: false,
            no_docs_left: false,
        },
    ),
    (
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionConnectionDownException",
        |message| Error::SubscriptionConnectionDown { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionCreationException",
        |message| Error::SubscriptionCreation { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionDoesNotBelongToNodeException",
        |message| Error::SubscriptionDoesNotBelongToNode {
            message,
            appropriate_node: None,
            reasons: Default::default(),
        },
    ),
    (
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionDoesNotExistException",
        |message| Error::SubscriptionDoesNotExist { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionInUseException",
        |message| Error::SubscriptionInUse { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionInvalidStateException",
        |message| Error::SubscriptionInvalidState { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionMessageTypeException",
        |message| Error::SubscriptionMessageType { message },
    ),
    (
        "Raven.Client.Exceptions.Documents.Subscriptions.SubscriptionNameException",
        |message| Error::SubscriptionName { message },
    ),
    (
        "Raven.Client.Exceptions.Routing.RouteNotFoundException",
        |message| Error::RouteNotFound { message },
    ),
    (
        "Raven.Client.Exceptions.SchemaValidation.SchemaValidationException",
        |message| Error::SchemaValidation { message },
    ),
    (
        "Raven.Client.Exceptions.Security.AuthenticationException",
        |message| Error::Authentication { message },
    ),
    (
        "Raven.Client.Exceptions.Security.AuthorizationException",
        |message| Error::Authorization { message },
    ),
    (
        "Raven.Client.Exceptions.Security.CertificateNameMismatchException",
        |message| Error::CertificateNameMismatch { message },
    ),
    (
        "Raven.Client.Exceptions.Security.InsufficientTransportLayerProtectionException",
        |message| Error::InsufficientTransportLayerProtection { message },
    ),
    (
        "Raven.Client.Exceptions.Server.ServerLoadFailureException",
        |message| Error::ServerLoadFailure { message },
    ),
    (
        "Raven.Client.Exceptions.Sharding.NotSupportedInShardingException",
        |message| Error::NotSupportedInSharding { message },
    ),
    (
        "Raven.Client.Exceptions.Sharding.ShardMismatchException",
        |message| Error::ShardMismatch { message },
    ),
    (
        "Raven.Client.Exceptions.Sharding.ShardedBatchBehaviorViolationException",
        |message| Error::ShardedBatchBehaviorViolation { message },
    ),
    (
        "Raven.Client.Exceptions.Sharding.ShardedPatchBehaviorViolationException",
        |message| Error::ShardedPatchBehaviorViolation { message },
    ),
];

/// The `Raven.Client` exceptions that derive from `System.Exception` directly. C# creates them
/// from a server error but wraps them in a `RavenException`, so they arrive as
/// [`Error::Server`], never as their own variants.
const WRAPPED_TYPES: &[&str] = &[
    "Raven.Client.Exceptions.AllTopologyNodesDownException",
    "Raven.Client.Exceptions.InvalidNetworkTopologyException",
    "Raven.Client.Exceptions.LegacyReplicationViolationException",
    "Raven.Client.Exceptions.RequestedNodeUnavailableException",
    "Raven.Client.Exceptions.UnsuccessfulRequestException",
];

/// The `System.Private.CoreLib` exception types `Type.GetType` resolves by name and
/// `Activator.CreateInstance` creates from a message, sorted. Generated by
/// `tools/fixture-generator` (`exceptions/corelib_exception_types.json`); a unit test keeps
/// this list equal to the fixture.
const CORELIB_EXCEPTION_TYPES: &[&str] = &[
    "System.AccessViolationException",
    "System.AggregateException",
    "System.AppDomainUnloadedException",
    "System.ApplicationException",
    "System.ArgumentException",
    "System.ArgumentNullException",
    "System.ArgumentOutOfRangeException",
    "System.ArithmeticException",
    "System.ArrayTypeMismatchException",
    "System.BadImageFormatException",
    "System.CannotUnloadAppDomainException",
    "System.Collections.Generic.KeyNotFoundException",
    "System.ComponentModel.Win32Exception",
    "System.ContextMarshalException",
    "System.DataMisalignedException",
    "System.Diagnostics.Tracing.EventSourceException",
    "System.Diagnostics.UnreachableException",
    "System.DivideByZeroException",
    "System.DllNotFoundException",
    "System.DuplicateWaitObjectException",
    "System.EntryPointNotFoundException",
    "System.Exception",
    "System.ExecutionEngineException",
    "System.FieldAccessException",
    "System.FormatException",
    "System.Globalization.CultureNotFoundException",
    "System.IO.DirectoryNotFoundException",
    "System.IO.EndOfStreamException",
    "System.IO.FileLoadException",
    "System.IO.FileNotFoundException",
    "System.IO.IOException",
    "System.IO.InvalidDataException",
    "System.IO.PathTooLongException",
    "System.IndexOutOfRangeException",
    "System.InsufficientExecutionStackException",
    "System.InsufficientMemoryException",
    "System.InvalidCastException",
    "System.InvalidOperationException",
    "System.InvalidProgramException",
    "System.InvalidTimeZoneException",
    "System.MemberAccessException",
    "System.MethodAccessException",
    "System.MissingFieldException",
    "System.MissingMemberException",
    "System.MissingMethodException",
    "System.MulticastNotSupportedException",
    "System.NotFiniteNumberException",
    "System.NotImplementedException",
    "System.NotSupportedException",
    "System.NullReferenceException",
    "System.ObjectDisposedException",
    "System.OperationCanceledException",
    "System.OutOfMemoryException",
    "System.OverflowException",
    "System.PlatformNotSupportedException",
    "System.RankException",
    "System.Reflection.AmbiguousMatchException",
    "System.Reflection.CustomAttributeFormatException",
    "System.Reflection.InvalidFilterCriteriaException",
    "System.Reflection.TargetException",
    "System.Reflection.TargetParameterCountException",
    "System.Resources.MissingManifestResourceException",
    "System.Resources.MissingSatelliteAssemblyException",
    "System.Runtime.AmbiguousImplementationException",
    "System.Runtime.CompilerServices.RuntimeWrappedException",
    "System.Runtime.CompilerServices.SwitchExpressionException",
    "System.Runtime.InteropServices.COMException",
    "System.Runtime.InteropServices.ExternalException",
    "System.Runtime.InteropServices.InvalidComObjectException",
    "System.Runtime.InteropServices.InvalidOleVariantTypeException",
    "System.Runtime.InteropServices.MarshalDirectiveException",
    "System.Runtime.InteropServices.SEHException",
    "System.Runtime.InteropServices.SafeArrayRankMismatchException",
    "System.Runtime.InteropServices.SafeArrayTypeMismatchException",
    "System.Runtime.Serialization.SerializationException",
    "System.Security.Cryptography.CryptographicException",
    "System.Security.SecurityException",
    "System.Security.VerificationException",
    "System.StackOverflowException",
    "System.SystemException",
    "System.Text.DecoderFallbackException",
    "System.Text.EncoderFallbackException",
    "System.Threading.AbandonedMutexException",
    "System.Threading.LockRecursionException",
    "System.Threading.SemaphoreFullException",
    "System.Threading.SynchronizationLockException",
    "System.Threading.Tasks.TaskCanceledException",
    "System.Threading.Tasks.TaskSchedulerException",
    "System.Threading.ThreadInterruptedException",
    "System.Threading.ThreadStateException",
    "System.Threading.WaitHandleCannotBeOpenedException",
    "System.TimeZoneNotFoundException",
    "System.TimeoutException",
    "System.TypeAccessException",
    "System.TypeInitializationException",
    "System.TypeLoadException",
    "System.TypeUnloadedException",
    "System.UnauthorizedAccessException",
];

#[cfg(test)]
mod tests;
