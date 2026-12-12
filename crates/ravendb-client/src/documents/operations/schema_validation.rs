//! Port of `Raven.Client.Documents.Operations.SchemaValidation` (RavenDB 7.2): JSON schemas
//! that the server checks the documents of a collection against.
//!
//! - [`ConfigureSchemaValidationOperation`] saves the database's
//!   [`SchemaValidationConfiguration`] (one [`SchemaDefinition`] per collection); from then on
//!   the server refuses writes that don't match, with
//!   [`Error::SchemaValidation`].
//! - [`GetSchemaValidationConfigurationOperation`] reads it back.
//! - [`StartSchemaValidationOperation`] checks the documents already in a collection against
//!   a schema in a background operation, which completes with a [`ValidateSchemaResult`].
//!
//! ```no_run
//! use ravendb_client::documents::operations::schema_validation::{
//!     ConfigureSchemaValidationOperation, SchemaDefinition, SchemaValidationConfiguration,
//! };
//! # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
//! let schema = r#"{"type":"object","properties":{"Name":{"type":"string"}},"required":["Name"]}"#;
//! let configuration = SchemaValidationConfiguration::new()
//!     .with_validator("Users", SchemaDefinition::new(schema));
//! store
//!     .maintenance()
//!     .send(ConfigureSchemaValidationOperation::new(configuration))
//!     .await?;
//! # Ok(()) }
//! ```

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::{MaintenanceOperation, OperationIdResult};
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Port of `SchemaDefinition`: the JSON schema of one collection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SchemaDefinition {
    /// Port of `Disabled`: the server keeps the schema but doesn't check it.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `Schema`: the JSON schema, as text.
    #[serde(default)]
    pub schema: Option<String>,
    /// Port of `LastModifiedTime`: when the definition was created (C# sets it when the
    /// object is constructed; [`new`](Self::new) does the same).
    #[serde(with = "crate::serde::date_time")]
    pub last_modified_time: DateTime<Utc>,
}

impl SchemaDefinition {
    /// An enabled definition with this JSON schema, modified now.
    pub fn new(schema: impl Into<String>) -> Self {
        Self {
            disabled: false,
            schema: Some(schema.into()),
            last_modified_time: crate::serde::utc_now(),
        }
    }

    /// Sets [`disabled`](Self::disabled).
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Port of `SchemaValidationConfiguration`: the database's schemas, by collection.
///
/// C# keeps `ValidatorsPerCollection` in a case-insensitive dictionary;
/// [`validator`](Self::validator) finds a collection's definition ignoring case, as C#'s
/// lookups do.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SchemaValidationConfiguration {
    /// Port of `Disabled`: no collection is checked.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `ValidatorsPerCollection`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub validators_per_collection: BTreeMap<String, SchemaDefinition>,
}

impl SchemaValidationConfiguration {
    /// An enabled configuration without schemas.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds (or replaces, ignoring case) the definition of `collection`.
    pub fn with_validator(
        mut self,
        collection: impl Into<String>,
        definition: SchemaDefinition,
    ) -> Self {
        let collection = collection.into();
        self.validators_per_collection
            .retain(|existing, _| !existing.eq_ignore_ascii_case(&collection));
        self.validators_per_collection
            .insert(collection, definition);
        self
    }

    /// Sets [`disabled`](Self::disabled).
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The definition of `collection`, found ignoring case.
    pub fn validator(&self, collection: &str) -> Option<&SchemaDefinition> {
        self.validators_per_collection
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(collection))
            .map(|(_, definition)| definition)
    }

    /// Port of the internal `HasEnabledConfiguration`: the configuration is enabled and has
    /// at least one enabled definition.
    pub fn has_enabled_configuration(&self) -> bool {
        !self.disabled && self.validators_per_collection.values().any(|v| !v.disabled)
    }
}

/// Port of `ConfigureSchemaValidationOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ConfigureSchemaValidationOperationResult {
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: Option<i64>,
}

/// Port of `ConfigureSchemaValidationOperation`: saves the database's schema validation
/// configuration (replacing the previous one).
#[derive(Debug, Clone)]
pub struct ConfigureSchemaValidationOperation {
    configuration: SchemaValidationConfiguration,
}

