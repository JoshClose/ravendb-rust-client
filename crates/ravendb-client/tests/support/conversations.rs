//! Raw commands for AI agent conversations, until the client has `RunConversationOperation`
//! and `GetConversationMessagesOperation`.
//!
//! [`RunConversationCommand`] sends what C#'s `RunConversationOperation` sends at 7.2.11
//! (`POST /databases/{db}/ai/agent?conversationId=…&agentId=…`, with the body of
//! `ConversionRequestBody.ToJson`), and [`GetConversationMessagesCommand`] what
//! `GetConversationMessagesOperation` sends (`GET …/ai/agent/conversation/messages`). Both keep
//! the server's response body as received, for assertions and fixtures.

#![allow(dead_code)] // each test binary uses a different part of the support module

use futures_util::StreamExt;
use ravendb_client::Result;
use ravendb_client::http::{
    RavenCommand, RavenRequest, RavenResponse, RequestBody, ResponseType, ServerNode,
};
use ravendb_client::util::{RaftIdGenerator, escape_data_string};
use serde_json::{Value, json};

/// The boundary of multipart conversation requests (C# uses a random GUID; a fixed one keeps
/// recorded requests stable).
pub const MULTIPART_BOUNDARY: &str = "9b8f3b6e-5a8e-4c41-9d39-2f1c6a3e7d10";

