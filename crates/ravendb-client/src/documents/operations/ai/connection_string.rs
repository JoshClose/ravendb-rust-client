//! Port of `Raven.Client/Documents/Operations/AI/AiConnectionString.cs`, with `AiConnectorType`
//! and `AiModelType`.
//!
//! Not ported: `Compare` and `IsEqual` (the server compares connection strings to decide
//! whether embeddings must be generated again), `ToJson`/`ToAuditJson`, and the internal
//! `GenerateIdentifier`, `EnsureIdentifier`, `UsingEncryptedCommunicationChannel` and
//! `GetActiveProviderInstance` (server-side).

use super::identifier;
use super::{
    AnthropicSettings, AzureOpenAiSettings, EmbeddedSettings, GoogleSettings, HuggingFaceSettings,
    MistralAiSettings, OllamaSettings, OpenAiSettings, VertexSettings,
};
use crate::documents::operations::connection_strings::{
    ConnectionString, ConnectionStringType, UsedBy,
};
use crate::exceptions::Result;
use crate::util::macros::server_enum;
use serde::{Deserialize, Serialize};

server_enum! {
    /// Port of `AiConnectorType`: the AI provider of a connection string.
    pub enum AiConnectorType {
        /// `None`.
        None,
        /// `OpenAi`.
        OpenAi,
        /// `AzureOpenAi`.
        AzureOpenAi,
        /// `Ollama`.
        Ollama,
        /// `Embedded`: the model built into RavenDB.
        Embedded,
        /// `Google`.
        Google,
        /// `HuggingFace`.
        HuggingFace,
        /// `MistralAi`.
        MistralAi,
        /// `Vertex`.
        Vertex,
        /// `Anthropic`.
        Anthropic,
    }
}

server_enum! {
    /// Port of `AiModelType`: what a connection string's model is used for.
    pub enum AiModelType {
        /// `TextEmbeddings`: embeddings generation.
        TextEmbeddings,
        /// `Chat`: GenAI tasks and AI agents.
        Chat,
    }
}

/// Port of `AiConnectionString`: an AI model, with the settings of exactly one provider.
/// The settings types hide their secrets in `Debug`.
///
/// ```
/// use ravendb_client::documents::operations::ai::{AiConnectionString, AiModelType, OpenAiSettings};
///
/// let cs = AiConnectionString::new("open-ai", AiModelType::Chat)
///     .with_open_ai(OpenAiSettings::new("sk-…", "https://api.openai.com/v1", "gpt-4o-mini"));
/// assert_eq!(cs.identifier.as_deref(), Some("open-ai"));
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiConnectionString {
    /// Port of `Identifier`: lowercase letters, digits and hyphens. AI tasks and queries name
    /// the connection string by it; the server makes one from the name when it is `None`.
    pub identifier: Option<String>,
    /// Port of `OpenAiSettings`.
    pub open_ai_settings: Option<OpenAiSettings>,
    /// Port of `AzureOpenAiSettings`.
    pub azure_open_ai_settings: Option<AzureOpenAiSettings>,
    /// Port of `OllamaSettings`.
    pub ollama_settings: Option<OllamaSettings>,
    /// Port of `EmbeddedSettings`.
    pub embedded_settings: Option<EmbeddedSettings>,
    /// Port of `GoogleSettings`.
    pub google_settings: Option<GoogleSettings>,
    /// Port of `HuggingFaceSettings`.
    pub hugging_face_settings: Option<HuggingFaceSettings>,
    /// Port of `MistralAiSettings`.
    pub mistral_ai_settings: Option<MistralAiSettings>,
    /// Port of `VertexSettings`.
    pub vertex_settings: Option<VertexSettings>,
    /// Port of `AnthropicSettings`.
    pub anthropic_settings: Option<AnthropicSettings>,
    /// C#'s computed `Type`, written but never read.
    #[serde(rename = "Type", skip_deserializing)]
    connection_string_type: ConnectionStringType,
    /// Port of `ModelType`.
    pub model_type: AiModelType,
    /// Port of `Name`.
    pub name: Option<String>,
    /// C#'s internal `UsedBy`, always written empty.
    #[serde(skip_deserializing)]
    used_by: UsedBy,
}

impl Default for AiConnectionString {
    fn default() -> Self {
        Self {
            identifier: None,
            open_ai_settings: None,
            azure_open_ai_settings: None,
            ollama_settings: None,
            embedded_settings: None,
            google_settings: None,
            hugging_face_settings: None,
            mistral_ai_settings: None,
            vertex_settings: None,
            anthropic_settings: None,
            connection_string_type: ConnectionStringType::Ai,
            model_type: AiModelType::TextEmbeddings,
            name: None,
            used_by: UsedBy,
        }
    }
}

impl AiConnectionString {
    /// A connection string named `name` (also its identifier) for `model_type`, without
    /// provider settings yet: add them with one of the `with_…` methods.
    pub fn new(name: impl Into<String>, model_type: AiModelType) -> Self {
        let name = name.into();
        Self {
            identifier: Some(name.clone()),
            name: Some(name),
            model_type,
            ..Self::default()
        }
    }

    /// Sets the identifier.
    pub fn with_identifier(mut self, identifier: impl Into<String>) -> Self {
        self.identifier = Some(identifier.into());
        self
    }

    /// Uses OpenAI (or a service with OpenAI's API).
    pub fn with_open_ai(mut self, settings: OpenAiSettings) -> Self {
        self.open_ai_settings = Some(settings);
        self
    }

