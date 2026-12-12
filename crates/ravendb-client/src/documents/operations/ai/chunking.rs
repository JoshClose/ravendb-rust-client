//! Port of `Raven.Client/Documents/Operations/AI/ChunkingOptions.cs` (with `ChunkingMethod`).

use crate::util::macros::server_enum;
use serde::{Deserialize, Serialize};

server_enum! {
    /// Port of `ChunkingMethod`: how text is split before embeddings are generated.
    pub enum ChunkingMethod {
        /// `PlainTextSplit`.
        PlainTextSplit,
        /// `PlainTextSplitLines`.
        PlainTextSplitLines,
        /// `PlainTextSplitParagraphs`.
        PlainTextSplitParagraphs,
        /// `MarkDownSplitLines`.
        MarkDownSplitLines,
        /// `MarkDownSplitParagraphs`.
        MarkDownSplitParagraphs,
        /// `HtmlStrip`: removes the HTML markup, then splits.
        HtmlStrip,
    }
}

/// Port of `ChunkingOptions`: how text is split into chunks, each embedded on its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct ChunkingOptions {
    /// Port of `ChunkingMethod`.
    pub chunking_method: ChunkingMethod,
    /// Port of `MaxTokensPerChunk`: 512 by default.
    pub max_tokens_per_chunk: i32,
    /// Port of `OverlapTokens`: tokens repeated from one chunk to the next (only with the
    /// paragraph methods).
    pub overlap_tokens: i32,
    /// Port of `ContextPrefix`: text added before each chunk.
    pub context_prefix: Option<String>,
    /// Port of the internal `NoChunking`, written as C# writes it.
    no_chunking: bool,
}

impl Default for ChunkingOptions {
    fn default() -> Self {
        Self {
            chunking_method: ChunkingMethod::PlainTextSplit,
            max_tokens_per_chunk: 512,
            overlap_tokens: 0,
            context_prefix: None,
            no_chunking: false,
        }
    }
}

impl ChunkingOptions {
    /// Chunks of at most `max_tokens_per_chunk` tokens, split with `chunking_method`.
    pub fn new(chunking_method: ChunkingMethod, max_tokens_per_chunk: i32) -> Self {
        Self {
            chunking_method,
            max_tokens_per_chunk,
            ..Self::default()
        }
    }

    /// Port of the internal `Validate`: adds what is wrong to `errors`, naming `source` (the
    /// path or script the options are for).
    pub(crate) fn validate(&self, source: &str, errors: &mut Vec<String>) {
        if self
            .context_prefix
            .as_deref()
            .is_some_and(|p| p.trim().is_empty())
        {
            errors.push(format!(
                "'{source}': ContextPrefix cannot be empty or whitespace-only. Either provide a \
                 non-empty value or omit it."
            ));
        }
        if self.no_chunking {
            return;
        }
        if self.max_tokens_per_chunk <= 0 {
            errors.push(format!(
                "'{source}': MaxTokensPerChunk value has to be greater than 0."
            ));
        }
        if self.overlap_tokens < 0 {
            errors.push(format!(
                "'{source}': OverlapTokens value cannot be negative."
            ));
        }
        if self.overlap_tokens > self.max_tokens_per_chunk {
            errors.push(format!(
                "'{source}': OverlapTokens cannot be greater than MaxTokensPerChunk."
            ));
        }
        if self.overlap_tokens > 0
            && !matches!(
                self.chunking_method,
                ChunkingMethod::MarkDownSplitParagraphs | ChunkingMethod::PlainTextSplitParagraphs
            )
        {
            errors.push(format!(
                "'{source}': OverlapTokens option is only supported for the following chunking \
                 methods: MarkDownSplitParagraphs, PlainTextSplitParagraphs."
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_as_csharp() {
        let mut errors = Vec::new();
        let mut options = ChunkingOptions::new(ChunkingMethod::PlainTextSplit, 10);
        options.overlap_tokens = 20;
        options.context_prefix = Some(" ".to_owned());
        options.validate("Name", &mut errors);
        assert_eq!(
            errors,
            [
                "'Name': ContextPrefix cannot be empty or whitespace-only. Either provide a non-empty value or omit it.",
                "'Name': OverlapTokens cannot be greater than MaxTokensPerChunk.",
                "'Name': OverlapTokens option is only supported for the following chunking methods: MarkDownSplitParagraphs, PlainTextSplitParagraphs.",
            ]
        );
        errors.clear();
        let mut paragraphs = ChunkingOptions::new(ChunkingMethod::PlainTextSplitParagraphs, 0);
        paragraphs.overlap_tokens = -1;
        paragraphs.validate("x", &mut errors);
        assert_eq!(
            errors,
            [
                "'x': MaxTokensPerChunk value has to be greater than 0.",
                "'x': OverlapTokens value cannot be negative.",
            ]
        );
    }
}
