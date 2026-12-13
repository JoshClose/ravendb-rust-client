//! Ports of `Raven.Client/Documents/Operations/AI/Agents/GetConversationMessagesOperation.cs`
//! (with `GetConversationMessagesOptions`), `AiConversationDetailLevel.cs`,
//! `AiConversationMessage.cs` (with `AiMessageRole` and `AiToolCallResult`) and
//! `AiConversationMessagesResult.cs`.
//!
//! The conversation's parameters are read as JSON values: C# turns each into a .NET value
//! (`int`, `long`, `double`, `string`, `bool` or a typed list), which `serde_json::Value`
//! already distinguishes.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::ai::AiUsage;
use crate::exceptions::{Error, Result};
use crate::http::server_node::null_as_default;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::serde::format_date_time;
use crate::util::escape_data_string;
use crate::util::macros::server_enum;
use chrono::{DateTime, NaiveDate, Utc};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

server_enum! {
    /// Port of `AiConversationDetailLevel`: which messages
    /// [`GetConversationMessagesOperation`] returns.
    pub enum AiConversationDetailLevel {
        /// `Simple` (the default): the user's messages (including those with only
        /// attachments) and the assistant's messages that have content.
        Simple,
        /// `Detailed`: adds system messages, tool calls with their results, and each
        /// message's usage.
        Detailed,
        /// `Full`: every message, including summaries and internal messages.
        Full,
    }
}

server_enum! {
    /// Port of `AiMessageRole`: who wrote a message.
    pub enum AiMessageRole {
        /// `System`: the agent's system prompt.
        System,
        /// `User`.
        User,
        /// `Assistant`: the model.
        Assistant,
        /// `Summary`: a summary that replaced older messages.
        Summary,
        /// `Internal`: a message about a sub-agent's conversation.
        Internal,
    }
}

/// .NET's `DateTime.MinValue` (`0001-01-01T00:00:00`), what C# reads for a missing date.
fn min_date_time() -> DateTime<Utc> {
    NaiveDate::from_ymd_opt(1, 1, 1)
        .and_then(|date| date.and_hms_opt(0, 0, 0))
        .map(|time| time.and_utc())
        .unwrap_or_default()
}

/// Port of `AiToolCallResult`: a tool call the model made, with its result.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AiToolCallResult {
    /// Port of `Id`: the call's id, as the model gave it.
    #[serde(default, deserialize_with = "null_as_default")]
    pub id: String,
    /// Port of `Name`: the tool.
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    /// Port of `Arguments`: the arguments, as JSON text.
    #[serde(default, deserialize_with = "null_as_default")]
    pub arguments: String,
    /// Port of `Result`: the tool's response; `None` while it is pending (the turn ended
    /// with the action required).
    #[serde(default)]
    pub result: Option<String>,
    /// Port of `SubConversationId`: for a call to a sub-agent, the sub-agent's conversation
    /// (read it with another [`GetConversationMessagesOperation`]).
    #[serde(default)]
    pub sub_conversation_id: Option<String>,
}

/// Port of `AiConversationMessage`: one message of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AiConversationMessage {
    /// Port of `Role`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub role: AiMessageRole,
    /// Port of `Content`: the text (several text parts are joined with line breaks); `None`
    /// for an assistant message that only made tool calls.
    #[serde(default)]
    pub content: Option<String>,
    /// Port of `Attachments`: the names of the message's attachments.
    #[serde(default, deserialize_with = "null_as_default")]
    pub attachments: Vec<String>,
    /// Port of `Timestamp`: when the message was recorded (UTC). Unique and increasing within
    /// a conversation, so it works as a paging cursor
    /// ([`GetConversationMessagesOptions::before`] and
    /// [`after`](GetConversationMessagesOptions::after)).
    #[serde(default = "min_date_time", with = "crate::serde::date_time")]
    pub timestamp: DateTime<Utc>,
    /// Port of `ToolCalls`: the tool calls this assistant message made, with their results;
    /// empty for other messages.
    #[serde(default, deserialize_with = "null_as_default")]
    pub tool_calls: Vec<AiToolCallResult>,
    /// Port of `Usage`: the tokens used for this message (usually on assistant messages, with
    /// [`AiConversationDetailLevel::Detailed`] and up).
    #[serde(default)]
    pub usage: Option<AiUsage>,
    /// Port of `SubConversationId`: for an [`Internal`](AiMessageRole::Internal) message, the
    /// sub-agent's conversation it is about.
    #[serde(default)]
    pub sub_conversation_id: Option<String>,
}

