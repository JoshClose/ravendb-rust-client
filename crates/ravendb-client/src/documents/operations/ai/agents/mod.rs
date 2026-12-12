//! Port of `Raven.Client.Documents.Operations.AI.Agents` (7.2): AI agents and the operations
//! that add, read and delete them.
//!
//! Deferred: conversations with agents (`RunConversationOperation`,
//! `GetConversationMessagesOperation`, their request and result types, and the
//! `Raven.Client.Documents.AI` conversation API).

mod configuration;
mod operations;

pub use configuration::{
    AiAgentChatTrimmingConfiguration, AiAgentConfiguration, AiAgentHistoryConfiguration,
    AiAgentParameter, AiAgentParameterPolicy, AiAgentParameterValueType,
    AiAgentSummarizationByTokens, AiAgentToolAction, AiAgentToolQuery, AiAgentToolQueryOptions,
    AiAgentToolSubAgent,
};
pub use operations::{
    AddOrUpdateAiAgentCommand, AddOrUpdateAiAgentOperation, AiAgentConfigurationResult,
    DeleteAiAgentCommand, DeleteAiAgentOperation, GetAiAgentsCommand, GetAiAgentsOperation,
    GetAiAgentsResponse,
};
