//! Port of `Raven.Client/Documents/Operations/AI/EmbeddingsGenerationConfiguration.cs`, with
//! `EmbeddingPathConfiguration` and `EmbeddingsTransformation`.
//!
//! C#'s base classes (`AbstractAiIntegrationConfiguration`, `EtlConfiguration<AiConnectionString>`)
//! become fields after the class's own, in the order C#'s serializer writes them. C# computes
//! the task's `Transforms` from [`collection`](EmbeddingsGenerationConfiguration::collection)
//! and the script, and doesn't send them; this type has no `transforms` either, and doesn't
//! implement [`EtlConfiguration`](crate::documents::operations::etl::EtlConfiguration): add and
//! update the task with
//! [`AddEmbeddingsGenerationOperation`](super::AddEmbeddingsGenerationOperation) and
//! [`UpdateEmbeddingsGenerationOperation`](super::UpdateEmbeddingsGenerationOperation).
//!
//! Not ported: `GetDestination`, `UsingEncryptedCommunicationChannel`, the computed
//! `AiConnectorType` (not sent), `ToJson`, and the internal `Compare` and identifier helpers.

use super::{AiConnectionString, AiModelType, ChunkingMethod, ChunkingOptions, identifier};
use crate::documents::indexes::vector::VectorEmbeddingType;
use crate::documents::operations::connection_strings::ConnectionString;
use crate::documents::operations::etl::EtlType;
use crate::exceptions::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const PATHS_TRANSFORMATION_NAME: &str = "embeddings-from-paths";
const SCRIPT_TRANSFORMATION_NAME: &str = "embeddings-transform-script";
const DAY: u64 = 24 * 60 * 60;

/// Port of `EmbeddingsGenerationConfiguration`: an ongoing task that generates embeddings for
/// the documents of a collection, from document paths or from a script, with a
/// [`TextEmbeddings`](AiModelType::TextEmbeddings) connection string.
///
/// ```
/// use ravendb_client::documents::operations::ai::{
///     ChunkingMethod, ChunkingOptions, EmbeddingPathConfiguration,
///     EmbeddingsGenerationConfiguration,
/// };
///
/// let task = EmbeddingsGenerationConfiguration::new("products", "embeddings-model", "Products")
///     .with_path(EmbeddingPathConfiguration::new(
///         "Description",
///         ChunkingOptions::new(ChunkingMethod::PlainTextSplit, 256),
///     ));
/// assert_eq!(task.identifier.as_deref(), Some("products"));
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct EmbeddingsGenerationConfiguration {
    /// Port of `Identifier`: lowercase letters, digits and hyphens. Queries name the
    /// embeddings by it.
    pub identifier: Option<String>,
    /// Port of `Collection`: the collection whose documents get embeddings.
    pub collection: Option<String>,
    /// Port of `EmbeddingsPathConfigurations`: the document paths to embed, each with its
    /// chunking options (instead of a script).
    pub embeddings_path_configurations: Option<Vec<EmbeddingPathConfiguration>>,
    /// Port of `EmbeddingsTransformation`: a script calling `embeddings.generate(…)` (instead
    /// of paths).
    pub embeddings_transformation: Option<EmbeddingsTransformation>,
    /// Port of `Quantization`: how the embeddings are stored (not `Text`).
    pub quantization: VectorEmbeddingType,
    /// Port of `ChunkingOptionsForQuerying`: how query terms are chunked. Required.
    pub chunking_options_for_querying: Option<ChunkingOptions>,
    /// Port of `EmbeddingsCacheExpiration`: how long generated embeddings stay cached (90 days
    /// by default).
    #[serde(with = "crate::serde::time_span")]
    pub embeddings_cache_expiration: Duration,
    /// Port of `EmbeddingsCacheForQueryingExpiration`: how long the embeddings of query terms
    /// stay cached (14 days by default).
    #[serde(with = "crate::serde::time_span")]
    pub embeddings_cache_for_querying_expiration: Duration,
    /// Port of `StoreChunkText`: also store the text of each chunk.
    pub store_chunk_text: bool,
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
    /// Port of `Disabled`.
    pub disabled: bool,
    /// Port of `AllowEtlOnNonEncryptedChannel`.
    pub allow_etl_on_non_encrypted_channel: bool,
}

impl Default for EmbeddingsGenerationConfiguration {
    fn default() -> Self {
        Self {
            identifier: None,
            collection: None,
            embeddings_path_configurations: None,
            embeddings_transformation: None,
            quantization: VectorEmbeddingType::Single,
            chunking_options_for_querying: None,
            embeddings_cache_expiration: Duration::from_secs(90 * DAY),
            embeddings_cache_for_querying_expiration: Duration::from_secs(14 * DAY),
            store_chunk_text: false,
            task_id: 0,
            name: None,
            mentor_node: None,
            pin_to_mentor_node: false,
            connection_string_name: None,
            disabled: false,
            allow_etl_on_non_encrypted_channel: false,
        }
    }
}