/// Port of `AiConversationMessagesResult`: a page of a conversation's messages.
///
/// The fields are in the order of C#'s `ToJson`, which serialization follows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AiConversationMessagesResult {
    /// Port of `ConversationId`.
    #[serde(default)]
    pub conversation_id: Option<String>,
    /// Port of `Agent`: the identifier of the conversation's agent.
    #[serde(default)]
    pub agent: Option<String>,
    /// Port of `Parameters`: the conversation's parameters by name, as JSON values.
    #[serde(default)]
    pub parameters: Option<IndexMap<String, Value>>,
    /// Port of `TotalUsage`: the tokens used by every turn of the conversation.
    #[serde(default)]
    pub total_usage: Option<AiUsage>,
    /// Port of `LastMessageAt`: when the last message was added.
    #[serde(default = "min_date_time", with = "crate::serde::date_time")]
    pub last_message_at: DateTime<Utc>,
    /// Port of `CreatedAt`: when the conversation was created.
    #[serde(default = "min_date_time", with = "crate::serde::date_time")]
    pub created_at: DateTime<Utc>,
    /// Port of `HasMoreMessages`: whether there are more messages beyond this page: older
    /// ones when paging backwards (the default, or with `before`), newer ones with `after`.
    #[serde(default)]
    pub has_more_messages: bool,
    /// Port of `SubConversationIds`: the conversations of the sub-agents this conversation
    /// called (read each with another [`GetConversationMessagesOperation`]).
    #[serde(default, deserialize_with = "null_as_default")]
    pub sub_conversation_ids: Vec<String>,
    /// Port of `Attachments`: every attachment of the conversation.
    #[serde(default, deserialize_with = "null_as_default")]
    pub attachments: Vec<String>,
    /// Port of `Messages`: the page's messages, oldest first.
    #[serde(default, deserialize_with = "null_as_default")]
    pub messages: Vec<AiConversationMessage>,
}

/// Port of `GetConversationMessagesOptions`: which messages of a conversation
/// [`GetConversationMessagesOperation`] reads.
///
/// ```
/// use ravendb_client::documents::operations::ai::agents::{
///     AiConversationDetailLevel, GetConversationMessagesOptions,
/// };
///
/// // The 20 messages before a known one, with tool calls and usage.
/// let before = "2026-06-16T10:30:00Z".parse().unwrap();
/// let options = GetConversationMessagesOptions::new("chats/1-A")
///     .before(before)
///     .page_size(20)
///     .detail_level(AiConversationDetailLevel::Detailed);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct GetConversationMessagesOptions {
    /// Port of `ConversationId`: the conversation document's id.
    pub conversation_id: String,
    /// Port of `Before`: only messages older than this (exclusive), for paging backwards.
    pub before: Option<DateTime<Utc>>,
    /// Port of `After`: only messages newer than this (exclusive), for catching up.
    pub after: Option<DateTime<Utc>>,
    /// Port of `PageSize` (default `i32::MAX`): at most this many messages.
    pub page_size: i32,
    /// Port of `DetailLevel` (default [`Simple`](AiConversationDetailLevel::Simple)).
    pub detail_level: AiConversationDetailLevel,
}

impl GetConversationMessagesOptions {
    /// Options for the conversation `conversation_id`: its latest messages, every one of them,
    /// at the [`Simple`](AiConversationDetailLevel::Simple) level.
    pub fn new(conversation_id: impl Into<String>) -> Self {
        Self {
            conversation_id: conversation_id.into(),
            before: None,
            after: None,
            page_size: i32::MAX,
            detail_level: AiConversationDetailLevel::Simple,
        }
    }

    /// Sets [`before`](Self::before).
    #[must_use]
    pub fn before(mut self, before: DateTime<Utc>) -> Self {
        self.before = Some(before);
        self
    }

    /// Sets [`after`](Self::after).
    #[must_use]
    pub fn after(mut self, after: DateTime<Utc>) -> Self {
        self.after = Some(after);
        self
    }

