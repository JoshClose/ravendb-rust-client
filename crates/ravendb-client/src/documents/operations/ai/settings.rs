//! Ports of the AI provider settings in `Raven.Client/Documents/Operations/AI`:
//! `AbstractAiSettings`, `OpenAiBaseSettings`, `OpenAiSettings`, `AzureOpenAiSettings`,
//! `GoogleSettings` (with `GoogleAIVersion`), `OllamaSettings`, `EmbeddedSettings`,
//! `HuggingFaceSettings`, `MistralAiSettings`, `VertexSettings` (with `VertexAIVersion`) and
//! `AnthropicSettings`.
//!
//! C#'s abstract `AbstractAiSettings` and `OpenAiBaseSettings` become fields of each struct, in
//! the order C#'s serializer writes them (the class's own properties, then the base classes').
//! Each struct's `validate_fields` is C#'s `ValidateFields`.
//!
//! Not ported: `Compare` and `AiSettingsCompareDifferences` (the server uses them to decide
//! whether embeddings must be generated again), `ToJson` (the server's form, which leaves out
//! unset properties and reads back the same), the internal `IAiSettings` and
//! `GetBaseEndpointUri` (the server builds the provider URLs), and the obsolete
//! `OpenAiReasoningEffort` enum (`reasoning_effort` is a string, as in C#).

use crate::util::macros::{debug_with_secrets, server_enum};
use serde::{Deserialize, Serialize};

fn is_blank(value: &Option<String>) -> bool {
    value.as_deref().is_none_or(|v| v.trim().is_empty())
}

fn require(errors: &mut Vec<String>, value: &Option<String>, name: &str) {
    if is_blank(value) {
        errors.push(format!("Value of `{name}` field cannot be empty."));
    }
}

// Port of AbstractAiSettings.ValidateFields.
fn validate_base(errors: &mut Vec<String>, embeddings_max_concurrent_batches: Option<i32>) {
    if embeddings_max_concurrent_batches.is_some_and(|v| v <= 0) {
        errors.push(
            "Value of `EmbeddingsMaxConcurrentBatches` field must be a positive number.".to_owned(),
        );
    }
}

// Port of OpenAiBaseSettings.ValidateFields.
fn validate_open_ai_base(
    errors: &mut Vec<String>,
    api_key: &Option<String>,
    model: &Option<String>,
    dimensions: Option<i32>,
    temperature: Option<f64>,
    embeddings_max_concurrent_batches: Option<i32>,
) {
    validate_base(errors, embeddings_max_concurrent_batches);
    require(errors, api_key, "ApiKey");
    require(errors, model, "Model");
    if dimensions.is_some_and(|d| d <= 0) {
        errors.push("Value of `Dimensions` field must be positive.".to_owned());
    }
    validate_temperature(errors, temperature);
}

fn validate_temperature(errors: &mut Vec<String>, temperature: Option<f64>) {
    if temperature.is_some_and(|t| t < 0.0) {
        errors.push("Value of `Temperature` field must be non-negative.".to_owned());
    }
}

/// Port of `OpenAiSettings`: OpenAI, or any service with OpenAI's API. `Debug` hides the API
/// key.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct OpenAiSettings {
    /// Port of `OrganizationId`.
    pub organization_id: Option<String>,
    /// Port of `ProjectId`.
    pub project_id: Option<String>,
    /// Port of `ReasoningEffort`: for reasoning models, for example `minimal`, `low`, `medium`
    /// or `high`.
    pub reasoning_effort: Option<String>,
    /// Port of `Seed`: for reproducible answers, where the model supports it.
    pub seed: Option<i32>,
    /// Port of `ApiKey`.
    pub api_key: Option<String>,
    /// Port of `Endpoint`: the service's URL (OpenAI's when `None`).
    pub endpoint: Option<String>,
    /// Port of `Model`: for example `gpt-4o-mini` or `text-embedding-3-small`.
    pub model: Option<String>,
    /// Port of `Dimensions`: the size of the embeddings, for models that can shorten them.
    pub dimensions: Option<i32>,
    /// Port of `Temperature`.
    pub temperature: Option<f64>,
    /// Port of `EnablePromptCache`.
    pub enable_prompt_cache: Option<bool>,
    /// Port of `EmbeddingsMaxConcurrentBatches`: how many embeddings batches may be in flight.
    pub embeddings_max_concurrent_batches: Option<i32>,
}