impl EmbeddingsGenerationConfiguration {
    /// A task named `name` (also its identifier) for `collection`, with the connection string
    /// `connection_string_name`. Query chunking defaults to plain text split at 512 tokens;
    /// add paths with [`with_path`](Self::with_path) or a script with
    /// [`with_transformation`](Self::with_transformation).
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
            chunking_options_for_querying: Some(ChunkingOptions::default()),
            ..Self::default()
        }
    }

    /// Adds a document path to embed.
    pub fn with_path(mut self, path: EmbeddingPathConfiguration) -> Self {
        self.embeddings_path_configurations
            .get_or_insert_with(Vec::new)
            .push(path);
        self
    }

    /// Embeds what a script returns instead of paths.
    pub fn with_transformation(mut self, transformation: EmbeddingsTransformation) -> Self {
        self.embeddings_transformation = Some(transformation);
        self
    }

    /// Port of `GetDefaultTaskName`: the identifier.
    pub fn default_task_name(&self) -> Option<&str> {
        self.identifier.as_deref()
    }

    /// The name of the task's only script (C#'s internal `TransformationName`), which
    /// [`UpdateEmbeddingsGenerationOperation`](super::UpdateEmbeddingsGenerationOperation)
    /// resets.
    pub(crate) fn transformation_name(&self) -> &'static str {
        if self.embeddings_transformation.is_some() {
            SCRIPT_TRANSFORMATION_NAME
        } else {
            PATHS_TRANSFORMATION_NAME
        }
    }

    /// Port of `Validate`: what is wrong with the task (an empty list when it is valid).
    /// `validate_name` checks the name, `validate_identifier` the identifier; `connection`,
    /// when given, is validated too and must be a `TextEmbeddings` connection string.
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
            errors.push("Name of Embeddings Generation configuration cannot be empty".to_owned());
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
            if connection.model_type != AiModelType::TextEmbeddings {
                errors.push(
                    "ModelType of Embeddings Generation configuration must be TextEmbeddings"
                        .to_owned(),
                );
            }
        }
        if self.collection.as_deref().is_none_or(str::is_empty) {
            errors.push("Collection must be provided".to_owned());
        }
        let no_paths = self
            .embeddings_path_configurations
            .as_ref()
            .is_none_or(Vec::is_empty);
        let no_script = self
            .embeddings_transformation
            .as_ref()
            .is_none_or(|t| t.script.as_deref().is_none_or(str::is_empty));
        if no_paths && no_script {
            errors.push(
                "Configuration must have either EmbeddingsPathConfigurations or \
                 EmbeddingsTransformation script specified"
                    .to_owned(),
            );
        }
        for path in self.embeddings_path_configurations.iter().flatten() {
            let name = path.path.as_deref().unwrap_or_default();
            match &path.chunking_options {
                Some(options) => options.validate(name, &mut errors),
                None => errors.push(format!("Path '{name}': ChunkingOptions must be provided.")),
            }
        }
        if let Some(transformation) = &self.embeddings_transformation {
            transformation.validate(&mut errors);
        }
        if self.quantization == VectorEmbeddingType::Text {
            errors.push("Quantization cannot be Text".to_owned());
        }
        match &self.chunking_options_for_querying {
            None => errors.push("ChunkingOptionsForQuerying must be provided.".to_owned()),
            Some(options) => {
                if options.max_tokens_per_chunk <= 0 {
                    errors.push(
                        "ChunkingOptionsForQuerying must be specified with MaxTokensPerChunk \
                         greater than 0."
                            .to_owned(),
                    );
                }
                if options.overlap_tokens < 0 {
                    errors.push(
                        "ChunkingOptionsForQuerying must be specified with OverlapTokens \
                         greater than, or equal to 0."
                            .to_owned(),
                    );
                }
            }
        }
        Ok(errors)
    }

    /// Port of the internal `GenerateIdentifier`: an identifier made from the name (lowercase
    /// ASCII letters and digits, with hyphens for the rest), or `None` when the name has
    /// none of those.
    pub fn generate_identifier(&self) -> Option<String> {
        identifier::generate(self.name.as_deref()?)
    }
}

