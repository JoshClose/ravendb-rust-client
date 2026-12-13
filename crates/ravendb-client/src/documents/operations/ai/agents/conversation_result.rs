//! Port of `Raven.Client/Documents/Operations/AI/Agents/ConversationResult.cs`.
//!
//! Not ported: the internal `ToolsIterations`, which the client never reads.

use super::AiAgentActionRequest;
use crate::documents::ai::AiConversationResult;
use crate::documents::operations::ai::AiUsage;
use crate::exceptions::{Error, Result};
use crate::http::server_node::null_as_default;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use std::time::Duration;

/// Port of `ConversationResult<TAnswer>`: the result of one conversation turn, from
/// [`RunConversationOperation`](super::RunConversationOperation).
///
/// `T` is the type of the model's answer ([`response`](Self::response)): a type that
/// deserializes from the agent's output (C#'s `TSchema`), `String` for a turn without a
/// schema, or `serde_json::Value` to read any answer as JSON.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ConversationResult<T> {
    /// Port of `ConversationId`: the conversation document's id. For a new conversation
    /// (an id ending with `/` or `|`), the id the server gave it.
    pub conversation_id: Option<String>,
    /// Port of `ChangeVector`: the conversation document's change vector after the turn; send
    /// it with the next turn for optimistic concurrency.
    pub change_vector: Option<String>,
    /// Port of `Response`: the model's answer; `None` when it didn't answer (for example,
    /// when it asked for actions instead).
    pub response: Option<T>,
    /// Port of `TotalUsage`: the tokens used by the whole conversation so far.
    pub total_usage: Option<AiUsage>,
    /// Port of `Usage`: the tokens used by this turn.
    pub usage: Option<AiUsage>,
    /// Port of `Elapsed`: the time from the server's request to the model until its answer
    /// (zero when the server leaves it out, as C# reads it).
    pub elapsed: Duration,
    /// Port of `ActionRequests`: the actions the model asks the client to run; empty when
    /// there are none.
    pub action_requests: Vec<AiAgentActionRequest>,
}

/// The wire form of the result: `Response` is kept as raw JSON until its type is known.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Wire {
    #[serde(default)]
    conversation_id: Option<String>,
    #[serde(default)]
    change_vector: Option<String>,
    #[serde(default)]
    response: Option<Box<serde_json::value::RawValue>>,
    #[serde(default)]
    total_usage: Option<AiUsage>,
    #[serde(default)]
    usage: Option<AiUsage>,
    #[serde(default, deserialize_with = "elapsed")]
    elapsed: Duration,
    #[serde(default, deserialize_with = "null_as_default")]
    action_requests: Vec<AiAgentActionRequest>,
}

/// C#'s `TryGet(nameof(Elapsed), out TimeSpan)`: missing or `null` is zero, a string is .NET's
/// constant `TimeSpan` format.
fn elapsed<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Duration, D::Error> {
    crate::serde::time_span::option::deserialize(deserializer).map(Option::unwrap_or_default)
}

impl<T: DeserializeOwned> ConversationResult<T> {
    /// Port of the internal `Convert`: reads a turn's result from the JSON the server sends.
    pub fn from_json(json: &[u8]) -> Result<Self> {
        let wire: Wire = serde_json::from_slice(json)
            .map_err(|e| Error::deserialization("the conversation result", e))?;
        let response = match wire.response {
            None => None,
            Some(raw) if raw.get() == "null" => None,
            Some(raw) => Some(
                serde_json::from_str(raw.get())
                    .map_err(|e| Error::deserialization("the conversation's response", e))?,
            ),
        };
        Ok(Self {
            conversation_id: wire.conversation_id,
            change_vector: wire.change_vector,
            response,
            total_usage: wire.total_usage,
            usage: wire.usage,
            elapsed: wire.elapsed,
            action_requests: wire.action_requests,
        })
    }
}