debug_with_secrets!(OpenAiSettings {
    organization_id,
    project_id,
    reasoning_effort,
    seed,
    endpoint,
    model,
    dimensions,
    temperature,
    enable_prompt_cache,
    embeddings_max_concurrent_batches,
} secrets {
    api_key,
});

impl OpenAiSettings {
    /// Port of `OpenAiSettings(apiKey, endpoint, model)`.
    pub fn new(
        api_key: impl Into<String>,
        endpoint: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            api_key: Some(api_key.into()),
            endpoint: Some(endpoint.into()),
            model: Some(model.into()),
            ..Self::default()
        }
    }

    /// Port of `ValidateFields`: adds what is wrong with the settings to `errors`.
    pub fn validate_fields(&self, errors: &mut Vec<String>) {
        validate_open_ai_base(
            errors,
            &self.api_key,
            &self.model,
            self.dimensions,
            self.temperature,
            self.embeddings_max_concurrent_batches,
        );
    }
}

/// Port of `AzureOpenAiSettings`: a model deployed to Azure OpenAI. `Debug` hides the API key.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AzureOpenAiSettings {
    /// Port of `DeploymentName`.
    pub deployment_name: Option<String>,
    /// Port of `ApiKey`.
    pub api_key: Option<String>,
    /// Port of `Endpoint`: the resource's URL. Required.
    pub endpoint: Option<String>,
    /// Port of `Model`.
    pub model: Option<String>,
    /// Port of `Dimensions`.
    pub dimensions: Option<i32>,
    /// Port of `Temperature`.
    pub temperature: Option<f64>,
    /// Port of `EnablePromptCache`.
    pub enable_prompt_cache: Option<bool>,
    /// Port of `EmbeddingsMaxConcurrentBatches`.
    pub embeddings_max_concurrent_batches: Option<i32>,
}

debug_with_secrets!(AzureOpenAiSettings {
    deployment_name,
    endpoint,
    model,
    dimensions,
    temperature,
    enable_prompt_cache,
    embeddings_max_concurrent_batches,
} secrets {
    api_key,
});

impl AzureOpenAiSettings {
    /// Port of `AzureOpenAiSettings(apiKey, endpoint, model, deploymentName)`.
    pub fn new(
        api_key: impl Into<String>,
        endpoint: impl Into<String>,
        model: impl Into<String>,
        deployment_name: impl Into<String>,
    ) -> Self {
        Self {
            api_key: Some(api_key.into()),
            endpoint: Some(endpoint.into()),
            model: Some(model.into()),
            deployment_name: Some(deployment_name.into()),
            ..Self::default()
        }
    }

    /// Port of `ValidateFields`.
    pub fn validate_fields(&self, errors: &mut Vec<String>) {
        validate_open_ai_base(
            errors,
            &self.api_key,
            &self.model,
            self.dimensions,
            self.temperature,
            self.embeddings_max_concurrent_batches,
        );
        if is_blank(&self.deployment_name) {
            errors.push("Value for `DeploymentName` field cannot be empty.".to_owned());
        }
        require(errors, &self.endpoint, "Endpoint");
    }
}

server_enum! {
    /// Port of `GoogleAIVersion`.
    pub enum GoogleAiVersion {
        /// `V1`.
        V1,
        /// `V1_Beta`.
        V1Beta = "V1_Beta",
    }
}

/// Port of `GoogleSettings`: Google AI (Gemini). `Debug` hides the API key.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct GoogleSettings {
    /// Port of `AiVersion`.
    pub ai_version: Option<GoogleAiVersion>,
    /// Port of `ApiKey`.
    pub api_key: Option<String>,
    /// Port of `Endpoint`: Google's when `None`.
    pub endpoint: Option<String>,
    /// Port of `Model`: for example `text-embedding-004`.
    pub model: Option<String>,
    /// Port of `Dimensions`.
    pub dimensions: Option<i32>,
    /// Port of `Temperature`.
    pub temperature: Option<f64>,
    /// Port of `EnablePromptCache`.
    pub enable_prompt_cache: Option<bool>,
    /// Port of `EmbeddingsMaxConcurrentBatches`.
    pub embeddings_max_concurrent_batches: Option<i32>,
}