    /// Sets [`page_size`](Self::page_size).
    #[must_use]
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }

    /// Sets [`detail_level`](Self::detail_level).
    #[must_use]
    pub fn detail_level(mut self, detail_level: AiConversationDetailLevel) -> Self {
        self.detail_level = detail_level;
        self
    }

    /// Port of the internal `Validate`, with C#'s messages.
    fn validate(&self) -> Result<()> {
        if self.conversation_id.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'ConversationId')",
            ));
        }
        if self.before.is_some() && self.after.is_some() {
            return Err(Error::invalid_argument(
                "Before and After cannot both be specified.",
            ));
        }
        if self.page_size <= 0 {
            return Err(Error::invalid_argument(
                "PageSize must be greater than 0. (Parameter 'PageSize')",
            ));
        }
        Ok(())
    }
}

/// Reads the messages of an AI agent conversation (C#'s `GetConversationMessagesOperation`),
/// a page at a time. The result is `None` when there is no such conversation.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::ai::agents::GetConversationMessagesOperation;
///
/// let operation = GetConversationMessagesOperation::new("chats/1-A")?;
/// if let Some(page) = store.maintenance().send(operation).await? {
///     for message in &page.messages {
///         println!("{}: {}", message.role, message.content.as_deref().unwrap_or(""));
///     }
/// }
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct GetConversationMessagesOperation {
    options: GetConversationMessagesOptions,
}

impl GetConversationMessagesOperation {
    /// Port of `GetConversationMessagesOperation(conversationId)`: the conversation's messages
    /// with the default options. Fails when the id is empty.
    pub fn new(conversation_id: impl Into<String>) -> Result<Self> {
        Self::with_options(GetConversationMessagesOptions::new(conversation_id))
    }

    /// Port of `GetConversationMessagesOperation(parameters)`. Fails, as C#'s `Validate`
    /// throws, when the id is empty, both `before` and `after` are set, or the page size
    /// isn't positive.
    pub fn with_options(options: GetConversationMessagesOptions) -> Result<Self> {
        options.validate()?;
        Ok(Self { options })
    }
}

impl MaintenanceOperation for GetConversationMessagesOperation {
    type Command = GetConversationMessagesCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetConversationMessagesCommand {
            options: self.options.clone(),
            result: None,
        })
    }
}

/// `GET /databases/{database}/ai/agent/conversation/messages?conversationId=…` (C#'s private
/// `GetConversationMessagesCommand`).
#[derive(Debug, Clone)]
pub struct GetConversationMessagesCommand {
    options: GetConversationMessagesOptions,
    result: Option<AiConversationMessagesResult>,
}

impl RavenCommand for GetConversationMessagesCommand {
    type Result = Option<AiConversationMessagesResult>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let options = &self.options;
        let mut url = format!(
            "{}/databases/{}/ai/agent/conversation/messages?conversationId={}",
            node.url,
            node.database,
            escape_data_string(&options.conversation_id)
        );
        if let Some(before) = &options.before {
            url.push_str("&before=");
            url.push_str(&escape_data_string(&format_date_time(before)));
        }
        if let Some(after) = &options.after {
            url.push_str("&after=");
            url.push_str(&escape_data_string(&format_date_time(after)));
        }
        url.push_str(&format!("&pageSize={}", options.page_size));
        url.push_str("&detailLevel=");
        url.push_str(options.detail_level.as_str());
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        // A 404: there is no such conversation.
        let Some(response) = response else {
            self.result = None;
            return Ok(());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the conversation's messages", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> Option<AiConversationMessagesResult> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    fn url(options: GetConversationMessagesOptions) -> String {
        let node = ServerNode::new("http://localhost:8080", "db1");
        let command = GetConversationMessagesOperation::with_options(options)
            .unwrap()
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command.create_request(&node).unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert!(request.body.is_none());
        assert!(request.headers.is_empty());
        assert!(command.raft_unique_request_id().is_none());
        request.url
    }

    // Port of the Java client's GetConversationMessagesTest.conversationIdIsRequired and the
    // Node.js client's AiGetConversationMessagesTest "requires conversationId".
    #[test]
    fn the_conversation_id_is_required() {
        for result in [
            GetConversationMessagesOperation::new(""),
            GetConversationMessagesOperation::with_options(GetConversationMessagesOptions::new(
                String::new(),
            )),
        ] {
            assert!(matches!(
                result,
                Err(Error::InvalidArgument { message }) if message.contains("ConversationId")
            ));
        }
    }

