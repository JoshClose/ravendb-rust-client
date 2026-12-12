//! Ports of the AI agent configuration in `Raven.Client/Documents/Operations/AI/Agents`:
//! `AiAgentConfiguration`, `AiAgentToolQuery`, `AiAgentToolQueryOptions`, `AiAgentToolAction`,
//! `AiAgentToolSubAgent`, `AiAgentParameter` (with `AiAgentParameterPolicy` and
//! `AiAgentParameterValueType`) and `AiAgentChatTrimmingConfiguration` (with
//! `AiAgentSummarizationByTokens`, `AiAgentHistoryConfiguration` and the internal
//! `AiAgentTruncateChat`).
//!
//! Not ported: the `ToJson` and `ToAuditJson` methods (the server's form, which reads back the
//! same) and the internal lookups (`FindQuery`, `FindAction`, `FindSubAgent`,
//! `AppendCapabilities`) that conversations use.

use crate::util::macros::server_enum;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Port of `AiAgentConfiguration`: an AI agent: a chat model with a system prompt, the queries
/// and actions it may use, and the shape of its answers.
///
/// ```
/// use ravendb_client::documents::operations::ai::agents::{AiAgentConfiguration, AiAgentToolQuery};
///
/// let mut agent = AiAgentConfiguration::new("support", "chat-model", "You answer questions about orders.");
/// agent.sample_object = Some(r#"{"Answer": "text"}"#.to_owned());
/// agent.queries.push(AiAgentToolQuery::new(
///     "orders",
///     "The customer's orders",
///     "from Orders where Company = $company",
/// ));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiAgentConfiguration {
    /// Port of `Identifier`: lowercase letters, digits and hyphens; conversations name the
    /// agent by it. The server makes one from the name when it is `None`.
    pub identifier: Option<String>,
    /// Port of `Name`.
    pub name: Option<String>,
    /// Port of `ConnectionStringName`: an AI connection string for a chat model.
    pub connection_string_name: Option<String>,
    /// Port of `SystemPrompt`.
    pub system_prompt: Option<String>,
    /// Port of `SampleObject`: an example of the agent's answer (or give a schema).
    pub sample_object: Option<String>,
    /// Port of `OutputSchema`: the JSON schema of the agent's answer (or give a sample
    /// object).
    pub output_schema: Option<String>,
    /// Port of `Queries`: queries the model may ask the agent to run.
    #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
    pub queries: Vec<AiAgentToolQuery>,
    /// Port of `Actions`: actions the model may ask the client to perform.
    #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
    pub actions: Vec<AiAgentToolAction>,
    /// Port of `SubAgents`: other agents this one may hand questions to.
    #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
    pub sub_agents: Vec<AiAgentToolSubAgent>,
    /// Port of `Parameters`: values each conversation passes to the queries.
    #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
    pub parameters: Vec<AiAgentParameter>,
    /// Port of `ChatTrimming`: how long conversations are shortened (summarized by tokens by
    /// default).
    pub chat_trimming: Option<AiAgentChatTrimmingConfiguration>,
    /// Port of `MaxModelIterationsPerCall`: how many times the model may call tools before it
    /// must answer.
    pub max_model_iterations_per_call: Option<i32>,
    /// Port of `Disabled`.
    pub disabled: bool,
}

impl Default for AiAgentConfiguration {
    fn default() -> Self {
        Self {
            identifier: None,
            name: None,
            connection_string_name: None,
            system_prompt: None,
            sample_object: None,
            output_schema: None,
            queries: Vec::new(),
            actions: Vec::new(),
            sub_agents: Vec::new(),
            parameters: Vec::new(),
            chat_trimming: Some(AiAgentChatTrimmingConfiguration::summarize_by_tokens(
                AiAgentSummarizationByTokens::default(),
            )),
            max_model_iterations_per_call: None,
            disabled: false,
        }
    }
}

impl AiAgentConfiguration {
    /// Port of `AiAgentConfiguration(name, connectionStringName, systemPrompt)`. Set a sample
    /// object or an output schema before adding it.
    pub fn new(
        name: impl Into<String>,
        connection_string_name: impl Into<String>,
        system_prompt: impl Into<String>,
    ) -> Self {
        Self {
            name: Some(name.into()),
            connection_string_name: Some(connection_string_name.into()),
            system_prompt: Some(system_prompt.into()),
            ..Self::default()
        }
    }
}

/// Port of `AiAgentToolQuery`: a query an agent (or a GenAI task) may run, with parameters the
/// model fills in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiAgentToolQuery {
    /// Port of `Name`.
    pub name: Option<String>,
    /// Port of `Description`: tells the model when to use the query.
    pub description: Option<String>,
    /// Port of `Query`: RQL, with `$parameters`.
    pub query: Option<String>,
    /// Port of `ParametersSampleObject`: an example of the parameters (or give a schema).
    pub parameters_sample_object: Option<String>,
    /// Port of `ParametersSchema`: the JSON schema of the parameters.
    pub parameters_schema: Option<String>,
    /// Port of `Options`.
    pub options: Option<AiAgentToolQueryOptions>,
}

impl AiAgentToolQuery {
    /// Port of `AiAgentToolQuery(name, description, query)`.
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        query: impl Into<String>,
    ) -> Self {
        Self {
            name: Some(name.into()),
            description: Some(description.into()),
            query: Some(query.into()),
            ..Self::default()
        }
    }
}

/// Port of `AiAgentToolQueryOptions`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiAgentToolQueryOptions {
    /// Port of `AllowModelQueries`: whether the model may run the query (yes when `None`).
    pub allow_model_queries: Option<bool>,
    /// Port of `AddToInitialContext`: run the query when a conversation starts and give the
    /// model its results (no when `None`).
    pub add_to_initial_context: Option<bool>,
}