/// A user prompt part as C#'s `TextPart.ToJson` writes it (lower-case field names).
pub fn text_part(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

/// One step of a conversation: the body C#'s `ConversionRequestBody.ToJson` writes, plus the
/// query string options of `RunConversationOperation`.
#[derive(Debug, Clone)]
pub struct ConversationTurn {
    /// The agent's identifier.
    pub agent_id: String,
    /// The conversation's id; a prefix ending with `/` or `|` starts a new conversation.
    pub conversation_id: String,
    /// The user prompt parts (`UserPrompt`); `None` sends `null`.
    pub user_prompt: Option<Vec<String>>,
    /// Answers to the action requests of the previous step (`ActionResponses`), as
    /// `(tool id, content)`.
    pub action_responses: Vec<(String, String)>,
    /// `ArtificialActions`, as `(tool id, content)`.
    pub artificial_actions: Vec<(String, String)>,
    /// `CreationOptions` (C# always sends an object).
    pub creation_options: Value,
    /// `OutputOptions`, sent only when set.
    pub output_options: Option<Value>,
    /// `changeVector` in the query string.
    pub change_vector: Option<String>,
    /// `streaming=true&streamPropertyPath=…` in the query string.
    pub stream_property_path: Option<String>,
    /// Attachments added to the conversation (C#'s `AddAttachment`), as `(name, content type,
    /// content)`; the request is then multipart.
    pub attachments: Vec<(String, String, Vec<u8>)>,
}

impl ConversationTurn {
    /// A step with one user prompt, as `AiConversation.RunAsync` sends it: empty action lists
    /// and default creation options.
    pub fn new(agent_id: &str, conversation_id: &str, prompt: &str) -> Self {
        Self {
            agent_id: agent_id.to_owned(),
            conversation_id: conversation_id.to_owned(),
            user_prompt: Some(vec![prompt.to_owned()]),
            action_responses: Vec::new(),
            artificial_actions: Vec::new(),
            creation_options: json!({
                "ExpirationInSec": null,
                "MaxModelIterationsPerCall": null,
                "Parameters": null
            }),
            output_options: None,
            change_vector: None,
            stream_property_path: None,
            attachments: Vec::new(),
        }
    }

    /// A step that only answers action requests (no prompt), as `AiConversation` sends it
    /// after the handlers ran: `UserPrompt` is an empty list.
    pub fn action_responses(
        agent_id: &str,
        conversation_id: &str,
        change_vector: Option<&str>,
        responses: &[(&str, &str)],
    ) -> Self {
        let mut turn = Self::new(agent_id, conversation_id, "");
        turn.user_prompt = Some(Vec::new());
        turn.change_vector = change_vector.map(str::to_owned);
        turn.action_responses = responses
            .iter()
            .map(|(id, content)| ((*id).to_owned(), (*content).to_owned()))
            .collect();
        turn
    }

    /// Streams the value of `property_path` in the model's answer.
    pub fn streaming(mut self, property_path: &str) -> Self {
        self.stream_property_path = Some(property_path.to_owned());
        self
    }

    /// The request body.
    pub fn body(&self) -> Value {
        let pairs = |items: &[(String, String)]| {
            Value::Array(
                items
                    .iter()
                    .map(|(id, content)| json!({ "ToolId": id, "Content": content }))
                    .collect(),
            )
        };
        let mut body = json!({
            "ActionResponses": pairs(&self.action_responses),
            "ArtificialActions": pairs(&self.artificial_actions),
            "CreationOptions": self.creation_options,
            "UserPrompt": self.user_prompt.as_ref().map(|parts| {
                parts.iter().map(|p| text_part(p)).collect::<Vec<_>>()
            }),
        });
        if let Some(output_options) = &self.output_options {
            body["OutputOptions"] = output_options.clone();
        }
        body
    }

    /// The path and query string, relative to the node URL.
    pub fn path_and_query(&self, database: &str) -> String {
        let mut url = format!(
            "/databases/{database}/ai/agent?conversationId={}&agentId={}",
            escape_data_string(&self.conversation_id),
            escape_data_string(&self.agent_id)
        );
        if let Some(change_vector) = &self.change_vector {
            url.push_str(&format!(
                "&changeVector={}",
                escape_data_string(change_vector)
            ));
        }
        if let Some(path) = &self.stream_property_path {
            url.push_str(&format!(
                "&streaming=true&streamPropertyPath={}",
                escape_data_string(path)
            ));
        }
        // C# writes the bool with bool.ToString().
        url.push_str("&cancelPendingActionTools=False");
        url
    }

    /// Adds an attachment to the conversation document (C#'s `AddAttachment`).
    pub fn attachment(mut self, name: &str, content_type: &str, content: &[u8]) -> Self {
        self.attachments
            .push((name.to_owned(), content_type.to_owned(), content.to_vec()));
        self
    }

    /// The second part of a multipart request: `{"Commands": [...]}`, one
    /// `PutAttachmentCommandData.ToJson` per attachment, for the conversation document
    /// (`__this__`).
    pub fn attachment_commands(&self) -> Value {
        let commands: Vec<Value> = self
            .attachments
            .iter()
            .map(|(name, content_type, _)| {
                json!({
                    "Id": "__this__",
                    "Name": name,
                    "ContentType": content_type,
                    "ChangeVector": null,
                    "Type": "AttachmentPUT",
                    "FromEtl": false,
                    "RemoteParameters": null,
                    "Hash": null
                })
            })
            .collect();
        json!({ "Commands": commands })
    }

    /// The multipart body C# sends with attachments (`MultipartContent`, `multipart/mixed`):
    /// the body, the attachment commands, then one `Command-Type: AttachmentStream` part per
    /// attachment. The server reads the parts by position.
    pub fn multipart_body(&self, boundary: &str) -> Vec<u8> {
        let mut body = Vec::new();
        let json_part = |body: &mut Vec<u8>, value: &Value| {
            body.extend_from_slice(
                format!("--{boundary}\r\nContent-Type: application/json; charset=utf-8\r\n\r\n")
                    .as_bytes(),
            );
            body.extend_from_slice(value.to_string().as_bytes());
            body.extend_from_slice(b"\r\n");
        };
        json_part(&mut body, &self.body());
        json_part(&mut body, &self.attachment_commands());
        for (_, _, content) in &self.attachments {
            body.extend_from_slice(
                format!("--{boundary}\r\nCommand-Type: AttachmentStream\r\n\r\n").as_bytes(),
            );
            body.extend_from_slice(content);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        body
    }
}

/// What the server answered to a conversation step.
#[derive(Debug, Clone)]
pub struct ConversationResponse {
    /// The response body as received (decompressed). For a streamed step, the whole stream.
    pub raw: Vec<u8>,
    /// The streamed chunks, unescaped (empty when not streaming).
    pub chunks: Vec<String>,
    /// The result object (`ConversationId`, `ChangeVector`, `Response`, `Usage`,
    /// `ActionRequests`, …); for a streamed step, the final line.
    pub result: Value,
}

impl ConversationResponse {
    /// `ConversationId`.
    pub fn conversation_id(&self) -> &str {
        self.result["ConversationId"].as_str().unwrap_or_default()
    }

    /// `ChangeVector`.
    pub fn change_vector(&self) -> Option<&str> {
        self.result["ChangeVector"].as_str()
    }

    /// `ActionRequests` (empty when `null`).
    pub fn action_requests(&self) -> Vec<Value> {
        self.result["ActionRequests"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }
}

/// Runs one conversation step: the request C#'s `RunConversationOperation` sends.
pub struct RunConversationCommand {
    turn: ConversationTurn,
    raft_id: Option<String>,
    result: Option<std::result::Result<ConversationResponse, String>>,
}

impl RunConversationCommand {
    /// The command for `turn`.
    pub fn new(turn: ConversationTurn) -> Self {
        // C# sends a Raft request id when the server is to assign a cluster-wide id.
        let raft_id = turn
            .conversation_id
            .ends_with('|')
            .then(RaftIdGenerator::new_id);
        Self {
            turn,
            raft_id,
            result: None,
        }
    }
}

impl RavenCommand for RunConversationCommand {
    /// The response, or why it could not be read.
    type Result = std::result::Result<ConversationResponse, String>;

    fn is_read_request(&self) -> bool {
        false
    }

    // Raw, to keep the body as received (C# reads it as JSON unless streaming).
    fn response_type(&self) -> ResponseType {
        ResponseType::Raw
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let url = format!("{}{}", node.url, self.turn.path_and_query(&node.database));
        if self.turn.attachments.is_empty() {
            return Ok(RavenRequest::post(url).with_body(RequestBody::json(&self.turn.body())?));
        }
        let boundary = MULTIPART_BOUNDARY;
        let mut request = RavenRequest::post(url).with_body(RequestBody::Bytes(
            self.turn.multipart_body(boundary).into(),
        ));
        request.add_header(
            "Content-Type",
            &format!("multipart/mixed; boundary=\"{boundary}\""),
        )?;
        Ok(request)
    }

    async fn set_response_raw(&mut self, response: Option<RavenResponse>) -> Result<()> {
        let Some(response) = response else {
            self.result = Some(Err("the server answered 404".to_owned()));
            return Ok(());
        };
        let mut raw = Vec::new();
        let mut stream = Box::pin(response.into_stream());
        while let Some(bytes) = stream.next().await {
            raw.extend_from_slice(&bytes?);
        }
        self.result = Some(parse_conversation_response(
            raw,
            self.turn.stream_property_path.is_some(),
        ));
        Ok(())
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        self.raft_id.as_deref()
    }

    fn into_result(self) -> Self::Result {
        self.result
            .expect("RunConversationCommand::into_result before a successful execution")
    }
}

/// Splits a response as C#'s `SetResponseRawAsync` does when streaming: every line that
/// doesn't start with `{` is a JSON string (a chunk); the first line that does is the result.
pub fn parse_conversation_response(
    raw: Vec<u8>,
    streaming: bool,
) -> std::result::Result<ConversationResponse, String> {
    let invalid = |e: serde_json::Error| {
        format!(
            "invalid conversation response ({e}): {}",
            String::from_utf8_lossy(&raw)
        )
    };
    if !streaming {
        let result = serde_json::from_slice(&raw).map_err(invalid)?;
        return Ok(ConversationResponse {
            raw,
            chunks: Vec::new(),
            result,
        });
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let mut chunks = Vec::new();
    let mut result = None;
    for line in text.lines() {
        if line.starts_with('{') {
            result = Some(serde_json::from_str(line).map_err(invalid)?);
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(Value::String(chunk)) => chunks.push(chunk),
            _ => chunks.push(line.to_owned()),
        }
    }
    let result =
        result.ok_or_else(|| format!("no final result in the streamed response: {text}"))?;
    Ok(ConversationResponse {
        raw,
        chunks,
        result,
    })
}

/// `GET /databases/{db}/ai/agent/conversation/messages`, as C#'s
/// `GetConversationMessagesOperation` sends it with default options (every message,
/// `detailLevel` given).
pub struct GetConversationMessagesCommand {
    conversation_id: String,
    detail_level: &'static str,
    result: Option<Option<Vec<u8>>>,
}

impl GetConversationMessagesCommand {
    /// The messages of `conversation_id` at `detail_level` (`Simple`, `Detailed` or `Full`).
    pub fn new(conversation_id: &str, detail_level: &'static str) -> Self {
        Self {
            conversation_id: conversation_id.to_owned(),
            detail_level,
            result: None,
        }
    }

    /// The path and query string, relative to the node URL.
    pub fn path_and_query(&self, database: &str) -> String {
        format!(
            "/databases/{database}/ai/agent/conversation/messages?conversationId={}&pageSize={}&detailLevel={}",
            escape_data_string(&self.conversation_id),
            i32::MAX,
            self.detail_level
        )
    }
}

impl RavenCommand for GetConversationMessagesCommand {
    /// The body as received; `None` for a 404.
    type Result = Option<Vec<u8>>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Raw
    }

    fn can_cache(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}{}",
            node.url,
            self.path_and_query(&node.database)
        )))
    }

    async fn set_response_raw(&mut self, response: Option<RavenResponse>) -> Result<()> {
        let Some(response) = response else {
            self.result = Some(None);
            return Ok(());
        };
        self.result = Some(Some(response.bytes().await?.to_vec()));
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        self.result
            .expect("GetConversationMessagesCommand::into_result before a successful execution")
    }
}