    // Port of the Java client's GetConversationMessagesTest.beforeAndAfterCannotBothBeSpecified
    // and the Node.js client's "rejects before and after together".
    #[test]
    fn before_and_after_cannot_both_be_specified() {
        let now = utc("2026-06-16T10:30:00Z");
        let result = GetConversationMessagesOperation::with_options(
            GetConversationMessagesOptions::new("conversations/1-A")
                .before(now)
                .after(now),
        );
        assert!(matches!(
            result,
            Err(Error::InvalidArgument { message }) if message.contains("cannot both be specified")
        ));
    }

    // Port of the Java client's GetConversationMessagesTest.pageSizeMustBePositive and the
    // Node.js client's "rejects non-positive pageSize".
    #[test]
    fn the_page_size_must_be_positive() {
        for page_size in [0, -1] {
            let result = GetConversationMessagesOperation::with_options(
                GetConversationMessagesOptions::new("conversations/1-A").page_size(page_size),
            );
            assert!(matches!(
                result,
                Err(Error::InvalidArgument { message }) if message.contains("PageSize must be greater than 0")
            ));
        }
    }

    // Port of the Java client's
    // GetConversationMessagesTest.defaultsAreSimpleDetailLevelAndUnboundedPageSize.
    #[test]
    fn defaults_are_the_simple_detail_level_and_an_unbounded_page_size() {
        let options = GetConversationMessagesOptions::new("conversations/1-A");
        assert_eq!(options.detail_level, AiConversationDetailLevel::Simple);
        assert_eq!(options.page_size, i32::MAX);
        assert_eq!(
            AiConversationDetailLevel::default(),
            AiConversationDetailLevel::Simple
        );
    }

    // Port of the Java client's
    // GetConversationMessagesTest.buildsRequestWithConversationIdPageSizeAndDetailLevel. C#
    // always sends pageSize (the Node.js client leaves it out when it isn't set).
    #[test]
    fn builds_the_request_with_the_conversation_id_page_size_and_detail_level() {
        assert_eq!(
            url(GetConversationMessagesOptions::new("conversations/1-A")),
            "http://localhost:8080/databases/db1/ai/agent/conversation/messages?conversationId=conversations%2F1-A&pageSize=2147483647&detailLevel=Simple"
        );
    }

    // Port of the Java client's GetConversationMessagesTest.detailLevelIsSentUsingTheServerName.
    #[test]
    fn the_detail_level_is_sent_with_the_server_name() {
        let options = GetConversationMessagesOptions::new("conversations/1-A");
        assert!(
            url(options
                .clone()
                .detail_level(AiConversationDetailLevel::Detailed))
            .ends_with("&detailLevel=Detailed")
        );
        assert!(
            url(options.detail_level(AiConversationDetailLevel::Full))
                .ends_with("&detailLevel=Full")
        );
    }

    // Port of the Java client's GetConversationMessagesTest.beforeIsSentAsUtcIso8601 and
    // afterIsSentAsUtcIso8601: C#'s GetDefaultRavenFormat, escaped.
    #[test]
    fn before_and_after_are_sent_in_the_default_raven_format() {
        let at = utc("2026-06-16T10:30:00Z");
        assert_eq!(
            url(GetConversationMessagesOptions::new("conversations/1-A")
                .before(at)
                .page_size(25)),
            "http://localhost:8080/databases/db1/ai/agent/conversation/messages?conversationId=conversations%2F1-A&before=2026-06-16T10%3A30%3A00.0000000Z&pageSize=25&detailLevel=Simple"
        );
        assert_eq!(
            url(GetConversationMessagesOptions::new("conversations/1-A")
                .after(utc("2026-06-16T10:30:00.1234567Z"))),
            "http://localhost:8080/databases/db1/ai/agent/conversation/messages?conversationId=conversations%2F1-A&after=2026-06-16T10%3A30%3A00.1234567Z&pageSize=2147483647&detailLevel=Simple"
        );
    }