// The form C#'s serializer writes: the computed `EtlType` after `Identifier`, the internal
// `TransformationName` after `StoreChunkText`, and the internal `TestMode` (always false).
impl Serialize for EmbeddingsGenerationConfiguration {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct Wire<'a> {
            identifier: &'a Option<String>,
            etl_type: EtlType,
            collection: &'a Option<String>,
            embeddings_path_configurations: &'a Option<Vec<EmbeddingPathConfiguration>>,
            embeddings_transformation: &'a Option<EmbeddingsTransformation>,
            quantization: &'a VectorEmbeddingType,
            chunking_options_for_querying: &'a Option<ChunkingOptions>,
            #[serde(with = "crate::serde::time_span")]
            embeddings_cache_expiration: Duration,
            #[serde(with = "crate::serde::time_span")]
            embeddings_cache_for_querying_expiration: Duration,
            store_chunk_text: bool,
            transformation_name: &'static str,
            task_id: i64,
            name: &'a Option<String>,
            mentor_node: &'a Option<String>,
            pin_to_mentor_node: bool,
            connection_string_name: &'a Option<String>,
            test_mode: bool,
            disabled: bool,
            allow_etl_on_non_encrypted_channel: bool,
        }
        Wire {
            identifier: &self.identifier,
            etl_type: EtlType::EmbeddingsGeneration,
            collection: &self.collection,
            embeddings_path_configurations: &self.embeddings_path_configurations,
            embeddings_transformation: &self.embeddings_transformation,
            quantization: &self.quantization,
            chunking_options_for_querying: &self.chunking_options_for_querying,
            embeddings_cache_expiration: self.embeddings_cache_expiration,
            embeddings_cache_for_querying_expiration: self.embeddings_cache_for_querying_expiration,
            store_chunk_text: self.store_chunk_text,
            transformation_name: self.transformation_name(),
            task_id: self.task_id,
            name: &self.name,
            mentor_node: &self.mentor_node,
            pin_to_mentor_node: self.pin_to_mentor_node,
            connection_string_name: &self.connection_string_name,
            test_mode: false,
            disabled: self.disabled,
            allow_etl_on_non_encrypted_channel: self.allow_etl_on_non_encrypted_channel,
        }
        .serialize(serializer)
    }
}

/// Port of `EmbeddingPathConfiguration`: a document path to embed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct EmbeddingPathConfiguration {
    /// Port of `Path`: for example `Description` or `Lines[].Text`.
    pub path: Option<String>,
    /// Port of `ChunkingOptions`. Required.
    pub chunking_options: Option<ChunkingOptions>,
}

impl EmbeddingPathConfiguration {
    /// Embeds `path`, chunked with `chunking_options`.
    pub fn new(path: impl Into<String>, chunking_options: ChunkingOptions) -> Self {
        Self {
            path: Some(path.into()),
            chunking_options: Some(chunking_options),
        }
    }
}

/// Port of `EmbeddingsTransformation`: a script whose `embeddings.generate(…)` calls give the
/// text to embed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct EmbeddingsTransformation {
    /// Port of `Script`.
    pub script: Option<String>,
    /// Port of `ChunkingOptions`: plain text split at 256 tokens by default.
    pub chunking_options: ChunkingOptions,
}

impl Default for EmbeddingsTransformation {
    fn default() -> Self {
        Self {
            script: None,
            chunking_options: ChunkingOptions::new(ChunkingMethod::PlainTextSplit, 256),
        }
    }
}

impl EmbeddingsTransformation {
    /// A transformation running `script`.
    pub fn new(script: impl Into<String>) -> Self {
        Self {
            script: Some(script.into()),
            ..Self::default()
        }
    }

    // Port of the internal Validate.
    fn validate(&self, errors: &mut Vec<String>) {
        if !self
            .script
            .as_deref()
            .is_some_and(|s| s.contains("embeddings.generate"))
        {
            errors.push("Transformation script must use embeddings.generate method.".to_owned());
        }
        self.chunking_options
            .validate("embeddings.generate", errors);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::ai::EmbeddedSettings;

    #[test]
    fn validates_as_csharp() {
        let mut task = EmbeddingsGenerationConfiguration::new("Bad Id", "", "");
        task.quantization = VectorEmbeddingType::Text;
        task.chunking_options_for_querying = None;
        let mut connection = AiConnectionString::new("chat", AiModelType::Chat)
            .with_embedded(EmbeddedSettings::new());
        let errors = task.validate(true, Some(&mut connection), true).unwrap();
        assert_eq!(
            errors,
            [
                "Identifier contains uppercase letters;",
                "Identifier contains invalid characters: 'B', ' ', 'I'. Only lowercase letters (a-z), numbers (0-9) and hyphens (-) are allowed.",
                "ConnectionStringName cannot be empty",
                "ModelType of Embeddings Generation configuration must be TextEmbeddings",
                "Collection must be provided",
                "Configuration must have either EmbeddingsPathConfigurations or EmbeddingsTransformation script specified",
                "Quantization cannot be Text",
                "ChunkingOptionsForQuerying must be provided.",
            ]
        );

        let script = EmbeddingsGenerationConfiguration::new("ok", "cs", "Products")
            .with_transformation(EmbeddingsTransformation::new("return this.Name;"));
        assert_eq!(
            script.validate(true, None, true).unwrap(),
            ["Transformation script must use embeddings.generate method."]
        );
        assert_eq!(script.transformation_name(), "embeddings-transform-script");
        assert_eq!(
            EmbeddingsGenerationConfiguration::new("Café Products!", "cs", "c")
                .generate_identifier()
                .as_deref(),
            Some("cafe-products")
        );
    }
}