/// Port of `AiAgentToolAction`: something the model may ask the client to do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiAgentToolAction {
    /// Port of `Name`.
    pub name: Option<String>,
    /// Port of `Description`.
    pub description: Option<String>,
    /// Port of `ParametersSampleObject`.
    pub parameters_sample_object: Option<String>,
    /// Port of `ParametersSchema`.
    pub parameters_schema: Option<String>,
}

impl AiAgentToolAction {
    /// Port of `AiAgentToolAction(name, description)`.
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            description: Some(description.into()),
            ..Self::default()
        }
    }
}

/// Port of `AiAgentToolSubAgent`: another agent this one may hand questions to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiAgentToolSubAgent {
    /// Port of `Identifier`: the other agent's.
    pub identifier: Option<String>,
    /// Port of `Description`: tells the model when to use it.
    pub description: Option<String>,
}

impl AiAgentToolSubAgent {
    /// The agent `identifier`, described by `description`.
    pub fn new(identifier: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            identifier: Some(identifier.into()),
            description: Some(description.into()),
        }
    }
}

server_enum! {
    /// Port of `AiAgentParameterPolicy` (C# flags with a single flag).
    pub enum AiAgentParameterPolicy {
        /// `Default`.
        Default,
        /// `ForbidModelGeneration`: only the conversation may give the value, never the model.
        ForbidModelGeneration,
    }
}

server_enum! {
    /// Port of `AiAgentParameterValueType`.
    pub enum AiAgentParameterValueType {
        /// `Default`: any type.
        Default,
        /// `String`.
        String,
        /// `Number`.
        Number,
        /// `Boolean`.
        Boolean,
        /// `ArrayOfString`.
        ArrayOfString,
        /// `ArrayOfNumber`.
        ArrayOfNumber,
        /// `ArrayOfBoolean`.
        ArrayOfBoolean,
        /// `Null`.
        Null,
    }
}

/// Port of `AiAgentParameter`: a value each conversation passes to the agent's queries
/// (`$name`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiAgentParameter {
    /// Port of `SendToModel`: whether the model sees the value.
    pub send_to_model: Option<bool>,
    /// Port of `Name`.
    pub name: Option<String>,
    /// Port of `Description`.
    pub description: Option<String>,
    /// Port of `Policy`.
    pub policy: AiAgentParameterPolicy,
    /// Port of `Type`.
    #[serde(rename = "Type")]
    pub value_type: AiAgentParameterValueType,
}

impl AiAgentParameter {
    /// Port of `AiAgentParameter(name)`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::default()
        }
    }

    /// Port of `AiAgentParameter(name, description)`.
    pub fn with_description(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            description: Some(description.into()),
            ..Self::new(name)
        }
    }
}

/// Port of `AiAgentChatTrimmingConfiguration`: how a conversation is kept short.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiAgentChatTrimmingConfiguration {
    /// Port of `Tokens`: summarize the conversation when it grows past a number of tokens.
    pub tokens: Option<AiAgentSummarizationByTokens>,
    /// Port of the internal `Truncate`, kept as read.
    truncate: Option<AiAgentTruncateChat>,
    /// Port of `History`: keep the trimmed messages, for a while, in a history document.
    pub history: Option<AiAgentHistoryConfiguration>,
}

impl AiAgentChatTrimmingConfiguration {
    /// Port of `AiAgentChatTrimmingConfiguration(tokensConfig)`.
    pub fn summarize_by_tokens(tokens: AiAgentSummarizationByTokens) -> Self {
        Self {
            tokens: Some(tokens),
            ..Self::default()
        }
    }

    /// Keeps the trimmed messages as `history` says.
    pub fn with_history(mut self, history: AiAgentHistoryConfiguration) -> Self {
        self.history = Some(history);
        self
    }
}

/// Port of `AiAgentSummarizationByTokens`: when and how a conversation is summarized (the
/// server's defaults where `None`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiAgentSummarizationByTokens {
    /// Port of `SummarizationTaskBeginningPrompt`.
    pub summarization_task_beginning_prompt: Option<String>,
    /// Port of `SummarizationTaskEndPrompt`.
    pub summarization_task_end_prompt: Option<String>,
    /// Port of `ResultPrefix`: put before the summary.
    pub result_prefix: Option<String>,
    /// Port of `MaxTokensBeforeSummarization`.
    pub max_tokens_before_summarization: Option<i64>,
    /// Port of `MaxTokensAfterSummarization`.
    pub max_tokens_after_summarization: Option<i64>,
}

/// Port of the internal `AiAgentTruncateChat`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct AiAgentTruncateChat {
    messages_length_before_truncate: i32,
    messages_length_after_truncate: i32,
}

impl Default for AiAgentTruncateChat {
    fn default() -> Self {
        Self {
            messages_length_before_truncate: 500,
            messages_length_after_truncate: 250,
        }
    }
}

/// Port of `AiAgentHistoryConfiguration`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiAgentHistoryConfiguration {
    /// Port of `HistoryExpirationInSec`: how long the history documents are kept.
    pub history_expiration_in_sec: Option<i32>,
}

impl AiAgentHistoryConfiguration {
    /// Port of `AiAgentHistoryConfiguration(expiration)`: whole seconds, as C# truncates them.
    pub fn new(expiration: Duration) -> Self {
        Self {
            history_expiration_in_sec: Some(
                i32::try_from(expiration.as_secs()).unwrap_or(i32::MAX),
            ),
        }
    }
}