debug_with_secrets!(GoogleSettings {
    ai_version,
    endpoint,
    model,
    dimensions,
    temperature,
    enable_prompt_cache,
    embeddings_max_concurrent_batches,
} secrets {
    api_key,
});

impl GoogleSettings {
    /// Port of `GoogleSettings(model, apiKey)`.
    pub fn new(model: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            model: Some(model.into()),
            api_key: Some(api_key.into()),
            ..Self::default()
        }
    }

    /// Port of `ValidateFields`.
    pub fn validate_fields(&self, errors: &mut Vec<String>) {
        validate_open_ai_base(
            errors,
            &self.api_key,
            &self.model,
            self.dimensions,
            self.temperature,
            self.embeddings_max_concurrent_batches,
        );
    }
}

/// Port of `OllamaSettings`: a model served by Ollama.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct OllamaSettings {
    /// Port of `Uri`: for example `http://localhost:11434`.
    pub uri: Option<String>,
    /// Port of `Model`: for example `llama3.2` or `mxbai-embed-large`.
    pub model: Option<String>,
    /// Port of `Think`: whether a thinking model thinks before it answers (the model's default
    /// when `None`).
    pub think: Option<bool>,
    /// Port of `Temperature`.
    pub temperature: Option<f64>,
    /// Port of `EmbeddingsMaxConcurrentBatches`.
    pub embeddings_max_concurrent_batches: Option<i32>,
}

// C#'s serializer also writes the `IAiSettings` members: `ApiKey` (always null), `Endpoint` (the
// URI) and the explicitly implemented `EnablePromptCache`, under its full name.
impl Serialize for OllamaSettings {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut s = serializer.serialize_struct("OllamaSettings", 8)?;
        s.serialize_field("Uri", &self.uri)?;
        s.serialize_field("Model", &self.model)?;
        s.serialize_field("Think", &self.think)?;
        s.serialize_field("Temperature", &self.temperature)?;
        s.serialize_field("ApiKey", &None::<String>)?;
        s.serialize_field("Endpoint", &self.uri)?;
        s.serialize_field(
            "Raven.Client.Documents.Operations.AI.IAiSettings.EnablePromptCache",
            &None::<bool>,
        )?;
        s.serialize_field(
            "EmbeddingsMaxConcurrentBatches",
            &self.embeddings_max_concurrent_batches,
        )?;
        s.end()
    }
}

impl OllamaSettings {
    /// Port of `OllamaSettings(uri, model)`.
    pub fn new(uri: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            uri: Some(uri.into()),
            model: Some(model.into()),
            ..Self::default()
        }
    }

    /// Port of `ValidateFields`.
    pub fn validate_fields(&self, errors: &mut Vec<String>) {
        validate_base(errors, self.embeddings_max_concurrent_batches);
        require(errors, &self.uri, "Uri");
        require(errors, &self.model, "Model");
        validate_temperature(errors, self.temperature);
    }
}

/// Port of `EmbeddedSettings`: the embeddings model built into RavenDB
/// (`bge-micro-v2`), which needs no other settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct EmbeddedSettings {
    /// Port of `EmbeddingsMaxConcurrentBatches`.
    pub embeddings_max_concurrent_batches: Option<i32>,
}

impl EmbeddedSettings {
    /// Settings for the built-in model.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `ValidateFields`.
    pub fn validate_fields(&self, errors: &mut Vec<String>) {
        validate_base(errors, self.embeddings_max_concurrent_batches);
    }
}

/// Port of `HuggingFaceSettings`: a model on Hugging Face. `Debug` hides the API key.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct HuggingFaceSettings {
    /// Port of `Model`: for example `sentence-transformers/all-MiniLM-L6-v2`.
    pub model: Option<String>,
    /// Port of `Endpoint`: Hugging Face's when `None`.
    pub endpoint: Option<String>,
    /// Port of `ApiKey`.
    pub api_key: Option<String>,
    /// Port of `EmbeddingsMaxConcurrentBatches`.
    pub embeddings_max_concurrent_batches: Option<i32>,
}

debug_with_secrets!(HuggingFaceSettings {
    model,
    endpoint,
    embeddings_max_concurrent_batches,
} secrets {
    api_key,
});