impl<T> ConversationResult<T> {
    /// The turn's status as C#'s conversation decides it:
    /// [`ActionRequired`](AiConversationResult::ActionRequired) when the model asked for
    /// actions, [`Done`](AiConversationResult::Done) otherwise.
    pub fn status(&self) -> AiConversationResult {
        if self.action_requests.is_empty() {
            AiConversationResult::Done
        } else {
            AiConversationResult::ActionRequired
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::ai::agents::AiAgentActionRequestType;
    use serde_json::Value;

    // A result in the shape a 7.2.11 server sends (see the recordings under
    // tests/fixtures/ai_conversations/, checked in tests/ai_conversation_fixtures.rs):
    // PascalCase names, Elapsed as a constant-format TimeSpan, usages as AiUsage objects,
    // with values chosen here and a field the client doesn't know.
    const FULL: &str = r#"{
        "ConversationId": "chats/0000000000000000001-A",
        "ChangeVector": "A:12-abc",
        "Response": {"Answer": "Paris", "Confidence": 0.9},
        "TotalUsage": {"PromptTokens": 120, "CompletionTokens": 30, "TotalTokens": 150, "CachedTokens": 20, "ReasoningTokens": 4},
        "Usage": {"PromptTokens": 60, "CompletionTokens": 10, "TotalTokens": 70, "CachedTokens": 0, "ReasoningTokens": 0},
        "Elapsed": "00:00:02.1234567",
        "ActionRequests": [
            {"Name": "GetWeather", "ToolId": "call_abc", "Arguments": "{\"City\":\"Paris\"}", "Type": "UserAction", "SubConversationId": null}
        ],
        "SomethingNewer": [1, 2, 3]
    }"#;

    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Answer {
        answer: String,
        confidence: f64,
    }

    #[test]
    fn reads_a_typed_answer() {
        let result: ConversationResult<Answer> =
            ConversationResult::from_json(FULL.as_bytes()).unwrap();
        assert_eq!(
            result.conversation_id.as_deref(),
            Some("chats/0000000000000000001-A")
        );
        assert_eq!(result.change_vector.as_deref(), Some("A:12-abc"));
        assert_eq!(
            result.response,
            Some(Answer {
                answer: "Paris".to_owned(),
                confidence: 0.9
            })
        );
        assert_eq!(result.total_usage.unwrap().total_tokens, 150);
        assert_eq!(result.total_usage.unwrap().reasoning_tokens, 4);
        assert_eq!(result.usage.unwrap().prompt_tokens, 60);
        assert_eq!(result.elapsed, Duration::new(2, 123_456_700));
        assert_eq!(result.action_requests.len(), 1);
        let request = &result.action_requests[0];
        assert_eq!(request.name, "GetWeather");
        assert_eq!(request.tool_id, "call_abc");
        assert_eq!(request.arguments, r#"{"City":"Paris"}"#);
        assert_eq!(request.request_type, AiAgentActionRequestType::UserAction);
        assert_eq!(result.status(), AiConversationResult::ActionRequired);
    }

    #[test]
    fn reads_the_answer_as_json() {
        let result: ConversationResult<Value> =
            ConversationResult::from_json(FULL.as_bytes()).unwrap();
        assert_eq!(result.response.unwrap()["Answer"], "Paris");
    }

    // Port of the Node.js client's AiStreamingTest "should parse a raw string response" (with
    // the server's PascalCase names).
    #[test]
    fn reads_a_raw_string_answer() {
        let result: ConversationResult<String> = ConversationResult::from_json(
            br#"{"ConversationId":"conv/5-A","Response":"plain text answer","ChangeVector":"A:5-xyz","ActionRequests":[]}"#,
        )
        .unwrap();
        assert_eq!(result.conversation_id.as_deref(), Some("conv/5-A"));
        assert_eq!(result.response.as_deref(), Some("plain text answer"));
        assert_eq!(result.status(), AiConversationResult::Done);
    }

    #[test]
    fn missing_usage_elapsed_response_and_action_requests() {
        let result: ConversationResult<Answer> =
            ConversationResult::from_json(br#"{"ConversationId":"chats/1-A"}"#).unwrap();
        assert_eq!(result.response, None);
        assert_eq!(result.change_vector, None);
        assert_eq!(result.total_usage, None);
        assert_eq!(result.usage, None);
        assert_eq!(result.elapsed, Duration::ZERO);
        assert!(result.action_requests.is_empty());
        assert_eq!(result.status(), AiConversationResult::Done);

        let result: ConversationResult<Answer> = ConversationResult::from_json(
            br#"{"ConversationId":"chats/1-A","Response":null,"Usage":null,"TotalUsage":null,"Elapsed":null,"ActionRequests":null}"#,
        )
        .unwrap();
        assert_eq!(result.response, None);
        assert_eq!(result.usage, None);
        assert_eq!(result.elapsed, Duration::ZERO);
        assert!(result.action_requests.is_empty());
    }

    #[test]
    fn long_elapsed_times_keep_their_days() {
        let result: ConversationResult<Value> =
            ConversationResult::from_json(br#"{"Elapsed":"1.02:03:04.5"}"#).unwrap();
        assert_eq!(result.elapsed, Duration::new(93_784, 500_000_000));
    }

    #[test]
    fn invalid_results_fail_with_invalid_data() {
        for json in [
            &b"not json"[..],
            br#"{"Elapsed":"soon"}"#,
            br#"{"Response":"text but an object was expected"}"#,
        ] {
            let result = ConversationResult::<Answer>::from_json(json);
            assert!(
                matches!(result, Err(Error::InvalidData { .. })),
                "{:?}",
                result.map(|r| r.conversation_id)
            );
        }
    }
}
