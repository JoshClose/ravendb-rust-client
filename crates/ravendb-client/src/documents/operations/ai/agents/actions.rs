//! Ports of `Raven.Client/Documents/Operations/AI/Agents/AiAgentActionRequest.cs` (with
//! `AiAgentActionRequestType`), `AiAgentActionResponse.cs` and
//! `AiAgentArtificialActionResponse.cs`: the tool calls of a conversation.
//!
//! Not ported: `AiAgentActionRequest.IsEqual` (internal; the struct derives `PartialEq`) and
//! `ToString` (the JSON is `serde_json::to_string`).

use crate::exceptions::{Error, Result};
use crate::http::server_node::null_as_default;
use crate::util::macros::server_enum;
use serde::{Deserialize, Serialize};

/// Port of `AiAgentActionRequest`: the model asks the client to run one of the agent's
/// actions. Answer it with an [`AiAgentActionResponse`] carrying the same
/// [`tool_id`](Self::tool_id) in the next turn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AiAgentActionRequest {
    /// Port of `Name`: the action (tool) the model wants to run.
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    /// Port of `ToolId`: identifies this call; the response must carry it.
    #[serde(default, deserialize_with = "null_as_default")]
    pub tool_id: String,
    /// Port of `Arguments`: the action's arguments, as JSON text.
    #[serde(default, deserialize_with = "null_as_default")]
    pub arguments: String,
    /// Port of the internal `Type`: a user action, or a call to a sub-agent.
    #[serde(rename = "Type", default, deserialize_with = "null_as_default")]
    pub request_type: AiAgentActionRequestType,
    /// Port of the internal `SubConversationId`: the sub-agent's conversation, for a
    /// sub-agent call.
    #[serde(default)]
    pub sub_conversation_id: Option<String>,
}

server_enum! {
    /// Port of `AiAgentActionRequestType`.
    pub enum AiAgentActionRequestType {
        /// `UserAction`: an action the client runs.
        UserAction,
        /// `SubAgent`: a question for one of the agent's sub-agents.
        SubAgent,
    }
}

/// Port of `AiAgentActionResponse`: the client's response to an [`AiAgentActionRequest`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AiAgentActionResponse {
    /// Port of `ToolId`: the request's [`tool_id`](AiAgentActionRequest::tool_id).
    #[serde(default, deserialize_with = "null_as_default")]
    pub tool_id: String,
    /// Port of `Content`: the action's result, given to the model.
    #[serde(default, deserialize_with = "null_as_default")]
    pub content: String,
}

impl AiAgentActionResponse {
    /// A response to the call `tool_id`.
    pub fn new(tool_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            tool_id: tool_id.into(),
            content: content.into(),
        }
    }
}

/// Port of `AiAgentArtificialActionResponse`: a tool call and its response, added to the
/// conversation as if the model had made the call (to give the model context it didn't ask
/// for).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AiAgentArtificialActionResponse {
    /// Port of `ToolId`: the name of the call, as the model will see it.
    #[serde(default, deserialize_with = "null_as_default")]
    pub tool_id: String,
    /// Port of `Content`: the call's result.
    #[serde(default, deserialize_with = "null_as_default")]
    pub content: String,
}

impl AiAgentArtificialActionResponse {
    /// An artificial call `tool_id` that returned `content`.
    pub fn new(tool_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            tool_id: tool_id.into(),
            content: content.into(),
        }
    }

    /// Port of `Validate`: fails when the tool id or the content is empty or whitespace,
    /// with C#'s message (the property's name).
    pub fn validate(&self) -> Result<()> {
        if self.tool_id.trim().is_empty() {
            return Err(Error::invalid_argument("ToolId"));
        }
        if self.content.trim().is_empty() {
            return Err(Error::invalid_argument("Content"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_serialize_as_csharp_to_json() {
        // C#'s ToJson order: Name, ToolId, Arguments, Type, SubConversationId.
        let request = AiAgentActionRequest {
            name: "lookup".to_owned(),
            tool_id: "call_1".to_owned(),
            arguments: r#"{"id":"orders/1"}"#.to_owned(),
            request_type: AiAgentActionRequestType::SubAgent,
            sub_conversation_id: Some("chats/2-A".to_owned()),
        };
        let json = serde_json::to_string(&request).unwrap();
        assert_eq!(
            json,
            r#"{"Name":"lookup","ToolId":"call_1","Arguments":"{\"id\":\"orders/1\"}","Type":"SubAgent","SubConversationId":"chats/2-A"}"#
        );
        assert_eq!(
            serde_json::from_str::<AiAgentActionRequest>(&json).unwrap(),
            request
        );
    }

    #[test]
    fn requests_read_missing_and_unknown_values() {
        let request: AiAgentActionRequest = serde_json::from_str(
            r#"{"Name":"lookup","ToolId":"call_1","Arguments":null,"Type":"Telepathy","Future":1}"#,
        )
        .unwrap();
        assert_eq!(request.arguments, "");
        assert_eq!(
            request.request_type,
            AiAgentActionRequestType::Unknown("Telepathy".to_owned())
        );
        assert_eq!(request.sub_conversation_id, None);

        let request: AiAgentActionRequest = serde_json::from_str(r#"{"ToolId":"t"}"#).unwrap();
        assert_eq!(request.request_type, AiAgentActionRequestType::UserAction);
        assert_eq!(request.name, "");
    }

    #[test]
    fn responses_serialize_tool_id_and_content() {
        assert_eq!(
            serde_json::to_string(&AiAgentActionResponse::new("call_1", "42")).unwrap(),
            r#"{"ToolId":"call_1","Content":"42"}"#
        );
        assert_eq!(
            serde_json::to_string(&AiAgentArtificialActionResponse::new("prefs", "{}")).unwrap(),
            r#"{"ToolId":"prefs","Content":"{}"}"#
        );
    }

    #[test]
    fn artificial_responses_validate_like_csharp() {
        assert!(
            AiAgentArtificialActionResponse::new("tool-1", "some result")
                .validate()
                .is_ok()
        );
        for (tool_id, content, expected) in [
            ("", "x", "ToolId"),
            ("  ", "x", "ToolId"),
            ("tool-1", "", "Content"),
            ("tool-1", "\t", "Content"),
        ] {
            let error = AiAgentArtificialActionResponse::new(tool_id, content)
                .validate()
                .unwrap_err();
            assert!(
                matches!(&error, Error::InvalidArgument { message } if message == expected),
                "{error:?}"
            );
        }
    }
}