impl ConfigureSchemaValidationOperation {
    /// Port of `ConfigureSchemaValidationOperation(configuration)`.
    pub fn new(configuration: SchemaValidationConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for ConfigureSchemaValidationOperation {
    type Command = ConfigureSchemaValidationCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(ConfigureSchemaValidationCommand {
            body: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /databases/{database}/admin/schema-validation/config` (C#'s private
/// `ConfigureSchemaValidationCommand`).
#[derive(Debug, Clone)]
pub struct ConfigureSchemaValidationCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ConfigureSchemaValidationOperationResult>,
}

impl RavenCommand for ConfigureSchemaValidationCommand {
    type Result = ConfigureSchemaValidationOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/schema-validation/config",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the schema validation result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> ConfigureSchemaValidationOperationResult {
        take_result(self.result, "ConfigureSchemaValidationCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `GetSchemaValidationConfiguration`: reads the database's schema validation
/// configuration (`None` when it has none).
#[derive(Debug, Clone, Default)]
pub struct GetSchemaValidationConfigurationOperation;

impl GetSchemaValidationConfigurationOperation {
    /// Port of `GetSchemaValidationConfiguration()`.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for GetSchemaValidationConfigurationOperation {
    type Command = GetSchemaValidationConfigurationCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetSchemaValidationConfigurationCommand { result: None })
    }
}

/// `GET /databases/{database}/schema-validation/config` (C#'s internal
/// `GetSchemaValidationCommand`).
#[derive(Debug, Clone, Default)]
pub struct GetSchemaValidationConfigurationCommand {
    result: Option<SchemaValidationConfiguration>,
}

impl RavenCommand for GetSchemaValidationConfigurationCommand {
    type Result = Option<SchemaValidationConfiguration>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/schema-validation/config",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Ok(());
        };
        self.result = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the schema validation configuration", e))?;
        Ok(())
    }

    fn into_result(self) -> Option<SchemaValidationConfiguration> {
        self.result
    }
}

/// Port of `StartSchemaValidationOperation.Parameters`: what to validate. The schema and
/// the collection are required; the server's defaults apply to what isn't set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct StartSchemaValidationParameters {
    /// Port of `SchemaDefinition`: the JSON schema, as text.
    pub schema_definition: String,
    /// Port of `Collection`: the collection whose documents are validated.
    pub collection: String,
    /// Port of `MaxErrorMessages`: how many error messages to collect (server default 1024).
    pub max_error_messages: Option<i32>,
    /// Port of `MaxDocumentsToValidate`: how many documents to validate (default: all).
    pub max_documents_to_validate: Option<i64>,
    /// Port of `StartEtag`: the etag to start from (default: the first document).
    pub start_etag: Option<i64>,
}

impl StartSchemaValidationParameters {
    /// Validates the documents of `collection` against `schema_definition`.
    pub fn new(schema_definition: impl Into<String>, collection: impl Into<String>) -> Self {
        Self {
            schema_definition: schema_definition.into(),
            collection: collection.into(),
            ..Self::default()
        }
    }

    /// Sets [`max_error_messages`](Self::max_error_messages).
    pub fn max_error_messages(mut self, max: i32) -> Self {
        self.max_error_messages = Some(max);
        self
    }

    /// Sets [`max_documents_to_validate`](Self::max_documents_to_validate).
    pub fn max_documents_to_validate(mut self, max: i64) -> Self {
        self.max_documents_to_validate = Some(max);
        self
    }

    /// Sets [`start_etag`](Self::start_etag).
    pub fn start_etag(mut self, etag: i64) -> Self {
        self.start_etag = Some(etag);
        self
    }
}

/// Port of `StartValidateSchemaOperationResult`: what the server answers when a validation
/// starts. The command returns it as an [`OperationIdResult`] (C#'s
/// `OperationIdResult<StartValidateSchemaOperationResult>`), so
/// [`MaintenanceOperationExecutor::start`](crate::documents::operations::MaintenanceOperationExecutor::start)
/// can wait for the validation; convert with `From` to read it in this form.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct StartValidateSchemaOperationResult {
    /// Port of `ResponsibleNode`: the node running the validation.
    #[serde(default)]
    pub responsible_node: Option<String>,
    /// Port of `OperationId`.
    #[serde(default)]
    pub operation_id: i64,
}

impl From<OperationIdResult> for StartValidateSchemaOperationResult {
    fn from(value: OperationIdResult) -> Self {
        Self {
            responsible_node: value.operation_node_tag,
            operation_id: value.operation_id,
        }
    }
}

/// Port of `StartSchemaValidationOperation`: validates the documents already in a
/// collection against a JSON schema, in a background operation that completes with a
/// [`ValidateSchemaResult`]. Send it with
/// [`start`](crate::documents::operations::MaintenanceOperationExecutor::start) to wait for
/// the result.
#[derive(Debug, Clone)]
pub struct StartSchemaValidationOperation {
    parameters: StartSchemaValidationParameters,
}

impl StartSchemaValidationOperation {
    /// Port of `StartSchemaValidationOperation(parameters)`. Fails with
    /// [`Error::InvalidArgument`] for a blank schema or collection, a negative
    /// `max_error_messages` or a `max_documents_to_validate` that isn't positive, as in C#.
    pub fn new(parameters: StartSchemaValidationParameters) -> Result<Self> {
        if parameters.schema_definition.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Schema must be provided. (Parameter 'parameters')",
            ));
        }
        if parameters.collection.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Collection must be provided. (Parameter 'parameters')",
            ));
        }
        if parameters.max_error_messages.is_some_and(|max| max < 0) {
            return Err(Error::invalid_argument(
                "Property MaxErrorMessages must be >= 0. (Parameter 'parameters')",
            ));
        }
        if parameters
            .max_documents_to_validate
            .is_some_and(|max| max <= 0)
        {
            return Err(Error::invalid_argument(
                "Property MaxDocumentsToValidate must be > 0. (Parameter 'parameters')",
            ));
        }
        Ok(Self { parameters })
    }
}

impl MaintenanceOperation for StartSchemaValidationOperation {
    type Command = StartSchemaValidationCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(StartSchemaValidationCommand {
            body: RequestBody::json(&self.parameters)?,
            operation_id: None,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /databases/{database}/schema-validation/validate` (C#'s internal
/// `StartSchemaValidationCommand`).
#[derive(Debug, Clone)]
pub struct StartSchemaValidationCommand {
    body: RequestBody,
    operation_id: Option<i64>,
    raft_unique_request_id: String,
    result: Option<OperationIdResult>,
}

/// The body of a validation start: `OperationIdResult` plus `ResponsibleNode`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ValidationStarted {
    #[serde(default)]
    operation_id: i64,
    #[serde(default)]
    operation_node_tag: Option<String>,
    #[serde(default)]
    responsible_node: Option<String>,
}

impl RavenCommand for StartSchemaValidationCommand {
    type Result = OperationIdResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/schema-validation/validate",
            node.url, node.database
        );
        if let Some(operation_id) = self.operation_id {
            url.push_str(&format!("?operationId={operation_id}"));
        }
        Ok(RavenRequest::post(url).with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        let started: ValidationStarted = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the schema validation operation id", e))?;
        self.result = Some(OperationIdResult {
            operation_id: started.operation_id,
            operation_node_tag: started.operation_node_tag.or(started.responsible_node),
        });
        Ok(())
    }

    fn into_result(self) -> OperationIdResult {
        take_result(self.result, "StartSchemaValidationCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `ValidateSchemaProgress`: how far a running validation got.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ValidateSchemaProgress {
    /// Port of `ErrorCount`: documents that didn't match.
    #[serde(default)]
    pub error_count: i64,
    /// Port of `ValidatedCount`: documents checked.
    #[serde(default)]
    pub validated_count: i64,
}

impl ValidateSchemaProgress {
    /// The .NET type the server names in `$type`.
    pub(crate) const TYPE_NAME: &'static str =
        "Raven.Client.Documents.Operations.SchemaValidation.ValidateSchemaProgress";
}

/// Port of `ValidateSchemaResult`: the outcome of a validation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ValidateSchemaResult {
    /// Port of `ErrorCount`: documents that didn't match.
    #[serde(default)]
    pub error_count: i64,
    /// Port of `ValidatedCount`: documents checked.
    #[serde(default)]
    pub validated_count: i64,
    /// Port of `Errors`: the error message of each document that didn't match, by id (up to
    /// the parameters' `max_error_messages`).
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub errors: BTreeMap<String, String>,
    /// Port of `LastEtag`: the etag of the last document checked.
    #[serde(default)]
    pub last_etag: i64,
}

impl ValidateSchemaResult {
    /// The .NET type the server names in `$type`.
    pub(crate) const TYPE_NAME: &'static str =
        "Raven.Client.Documents.Operations.SchemaValidation.ValidateSchemaResult";
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> ServerNode {
        ServerNode::new("http://localhost:8080", "db")
    }

    #[test]
    fn configuration_round_trips_and_finds_collections_ignoring_case() {
        let definition = SchemaDefinition::new(r#"{"type":"object"}"#);
        let configuration = SchemaValidationConfiguration::new()
            .with_validator("Users", definition.clone())
            .with_validator("users", definition.clone().disabled(true));
        assert_eq!(configuration.validators_per_collection.len(), 1);
        assert!(configuration.validator("USERS").is_some_and(|v| v.disabled));
        assert!(!configuration.has_enabled_configuration());
        let configuration = configuration.with_validator("Orders", definition);
        assert!(configuration.has_enabled_configuration());
        assert!(
            !configuration
                .clone()
                .disabled(true)
                .has_enabled_configuration()
        );

        let json = serde_json::to_value(&configuration).unwrap();
        assert_eq!(json["Disabled"], false);
        assert_eq!(
            json["ValidatorsPerCollection"]["Orders"]["Schema"],
            r#"{"type":"object"}"#
        );
        assert!(
            json["ValidatorsPerCollection"]["Orders"]["LastModifiedTime"]
                .as_str()
                .is_some_and(|t| t.ends_with('Z'))
        );
        let back: SchemaValidationConfiguration = serde_json::from_value(json).unwrap();
        assert_eq!(back, configuration);
        let empty: SchemaValidationConfiguration =
            serde_json::from_str(r#"{"Disabled":true,"ValidatorsPerCollection":null}"#).unwrap();
        assert!(empty.disabled && empty.validators_per_collection.is_empty());
    }

    #[test]
    fn commands_build_csharps_requests() {
        let command = ConfigureSchemaValidationOperation::new(SchemaValidationConfiguration::new())
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command.create_request(&node()).unwrap();
        assert_eq!(request.method, http::Method::POST);
        assert_eq!(
            request.url,
            "http://localhost:8080/databases/db/admin/schema-validation/config"
        );
        assert!(command.raft_unique_request_id().is_some());

        let request = GetSchemaValidationConfigurationOperation::new()
            .get_command(&DocumentConventions::default())
            .unwrap()
            .create_request(&node())
            .unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(
            request.url,
            "http://localhost:8080/databases/db/schema-validation/config"
        );

        let operation = StartSchemaValidationOperation::new(
            StartSchemaValidationParameters::new("{}", "Users").max_error_messages(5),
        )
        .unwrap();
        let mut command = operation
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command.create_request(&node()).unwrap();
        assert_eq!(
            request.url,
            "http://localhost:8080/databases/db/schema-validation/validate"
        );
        assert_eq!(
            serde_json::to_value(&operation.parameters).unwrap(),
            serde_json::json!({
                "SchemaDefinition": "{}",
                "Collection": "Users",
                "MaxErrorMessages": 5,
                "MaxDocumentsToValidate": null,
                "StartEtag": null,
            })
        );
        command
            .set_response(Some(br#"{"OperationId":7,"ResponsibleNode":"A"}"#), false)
            .unwrap();
        let result = command.into_result();
        assert_eq!(
            (result.operation_id, result.operation_node_tag.as_deref()),
            (7, Some("A"))
        );
    }

    #[test]
    fn start_checks_its_parameters_like_csharp() {
        for (parameters, message) in [
            (
                StartSchemaValidationParameters::new(" ", "Users"),
                "Schema must be provided.",
            ),
            (
                StartSchemaValidationParameters::new("{}", ""),
                "Collection must be provided.",
            ),
            (
                StartSchemaValidationParameters::new("{}", "Users").max_error_messages(-1),
                "Property MaxErrorMessages must be >= 0.",
            ),
            (
                StartSchemaValidationParameters::new("{}", "Users").max_documents_to_validate(0),
                "Property MaxDocumentsToValidate must be > 0.",
            ),
        ] {
            let error = StartSchemaValidationOperation::new(parameters).unwrap_err();
            assert!(matches!(error, Error::InvalidArgument { .. }), "{error}");
            assert!(error.to_string().contains(message), "{error}");
        }
    }
}