impl HuggingFaceSettings {
    /// Port of `HuggingFaceSettings(apiKey, model)`.
    pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            api_key: Some(api_key.into()),
            model: Some(model.into()),
            ..Self::default()
        }
    }

    /// Port of `ValidateFields`.
    pub fn validate_fields(&self, errors: &mut Vec<String>) {
        validate_base(errors, self.embeddings_max_concurrent_batches);
        require(errors, &self.model, "Model");
        require(errors, &self.api_key, "ApiKey");
    }
}

/// Port of `MistralAiSettings`: Mistral AI. `Debug` hides the API key.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct MistralAiSettings {
    /// Port of `Model`: for example `mistral-embed`.
    pub model: Option<String>,
    /// Port of `Endpoint`: for example `https://api.mistral.ai/v1`. Required.
    pub endpoint: Option<String>,
    /// Port of `ApiKey`.
    pub api_key: Option<String>,
    /// Port of `EmbeddingsMaxConcurrentBatches`.
    pub embeddings_max_concurrent_batches: Option<i32>,
}

debug_with_secrets!(MistralAiSettings {
    model,
    endpoint,
    embeddings_max_concurrent_batches,
} secrets {
    api_key,
});

impl MistralAiSettings {
    /// Port of `MistralAiSettings(model, apiKey, endpoint)`.
    pub fn new(
        model: impl Into<String>,
        api_key: impl Into<String>,
        endpoint: impl Into<String>,
    ) -> Self {
        Self {
            model: Some(model.into()),
            api_key: Some(api_key.into()),
            endpoint: Some(endpoint.into()),
            ..Self::default()
        }
    }

    /// Port of `ValidateFields`.
    pub fn validate_fields(&self, errors: &mut Vec<String>) {
        validate_base(errors, self.embeddings_max_concurrent_batches);
        require(errors, &self.model, "Model");
        require(errors, &self.endpoint, "Endpoint");
        require(errors, &self.api_key, "ApiKey");
    }
}

server_enum! {
    /// Port of `VertexAIVersion`.
    pub enum VertexAiVersion {
        /// `V1`.
        V1,
        /// `V1_Beta`.
        V1Beta = "V1_Beta",
    }
}

/// Port of `VertexSettings`: a model on Google Cloud Vertex AI. `Debug` hides the credentials.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct VertexSettings {
    /// Port of `Model`: for example `gemini-2.0-flash`.
    pub model: Option<String>,
    /// Port of `GoogleCredentialsJson`: a service account key, with its `project_id`.
    pub google_credentials_json: Option<String>,
    /// Port of `AiVersion`.
    pub ai_version: Option<VertexAiVersion>,
    /// Port of `Location`: for example `us-central1`.
    pub location: Option<String>,
    /// Port of `EmbeddingsMaxConcurrentBatches`.
    pub embeddings_max_concurrent_batches: Option<i32>,
}

debug_with_secrets!(VertexSettings {
    model,
    ai_version,
    location,
    embeddings_max_concurrent_batches,
} secrets {
    google_credentials_json,
});

impl VertexSettings {
    /// Port of `VertexSettings(model, googleCredentialsJson, location)`.
    pub fn new(
        model: impl Into<String>,
        google_credentials_json: impl Into<String>,
        location: impl Into<String>,
    ) -> Self {
        Self {
            model: Some(model.into()),
            google_credentials_json: Some(google_credentials_json.into()),
            location: Some(location.into()),
            ..Self::default()
        }
    }

    /// Port of `ValidateFields`. Where C# throws because the credentials aren't JSON or have no
    /// `project_id`, this reports that `project_id` is empty.
    pub fn validate_fields(&self, errors: &mut Vec<String>) {
        validate_base(errors, self.embeddings_max_concurrent_batches);
        require(errors, &self.model, "Model");
        require(
            errors,
            &self.google_credentials_json,
            "GoogleCredentialsJson",
        );
        if self.project_id().is_none_or(|id| id.trim().is_empty()) {
            errors.push(
                "Value of `project_id` field in `GoogleCredentialsJson` cannot be empty."
                    .to_owned(),
            );
        }
        require(errors, &self.location, "Location");
    }