    // Port of the Java client's GetConversationMessagesTest.canDeserializeConversationMessagesResult
    // (read through the command, as the executor hands it the body).
    #[test]
    fn reads_a_page_of_messages() {
        let json = r#"{
            "ConversationId":"conversations/1-A",
            "Agent":"agents/1-A",
            "Parameters":{"name":"John","age":30,"tags":["a","b"],"active":true,"visits":9999999999,"ratio":1.5,"scores":[1,2,3]},
            "TotalUsage":{"PromptTokens":10,"CompletionTokens":5,"TotalTokens":15,"CachedTokens":2,"ReasoningTokens":1},
            "LastMessageAt":"2026-06-16T10:30:00.0000000Z",
            "CreatedAt":"2026-06-16T10:29:00.0000000Z",
            "HasMoreMessages":true,
            "SubConversationIds":["conversations/2-A"],
            "Attachments":["file.txt"],
            "Messages":[
              {"Role":"User","Content":"hello","Timestamp":"2026-06-16T10:29:00.0000000Z"},
              {"Role":"Assistant","Content":null,"Timestamp":"2026-06-16T10:30:00.0000000Z",
               "Usage":{"PromptTokens":10,"CompletionTokens":5,"TotalTokens":15,"CachedTokens":0,"ReasoningTokens":0},
               "ToolCalls":[{"Id":"call_1","Name":"lookup","Arguments":"{}","Result":"ok","SubConversationId":"conversations/2-A"}]}
            ]}"#;
        let mut command = GetConversationMessagesOperation::new("conversations/1-A")
            .unwrap()
            .get_command(&DocumentConventions::default())
            .unwrap();
        command.set_response(Some(json.as_bytes()), false).unwrap();
        let result = command.into_result().unwrap();

        assert_eq!(result.conversation_id.as_deref(), Some("conversations/1-A"));
        assert_eq!(result.agent.as_deref(), Some("agents/1-A"));
        assert!(result.has_more_messages);
        assert_eq!(result.sub_conversation_ids, ["conversations/2-A"]);
        assert_eq!(result.attachments, ["file.txt"]);
        assert_eq!(result.last_message_at, utc("2026-06-16T10:30:00Z"));
        assert_eq!(result.created_at, utc("2026-06-16T10:29:00Z"));

        // C# widens numbers to int, then long, then double; JSON values keep that apart.
        let parameters = result.parameters.as_ref().unwrap();
        assert_eq!(parameters["name"], "John");
        assert_eq!(parameters["age"].as_i64(), Some(30));
        assert_eq!(parameters["active"], true);
        assert_eq!(parameters["visits"].as_i64(), Some(9_999_999_999));
        assert_eq!(parameters["ratio"].as_f64(), Some(1.5));
        assert_eq!(parameters["tags"], serde_json::json!(["a", "b"]));
        assert_eq!(parameters["scores"], serde_json::json!([1, 2, 3]));
        assert_eq!(
            parameters.keys().collect::<Vec<_>>(),
            ["name", "age", "tags", "active", "visits", "ratio", "scores"]
        );

        let total = result.total_usage.unwrap();
        assert_eq!(total.total_tokens, 15);
        assert_eq!(total.reasoning_tokens, 1);

        assert_eq!(result.messages.len(), 2);
        let user = &result.messages[0];
        assert_eq!(user.role, AiMessageRole::User);
        assert_eq!(user.content.as_deref(), Some("hello"));
        assert_eq!(user.timestamp, utc("2026-06-16T10:29:00Z"));
        assert!(user.tool_calls.is_empty());
        assert!(user.attachments.is_empty());
        assert_eq!(user.usage, None);

