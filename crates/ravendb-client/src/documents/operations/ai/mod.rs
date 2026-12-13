//! Port of `Raven.Client.Documents.Operations.AI` (7.2): AI connection strings and their
//! provider settings, the AI tasks (embeddings generation and GenAI) and their operations, AI
//! agents and conversations with them ([`agents`]), and the token usage the conversations
//! report ([`AiUsage`]).
//!
//! An [`AiConnectionString`] names a model and holds the settings of one provider. It is put
//! with [`PutConnectionStringOperation`](crate::documents::operations::connection_strings::PutConnectionStringOperation)
//! like any other connection string.
//!
//! Not ported: `AiSettingsCompareDifferences` and the `Compare` methods (the server
//! uses them to decide whether embeddings must be generated again), the internal
//! `IAiSettings`, and `AbstractAiIntegrationConfiguration` (its computed `AiConnectorType` is
//! not sent; [`AiConnectionString::active_provider`] gives it).

pub mod agents;
mod chunking;
mod connection_string;
mod embeddings_generation;
mod gen_ai;
mod identifier;
mod operations;
mod settings;
mod usage;

pub use chunking::{ChunkingMethod, ChunkingOptions};
pub use connection_string::{AiConnectionString, AiConnectorType, AiModelType};
pub use embeddings_generation::{
    EmbeddingPathConfiguration, EmbeddingsGenerationConfiguration, EmbeddingsTransformation,
};
pub use gen_ai::{GenAiConfiguration, GenAiTransformation};
pub use operations::{
    AddAiTaskCommand, AddAiTaskOperationResult, AddEmbeddingsGenerationOperation,
    AddEmbeddingsGenerationOperationResult, AddGenAiOperation, AddGenAiOperationResult,
    UpdateEmbeddingsGenerationOperation, UpdateGenAiOperation,
};
pub use settings::{
    AnthropicSettings, AzureOpenAiSettings, EmbeddedSettings, GoogleAiVersion, GoogleSettings,
    HuggingFaceSettings, MistralAiSettings, OllamaSettings, OpenAiSettings, VertexAiVersion,
    VertexSettings,
};
pub use usage::AiUsage;

#[cfg(test)]
mod fixture_tests;
