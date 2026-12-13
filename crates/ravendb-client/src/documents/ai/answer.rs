//! Ports of `Raven.Client/Documents/AI/AiAnswer.cs` and `AiConversationResult.cs`.

use crate::documents::operations::ai::AiUsage;
use crate::documents::operations::ai::agents::ConversationResult;
use std::time::Duration;

/// Port of `AiConversationResult`: whether a conversation turn is finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AiConversationResult {
    /// Port of `Done`: the turn is complete and its answer is available.
    Done,
    /// Port of `ActionRequired`: the model asked for actions, which need responses before the
    /// conversation can go on.
    ActionRequired,
}

/// Port of `AiAnswer<TAnswer>`: the answer of one conversation turn.
///
/// `T` is the answer's type: a type that deserializes from the agent's output, `String` for a
/// turn without a schema, or `serde_json::Value`. A [`ConversationResult`] converts into one
/// the way C#'s conversation makes its answer:
///
/// ```
/// use ravendb_client::documents::ai::{AiAnswer, AiConversationResult};
/// use ravendb_client::documents::operations::ai::agents::ConversationResult;
///
/// let json = br#"{"ConversationId":"chats/1-A","Response":"Paris","ActionRequests":[],"Elapsed":"00:00:01.5000000"}"#;
/// let result: ConversationResult<String> = ConversationResult::from_json(json)?;
/// let answer = AiAnswer::from(result);
/// assert_eq!(answer.answer.as_deref(), Some("Paris"));
/// assert_eq!(answer.status, AiConversationResult::Done);
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct AiAnswer<T> {
    /// Port of `Answer`: what the model answered; `None` when it didn't answer (for example,
    /// when it asked for actions instead).
    pub answer: Option<T>,
    /// Port of `Status`.
    pub status: AiConversationResult,
    /// Port of `Usage`: the tokens the model used for this answer, if the server reported
    /// them.
    pub usage: Option<AiUsage>,
    /// Port of `Elapsed`: the time from the server's request to the model until its answer.
    pub elapsed: Duration,
}

impl<T> AiAnswer<T> {
    /// An answer with only a status (C#'s `new AiAnswer<TAnswer> { Status = status }`, which
    /// its conversation returns when there is nothing to send).
    pub fn with_status(status: AiConversationResult) -> Self {
        Self {
            answer: None,
            status,
            usage: None,
            elapsed: Duration::ZERO,
        }
    }
}

impl<T> From<ConversationResult<T>> for AiAnswer<T> {
    /// The answer C#'s conversation makes from a turn's result: the response, usage and
    /// elapsed time, with [`ActionRequired`](AiConversationResult::ActionRequired) when the
    /// model asked for actions and [`Done`](AiConversationResult::Done) otherwise.
    fn from(result: ConversationResult<T>) -> Self {
        Self {
            status: result.status(),
            answer: result.response,
            usage: result.usage,
            elapsed: result.elapsed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_only_answer_is_empty() {
        let answer = AiAnswer::<String>::with_status(AiConversationResult::Done);
        assert_eq!(answer.answer, None);
        assert_eq!(answer.status, AiConversationResult::Done);
        assert_eq!(answer.usage, None);
        assert_eq!(answer.elapsed, Duration::ZERO);
    }

    #[test]
    fn action_requests_make_the_answer_require_action() {
        let result: ConversationResult<serde_json::Value> = ConversationResult::from_json(
            br#"{"ConversationId":"chats/1-A","ChangeVector":"A:1-x","Response":null,
                "Usage":{"PromptTokens":3,"CompletionTokens":2,"TotalTokens":5},
                "Elapsed":"00:00:00.2500000",
                "ActionRequests":[{"Name":"lookup","ToolId":"call_1","Arguments":"{}"}]}"#,
        )
        .unwrap();
        let answer = AiAnswer::from(result);
        assert_eq!(answer.status, AiConversationResult::ActionRequired);
        assert_eq!(answer.answer, None);
        assert_eq!(answer.usage.unwrap().total_tokens, 5);
        assert_eq!(answer.elapsed, Duration::from_millis(250));
    }
}