    // Port of GetProjectId: `project_id`, matched case-insensitively.
    fn project_id(&self) -> Option<String> {
        let json: serde_json::Value =
            serde_json::from_str(self.google_credentials_json.as_deref()?).ok()?;
        json.as_object()?
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("project_id"))
            .and_then(|(_, value)| value.as_str().map(str::to_owned))
    }
}

/// Port of `AnthropicSettings`: Anthropic's Claude models (chat only). `Debug` hides the API
/// key.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AnthropicSettings {
    /// Port of `ApiKey`.
    pub api_key: Option<String>,
    /// Port of `Model`.
    pub model: Option<String>,
    /// Port of `Endpoint`: `https://api.anthropic.com/v1/` when `None`.
    pub endpoint: Option<String>,
    /// Port of `MaxOutputTokens`: 16,000 when `None`.
    pub max_output_tokens: Option<i32>,
    /// Port of `ReasoningEffort`.
    pub reasoning_effort: Option<String>,
    /// Port of `EnablePromptCache`.
    pub enable_prompt_cache: Option<bool>,
    /// Port of `ApiVersion`: the `anthropic-version` header (`2023-06-01` when `None`).
    pub api_version: Option<String>,
    /// Port of `EmbeddingsMaxConcurrentBatches`.
    pub embeddings_max_concurrent_batches: Option<i32>,
}

debug_with_secrets!(AnthropicSettings {
    model,
    endpoint,
    max_output_tokens,
    reasoning_effort,
    enable_prompt_cache,
    api_version,
    embeddings_max_concurrent_batches,
} secrets {
    api_key,
});

impl AnthropicSettings {
    /// Port of `AnthropicSettings(apiKey, model)`.
    pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            api_key: Some(api_key.into()),
            model: Some(model.into()),
            ..Self::default()
        }
    }

    /// Port of `ValidateFields`.
    pub fn validate_fields(&self, errors: &mut Vec<String>) {
        validate_base(errors, self.embeddings_max_concurrent_batches);
        require(errors, &self.api_key, "ApiKey");
        require(errors, &self.model, "Model");
        if self.max_output_tokens.is_some_and(|t| t <= 0) {
            errors.push("Value of `MaxOutputTokens` field must be positive.".to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_fields_as_csharp() {
        let mut errors = Vec::new();
        let open_ai = OpenAiSettings {
            dimensions: Some(0),
            temperature: Some(-1.0),
            embeddings_max_concurrent_batches: Some(0),
            ..OpenAiSettings::default()
        };
        open_ai.validate_fields(&mut errors);
        assert_eq!(
            errors,
            [
                "Value of `EmbeddingsMaxConcurrentBatches` field must be a positive number.",
                "Value of `ApiKey` field cannot be empty.",
                "Value of `Model` field cannot be empty.",
                "Value of `Dimensions` field must be positive.",
                "Value of `Temperature` field must be non-negative.",
            ]
        );

        errors.clear();
        AzureOpenAiSettings::new("k", " ", "m", "").validate_fields(&mut errors);
        assert_eq!(
            errors,
            [
                "Value for `DeploymentName` field cannot be empty.",
                "Value of `Endpoint` field cannot be empty.",
            ]
        );

        errors.clear();
        VertexSettings::new("m", "{\"Project_Id\":\"p\"}", "l").validate_fields(&mut errors);
        assert!(errors.is_empty(), "{errors:?}");
        VertexSettings::new("m", "not json", "l").validate_fields(&mut errors);
        assert_eq!(
            errors,
            ["Value of `project_id` field in `GoogleCredentialsJson` cannot be empty."]
        );

        errors.clear();
        let mut anthropic = AnthropicSettings::new("k", "m");
        anthropic.max_output_tokens = Some(0);
        anthropic.validate_fields(&mut errors);
        assert_eq!(
            errors,
            ["Value of `MaxOutputTokens` field must be positive."]
        );
    }

    #[test]
    fn debug_hides_the_keys() {
        let debug = format!(
            "{:?}",
            OpenAiSettings::new("sk-very-secret", "https://x", "m")
        );
        assert!(!debug.contains("sk-very-secret"));
        let debug = format!(
            "{:?}",
            VertexSettings::new("m", "{\"private_key\":\"pk\"}", "l")
        );
        assert!(!debug.contains("private_key"));
    }
}
