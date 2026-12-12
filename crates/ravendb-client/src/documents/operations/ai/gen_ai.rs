//! Port of `Raven.Client/Documents/Operations/AI/GenAiConfiguration.cs`, with
//! `GenAiTransformation`.
//!
//! C#'s base classes (`AbstractAiIntegrationConfiguration`, `EtlConfiguration<AiConnectionString>`)
//! become fields after the class's own, in the order C#'s serializer writes them. C# computes
//! the task's `Transforms` from [`collection`](GenAiConfiguration::collection) and the script,
//! and doesn't send them; this type has no `transforms` either, and doesn't implement
//! [`EtlConfiguration`](crate::documents::operations::etl::EtlConfiguration): add and update
//! the task with [`AddGenAiOperation`](super::AddGenAiOperation) and
//! [`UpdateGenAiOperation`](super::UpdateGenAiOperation).
//!
//! Not ported: `GetDestination`, `UsingEncryptedCommunicationChannel`, the computed
//! `AiConnectorType` (not sent), `ToJson`, and the internal `Compare` and
//! `ApplyHashVersionBackwardCompatibility` (server-side).

use super::agents::AiAgentToolQuery;
use super::{AiConnectionString, AiModelType, identifier};
use crate::documents::operations::connection_strings::ConnectionString;
use crate::documents::operations::etl::EtlType;
use crate::exceptions::Result;
use serde::{Deserialize, Serialize};

pub(crate) const TRANSFORMATION_NAME: &str = "GenAi-transform-script";

/// Port of `GenAiConfiguration`: an ongoing task that sends each document of a collection,
/// as the script's `ai.genContext(…)` shapes it, to a [`Chat`](AiModelType::Chat) model with
/// a prompt, and applies the answer to the document with an update script.
///
/// ```
/// use ravendb_client::documents::operations::ai::{GenAiConfiguration, GenAiTransformation};
///
/// let mut task = GenAiConfiguration::new("spam-filter", "chat-model", "Comments");
/// task.gen_ai_transformation = Some(GenAiTransformation::new("ai.genContext({ Text: this.Text });"));
/// task.prompt = Some("Is this comment spam?".to_owned());
/// task.sample_object = Some(r#"{"Spam": true}"#.to_owned());
/// task.update_script = Some("this.Spam = $output.Spam;".to_owned());
/// assert!(task.validate(true, None, true).unwrap().is_empty());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct GenAiConfiguration {
    /// Port of the internal `Version`, which the server sets; kept as read.
    version: Option<i32>,
    /// Port of `Identifier`: lowercase letters, digits and hyphens.
    pub identifier: Option<String>,
    /// Port of `Collection`: the collection whose documents the task processes.
    pub collection: Option<String>,
    /// C#'s computed `EtlType`, written but never read.
    #[serde(skip_deserializing)]
    etl_type: EtlType,
    /// Port of `GenAiTransformation`: the script that builds the context sent to the model.
    pub gen_ai_transformation: Option<GenAiTransformation>,
    /// Port of `Prompt`: what the model is asked about each context.
    pub prompt: Option<String>,
    /// Port of `JsonSchema`: the schema of the model's answer (or give a sample object).
    pub json_schema: Option<String>,
    /// Port of `SampleObject`: an example of the model's answer (or give a schema).
    pub sample_object: Option<String>,
    /// Port of `UpdateScript`: applies the answer (`$output`) to the document.
    pub update_script: Option<String>,
    /// Port of `MaxConcurrency`: requests to the model in parallel (4 by default).
    pub max_concurrency: i32,
    /// Port of `Queries`: queries the model may run for more context.
    #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
    pub queries: Vec<AiAgentToolQuery>,
    /// Port of `EnableTracing`.
    pub enable_tracing: bool,
    /// Port of `ExpirationInSec`: how long the traces are kept.
    pub expiration_in_sec: Option<i32>,
    /// Port of `TaskId`: set by the server.
    pub task_id: i64,
    /// Port of `Name`: the task's name.
    pub name: Option<String>,
    /// Port of `MentorNode`.
    pub mentor_node: Option<String>,
    /// Port of `PinToMentorNode`.
    pub pin_to_mentor_node: bool,
    /// Port of `ConnectionStringName`: an AI connection string.
    pub connection_string_name: Option<String>,
    /// Port of the internal `TestMode` (always `false` here).
    #[serde(skip_deserializing)]
    test_mode: bool,
    /// Port of `Disabled`.
    pub disabled: bool,
    /// Port of `AllowEtlOnNonEncryptedChannel`.
    pub allow_etl_on_non_encrypted_channel: bool,
}