        let assistant = &result.messages[1];
        assert_eq!(assistant.role, AiMessageRole::Assistant);
        assert_eq!(assistant.content, None);
        assert_eq!(assistant.usage.unwrap().completion_tokens, 5);
        assert_eq!(assistant.tool_calls.len(), 1);
        let call = &assistant.tool_calls[0];
        assert_eq!(call.id, "call_1");
        assert_eq!(call.name, "lookup");
        assert_eq!(call.arguments, "{}");
        assert_eq!(call.result.as_deref(), Some("ok"));
        assert_eq!(
            call.sub_conversation_id.as_deref(),
            Some("conversations/2-A")
        );
    }

    // Port of the Java client's GetConversationMessagesTest.canDeserializeAllMessageRoles.
    #[test]
    fn reads_every_message_role() {
        let result: AiConversationMessagesResult = serde_json::from_str(
            r#"{"Messages":[{"Role":"System"},{"Role":"User"},{"Role":"Assistant"},
                {"Role":"Summary"},{"Role":"Internal","SubConversationId":"conversations/3-A"},
                {"Role":"Narrator"}]}"#,
        )
        .unwrap();
        let roles: Vec<_> = result.messages.iter().map(|m| m.role.clone()).collect();
        assert_eq!(
            roles,
            [
                AiMessageRole::System,
                AiMessageRole::User,
                AiMessageRole::Assistant,
                AiMessageRole::Summary,
                AiMessageRole::Internal,
                AiMessageRole::Unknown("Narrator".to_owned()),
            ]
        );
        assert_eq!(
            result.messages[4].sub_conversation_id.as_deref(),
            Some("conversations/3-A")
        );
        // Missing dates read as .NET's DateTime.MinValue, as C# leaves them.
        assert_eq!(result.messages[0].timestamp, min_date_time());
        assert_eq!(result.created_at.to_rfc3339(), "0001-01-01T00:00:00+00:00");
    }

    // Port of the Node.js client's AiGetConversationMessagesTest "parses createdAt and
    // lastMessageAt as dates", with its nulls.
    #[test]
    fn reads_nulls_as_empty() {
        let result: AiConversationMessagesResult = serde_json::from_str(
            r#"{"ConversationId":"chats/1","Agent":"agents/1","Parameters":{},"TotalUsage":null,
                "LastMessageAt":"2026-09-01T10:30:00.0000000Z","CreatedAt":"2026-09-01T10:00:00.0000000Z",
                "Messages":[],"HasMoreMessages":false,"SubConversationIds":null,"Attachments":null}"#,
        )
        .unwrap();
        assert_eq!(result.created_at, utc("2026-09-01T10:00:00Z"));
        assert_eq!(result.last_message_at, utc("2026-09-01T10:30:00Z"));
        assert_eq!(result.total_usage, None);
        assert_eq!(result.parameters, Some(IndexMap::new()));
        assert!(result.sub_conversation_ids.is_empty());
        assert!(result.attachments.is_empty());
        assert!(result.messages.is_empty());
    }

    // Port of the Java client's GetConversationMessagesTest.conversationNotFoundLeavesResultNull.
    #[test]
    fn a_missing_conversation_is_none() {
        let mut command = GetConversationMessagesOperation::new("conversations/does-not-exist")
            .unwrap()
            .get_command(&DocumentConventions::default())
            .unwrap();
        command.set_response(None, false).unwrap();
        assert!(command.into_result().is_none());
    }

    #[test]
    fn an_unreadable_page_is_invalid_data() {
        let mut command = GetConversationMessagesOperation::new("chats/1")
            .unwrap()
            .get_command(&DocumentConventions::default())
            .unwrap();
        assert!(matches!(
            command.set_response(Some(br#"{"Messages":7}"#), false),
            Err(Error::InvalidData { .. })
        ));
    }

    #[test]
    fn messages_serialize_in_csharp_to_json_order() {
        let message = AiConversationMessage {
            role: AiMessageRole::Assistant,
            content: Some("hi".to_owned()),
            attachments: vec!["a.png".to_owned()],
            timestamp: utc("2026-06-16T10:30:00Z"),
            tool_calls: vec![AiToolCallResult {
                id: "call_1".to_owned(),
                name: "lookup".to_owned(),
                arguments: "{}".to_owned(),
                result: None,
                sub_conversation_id: None,
            }],
            usage: None,
            sub_conversation_id: None,
        };
        let json = serde_json::to_string(&message).unwrap();
        assert_eq!(
            json,
            r#"{"Role":"Assistant","Content":"hi","Attachments":["a.png"],"Timestamp":"2026-06-16T10:30:00.0000000Z","ToolCalls":[{"Id":"call_1","Name":"lookup","Arguments":"{}","Result":null,"SubConversationId":null}],"Usage":null,"SubConversationId":null}"#
        );
        assert_eq!(
            serde_json::from_str::<AiConversationMessage>(&json).unwrap(),
            message
        );
    }
}