    /// Uses Azure OpenAI.
    pub fn with_azure_open_ai(mut self, settings: AzureOpenAiSettings) -> Self {
        self.azure_open_ai_settings = Some(settings);
        self
    }

    /// Uses Ollama.
    pub fn with_ollama(mut self, settings: OllamaSettings) -> Self {
        self.ollama_settings = Some(settings);
        self
    }

    /// Uses the embeddings model built into RavenDB.
    pub fn with_embedded(mut self, settings: EmbeddedSettings) -> Self {
        self.embedded_settings = Some(settings);
        self
    }

    /// Uses Google AI.
    pub fn with_google(mut self, settings: GoogleSettings) -> Self {
        self.google_settings = Some(settings);
        self
    }

    /// Uses Hugging Face.
    pub fn with_hugging_face(mut self, settings: HuggingFaceSettings) -> Self {
        self.hugging_face_settings = Some(settings);
        self
    }

    /// Uses Mistral AI.
    pub fn with_mistral_ai(mut self, settings: MistralAiSettings) -> Self {
        self.mistral_ai_settings = Some(settings);
        self
    }

    /// Uses Vertex AI.
    pub fn with_vertex(mut self, settings: VertexSettings) -> Self {
        self.vertex_settings = Some(settings);
        self
    }

    /// Uses Anthropic.
    pub fn with_anthropic(mut self, settings: AnthropicSettings) -> Self {
        self.anthropic_settings = Some(settings);
        self
    }

    /// Port of `GetActiveProvider`: the provider whose settings are set (the first one, in
    /// C#'s order, when several are).
    pub fn active_provider(&self) -> AiConnectorType {
        if self.open_ai_settings.is_some() {
            AiConnectorType::OpenAi
        } else if self.azure_open_ai_settings.is_some() {
            AiConnectorType::AzureOpenAi
        } else if self.ollama_settings.is_some() {
            AiConnectorType::Ollama
        } else if self.embedded_settings.is_some() {
            AiConnectorType::Embedded
        } else if self.google_settings.is_some() {
            AiConnectorType::Google
        } else if self.hugging_face_settings.is_some() {
            AiConnectorType::HuggingFace
        } else if self.mistral_ai_settings.is_some() {
            AiConnectorType::MistralAi
        } else if self.vertex_settings.is_some() {
            AiConnectorType::Vertex
        } else if self.anthropic_settings.is_some() {
            AiConnectorType::Anthropic
        } else {
            AiConnectorType::None
        }
    }

    /// Port of the internal `ValidateIdentifier`: what is wrong with
    /// [`identifier`](Self::identifier) (an empty list when it is valid).
    pub fn validate_identifier(&self) -> Vec<String> {
        identifier::validate(self.identifier.as_deref())
    }
}

impl ConnectionString for AiConnectionString {
    fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    fn connection_string_type(&self) -> ConnectionStringType {
        ConnectionStringType::Ai
    }

    fn validate_impl(&mut self, errors: &mut Vec<String>) -> Result<()> {
        let mut configured = Vec::new();
        macro_rules! check {
            ($($field:ident: $type_name:literal),* $(,)?) => {
                $(
                    if let Some(settings) = &self.$field {
                        settings.validate_fields(errors);
                        configured.push($type_name);
                    }
                )*
            };
        }
        check!(
            open_ai_settings: "OpenAiSettings",
            azure_open_ai_settings: "AzureOpenAiSettings",
            ollama_settings: "OllamaSettings",
            embedded_settings: "EmbeddedSettings",
            google_settings: "GoogleSettings",
            hugging_face_settings: "HuggingFaceSettings",
            mistral_ai_settings: "MistralAiSettings",
            vertex_settings: "VertexSettings",
            anthropic_settings: "AnthropicSettings",
        );
        match configured.len() {
            0 => errors.push(
                "At least one of the following settings must be set: OpenAiSettings, \
                 AzureOpenAiSettings, OllamaSettings, EmbeddedSettings, GoogleSettings, \
                 HuggingFaceSettings, MistralAiSettings, VertexSettings, AnthropicSettings"
                    .to_owned(),
            ),
            1 => {}
            _ => errors.push(format!(
                "Only one of the following settings can be set: {}",
                configured.join(", ")
            )),
        }
        if self.anthropic_settings.is_some() && self.model_type == AiModelType::TextEmbeddings {
            errors.push(
                "'Anthropic' does not support the 'TextEmbeddings' model type; it can only be \
                 used for 'Chat'."
                    .to_owned(),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_the_provider_settings() {
        let mut errors = Vec::new();
        let mut none = AiConnectionString::new("ai", AiModelType::Chat);
        assert!(!none.validate(&mut errors).unwrap());
        assert!(errors[0].starts_with("At least one of the following settings must be set"));

        errors.clear();
        let mut two = AiConnectionString::new("ai", AiModelType::TextEmbeddings)
            .with_embedded(EmbeddedSettings::new())
            .with_anthropic(AnthropicSettings::new("k", "m"));
        assert!(!two.validate(&mut errors).unwrap());
        assert_eq!(
            errors,
            [
                "Only one of the following settings can be set: EmbeddedSettings, AnthropicSettings",
                "'Anthropic' does not support the 'TextEmbeddings' model type; it can only be used for 'Chat'.",
            ]
        );
        assert_eq!(two.active_provider(), AiConnectorType::Embedded);

        errors.clear();
        let mut ok = AiConnectionString::new("ai", AiModelType::TextEmbeddings)
            .with_embedded(EmbeddedSettings::new());
        assert!(ok.validate(&mut errors).unwrap(), "{errors:?}");
    }
}