impl Default for GenAiConfiguration {
    fn default() -> Self {
        Self {
            version: None,
            identifier: None,
            collection: None,
            etl_type: EtlType::GenAi,
            gen_ai_transformation: None,
            prompt: None,
            json_schema: None,
            sample_object: None,
            update_script: None,
            max_concurrency: 4,
            queries: Vec::new(),
            enable_tracing: false,
            expiration_in_sec: None,
            task_id: 0,
            name: None,
            mentor_node: None,
            pin_to_mentor_node: false,
            connection_string_name: None,
            test_mode: false,
            disabled: false,
            allow_etl_on_non_encrypted_channel: false,
        }
    }
}

impl GenAiConfiguration {
    /// A task named `name` (also its identifier) for `collection`, with the connection string
    /// `connection_string_name`. Set the script, prompt, schema or sample object, and update
    /// script before adding it.
    pub fn new(
        name: impl Into<String>,
        connection_string_name: impl Into<String>,
        collection: impl Into<String>,
    ) -> Self {
        let name = name.into();
        Self {
            identifier: Some(name.clone()),
            name: Some(name),
            connection_string_name: Some(connection_string_name.into()),
            collection: Some(collection.into()),
            ..Self::default()
        }
    }

    /// Port of `GetDefaultTaskName`: the identifier.
    pub fn default_task_name(&self) -> Option<&str> {
        self.identifier.as_deref()
    }

    /// Port of `GenerateIdentifier`: an identifier made from the name (lowercase ASCII
    /// letters and digits, with hyphens for the rest), or `None` when the name has none of
    /// those (where C# throws).
    pub fn generate_identifier(&self) -> Option<String> {
        identifier::generate(self.name.as_deref()?)
    }

    /// Port of `Validate`: what is wrong with the task (an empty list when it is valid).
    /// `validate_name` checks the name, `validate_identifier` the identifier; `connection`,
    /// when given, is validated too and must be a `Chat` connection string.
    pub fn validate(
        &self,
        validate_name: bool,
        connection: Option<&mut AiConnectionString>,
        validate_identifier: bool,
    ) -> Result<Vec<String>> {
        let mut errors = Vec::new();
        if validate_identifier {
            errors.extend(identifier::validate(self.identifier.as_deref()));
        }
        if validate_name && self.name.as_deref().is_none_or(str::is_empty) {
            errors.push("Name of GenAi configuration cannot be empty".to_owned());
        }
        if self
            .connection_string_name
            .as_deref()
            .is_none_or(str::is_empty)
        {
            errors.push("ConnectionStringName cannot be empty".to_owned());
        }
        if let Some(connection) = connection {
            connection.validate(&mut errors)?;
            if connection.model_type != AiModelType::Chat {
                errors.push("ModelType of GenAI configuration must be Chat".to_owned());
            }
        }
        if self.collection.as_deref().is_none_or(str::is_empty) {
            errors.push("Collection must be provided".to_owned());
        }
        match &self.gen_ai_transformation {
            None => errors.push("GenAiTransformation must be specified".to_owned()),
            Some(transformation) => {
                if let Err(error) = transformation.validate_script() {
                    errors.push(error);
                }
            }
        }
        if self.prompt.as_deref().is_none_or(str::is_empty) {
            errors.push("Prompt must be provided".to_owned());
        }
        if self.json_schema.as_deref().is_none_or(str::is_empty)
            && self.sample_object.as_deref().is_none_or(str::is_empty)
        {
            errors.push("You must provide either a JSON schema or a sample object".to_owned());
        }
        if self.update_script.as_deref().is_none_or(str::is_empty) {
            errors.push("You must provide an update function".to_owned());
        }
        Ok(errors)
    }
}

/// Port of `GenAiTransformation`: the script that builds the context of each document with
/// `ai.genContext(…)`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct GenAiTransformation {
    /// Port of `Script`.
    pub script: Option<String>,
}

impl GenAiTransformation {
    /// A transformation running `script`.
    pub fn new(script: impl Into<String>) -> Self {
        Self {
            script: Some(script.into()),
        }
    }

    /// Port of `ValidateScript`: the script must call `ai.genContext`.
    pub fn validate_script(&self) -> std::result::Result<(), String> {
        if self
            .script
            .as_deref()
            .is_some_and(|s| s.contains("ai.genContext"))
        {
            Ok(())
        } else {
            Err("You must call the ai.genContext(ctx) function in your script".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_as_csharp() {
        let task = GenAiConfiguration {
            name: Some("x".to_owned()),
            gen_ai_transformation: Some(GenAiTransformation::new("this")),
            ..GenAiConfiguration::default()
        };
        assert_eq!(
            task.validate(true, None, true).unwrap(),
            [
                "Identifier cannot be empty or contain only whitespace;",
                "ConnectionStringName cannot be empty",
                "Collection must be provided",
                "You must call the ai.genContext(ctx) function in your script",
                "Prompt must be provided",
                "You must provide either a JSON schema or a sample object",
                "You must provide an update function",
            ]
        );
    }
}
