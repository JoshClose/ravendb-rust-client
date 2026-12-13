//! Port of `Raven.Client/Documents/Operations/AI/AiUsage.cs`.
//!
//! Not ported: the internal `UpdateFrom` (it reads a model provider's own usage object, which
//! only the server sees) and `GetUsageDifference` (the server's per-turn accounting).

use serde::{Deserialize, Serialize};
use std::ops::{Add, AddAssign};

/// Port of `AiUsage`: the tokens a model used, as the server reports them for a conversation
/// turn ([`ConversationResult`](super::agents::ConversationResult)) or a whole conversation
/// ([`AiConversationMessagesResult`](super::agents::AiConversationMessagesResult)).
///
/// Counters the server leaves out read as 0. Usages add up with `+` and `+=` (C#'s internal
/// `Add`), for example to total the turns of a conversation:
///
/// ```
/// use ravendb_client::documents::operations::ai::AiUsage;
///
/// let mut turn = AiUsage::default();
/// turn.prompt_tokens = 10;
/// turn.completion_tokens = 5;
/// turn.total_tokens = 15;
/// let total = turn + turn;
/// assert_eq!(total.total_tokens, 30);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiUsage {
    /// Port of `PromptTokens`: the tokens of the prompts.
    pub prompt_tokens: i64,
    /// Port of `CompletionTokens`: the tokens the model produced.
    pub completion_tokens: i64,
    /// Port of `TotalTokens`: prompt and completion tokens together.
    pub total_tokens: i64,
    /// Port of `CachedTokens`: the prompt tokens served from the provider's cache, when it
    /// reports them.
    pub cached_tokens: i64,
    /// Port of `ReasoningTokens`: the part of the completion tokens the model used for
    /// reasoning.
    pub reasoning_tokens: i64,
}

impl AddAssign for AiUsage {
    /// Port of `Add(other)`: adds each counter of `other`.
    fn add_assign(&mut self, other: Self) {
        self.prompt_tokens += other.prompt_tokens;
        self.completion_tokens += other.completion_tokens;
        self.total_tokens += other.total_tokens;
        self.cached_tokens += other.cached_tokens;
        self.reasoning_tokens += other.reasoning_tokens;
    }
}

impl Add for AiUsage {
    type Output = Self;

    /// The sum of two usages, counter by counter.
    fn add(mut self, other: Self) -> Self {
        self += other;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_like_csharp_to_json() {
        // C#'s ToJson (and Write) order: PromptTokens, CompletionTokens, TotalTokens,
        // CachedTokens, ReasoningTokens.
        let usage = AiUsage {
            prompt_tokens: 10,
            completion_tokens: 5,
            total_tokens: 15,
            cached_tokens: 2,
            reasoning_tokens: 1,
        };
        assert_eq!(
            serde_json::to_string(&usage).unwrap(),
            r#"{"PromptTokens":10,"CompletionTokens":5,"TotalTokens":15,"CachedTokens":2,"ReasoningTokens":1}"#
        );
        let back: AiUsage = serde_json::from_str(&serde_json::to_string(&usage).unwrap()).unwrap();
        assert_eq!(back, usage);
    }

    #[test]
    fn missing_counters_read_as_zero_and_unknown_fields_are_ignored() {
        let usage: AiUsage =
            serde_json::from_str(r#"{"TotalTokens":7,"SomethingNew":true}"#).unwrap();
        assert_eq!(
            usage,
            AiUsage {
                total_tokens: 7,
                ..AiUsage::default()
            }
        );
    }

    #[test]
    fn adds_counter_by_counter() {
        let a = AiUsage {
            prompt_tokens: 1,
            completion_tokens: 2,
            total_tokens: 3,
            cached_tokens: 4,
            reasoning_tokens: 5,
        };
        let mut b = a;
        b += a;
        assert_eq!(
            b,
            AiUsage {
                prompt_tokens: 2,
                completion_tokens: 4,
                total_tokens: 6,
                cached_tokens: 8,
                reasoning_tokens: 10,
            }
        );
        assert_eq!(a + a, b);
    }
}
