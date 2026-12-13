//! Port of `Raven.Client.Documents.Operations.AI.Agents` (7.2): AI agents, the operations
//! that add, read and delete them, and conversations with them.
//!
//! A conversation turn is a [`RunConversationOperation`], sent with
//! `store.maintenance().send(…)`: the user's prompt and the responses to the actions the model
//! asked for go in, and a [`ConversationResult`] comes back with the model's answer, the
//! actions it asks for next, and the conversation's id and change vector for the next turn.
//! The answer can be streamed as the model writes it
//! ([`RunConversationOperation::stream`]). [`GetConversationMessagesOperation`] reads a
//! conversation's messages a page at a time.
//!
//! Still to come: the stateful conversation object of `Raven.Client.Documents.AI`
//! (`AiConversation`, `IAiConversationOperations`) and `AiOperations.Conversation` and
//! `GetConversationMessages`, which keep a conversation's state between turns and dispatch
//! the model's actions to handlers.

mod actions;
mod configuration;
mod conversation_result;
mod messages;
mod operations;
mod run_conversation;

pub use actions::{
    AiAgentActionRequest, AiAgentActionRequestType, AiAgentActionResponse,
    AiAgentArtificialActionResponse,
};
pub use configuration::{
    AiAgentChatTrimmingConfiguration, AiAgentConfiguration, AiAgentHistoryConfiguration,
    AiAgentParameter, AiAgentParameterPolicy, AiAgentParameterValueType,
    AiAgentSummarizationByTokens, AiAgentToolAction, AiAgentToolQuery, AiAgentToolQueryOptions,
    AiAgentToolSubAgent,
};
pub use conversation_result::ConversationResult;
pub use messages::{
    AiConversationDetailLevel, AiConversationMessage, AiConversationMessagesResult, AiMessageRole,
    AiToolCallResult, GetConversationMessagesCommand, GetConversationMessagesOperation,
    GetConversationMessagesOptions,
};
pub use operations::{
    AddOrUpdateAiAgentCommand, AddOrUpdateAiAgentOperation, AiAgentConfigurationResult,
    DeleteAiAgentCommand, DeleteAiAgentOperation, GetAiAgentsCommand, GetAiAgentsOperation,
    GetAiAgentsResponse,
};
pub use run_conversation::{RunConversationCommand, RunConversationOperation};
