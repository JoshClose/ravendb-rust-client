//! Port of `Raven.Client.Documents.Queries.MoreLikeThis`: finding documents similar to a
//! given one ([`DocumentQuery::more_like_this`](crate::documents::session::DocumentQuery::more_like_this)).
//!
//! | C# | Rust |
//! |---|---|
//! | `MoreLikeThisOptions` | [`MoreLikeThisOptions`] |
//! | `MoreLikeThisStopWords` | [`MoreLikeThisStopWords`] |
//! | `MoreLikeThisBase`, `MoreLikeThisUsingAnyDocument`, `MoreLikeThisUsingDocument` | [`MoreLikeThisBase`] |
//! | `MoreLikeThisUsingDocumentForDocumentQuery<T>`, `MoreLikeThisBuilder<T>` (`IMoreLikeThisBuilderForAsyncDocumentQuery<T>`, `IMoreLikeThisOperations<T>`) | [`MoreLikeThisBuilder`] |
//! | `MoreLikeThisScope` | the scope the builder opens on the query (internal) |
//!
//! The index queried needs the compared fields stored or with term vectors.

use crate::documents::session::{Document, DocumentQuery};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Port of `MoreLikeThisOptions`: how terms are picked from the source document and
/// matched. Unset options take the server's defaults (the `DEFAULT_*` constants).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct MoreLikeThisOptions {
    /// Port of `MinimumTermFrequency`: terms rarer than this in the source document are
    /// ignored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_term_frequency: Option<i32>,
    /// Port of `MaximumQueryTerms`: at most this many terms are used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_query_terms: Option<i32>,
    /// Port of `MaximumNumberOfTokensParsed`: at most this many tokens are read from each
    /// field of the source document.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_number_of_tokens_parsed: Option<i32>,
    /// Port of `MinimumWordLength`: shorter words are ignored (`0`: no limit).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_word_length: Option<i32>,
    /// Port of `MaximumWordLength`: longer words are ignored (`0`: no limit).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_word_length: Option<i32>,
    /// Port of `MinimumDocumentFrequency`: terms in fewer documents are ignored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_document_frequency: Option<i32>,
    /// Port of `MaximumDocumentFrequency`: terms in more documents are ignored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_document_frequency: Option<i32>,
    /// Port of `MaximumDocumentFrequencyPercentage`: terms in more than this percentage of
    /// the documents are ignored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_document_frequency_percentage: Option<i32>,
    /// Port of `Boost`: whether terms are boosted by their score.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boost: Option<bool>,
    /// Port of `BoostFactor`: the boost of the terms when [`boost`](Self::boost) is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boost_factor: Option<f32>,
    /// Port of `StopWordsDocumentId`: the id of a [`MoreLikeThisStopWords`] document whose
    /// words are ignored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_words_document_id: Option<String>,
    /// Port of `Fields`: the fields compared (all the index's fields by default).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<String>>,
}

impl MoreLikeThisOptions {
    /// Port of `DefaultMaximumNumberOfTokensParsed`.
    pub const DEFAULT_MAXIMUM_NUMBER_OF_TOKENS_PARSED: i32 = 5000;
    /// Port of `DefaultMinimumTermFrequency`.
    pub const DEFAULT_MINIMUM_TERM_FREQUENCY: i32 = 2;
    /// Port of `DefaultMinimumDocumentFrequency`.
    pub const DEFAULT_MINIMUM_DOCUMENT_FREQUENCY: i32 = 5;
    /// Port of `DefaultMaximumDocumentFrequency`.
    pub const DEFAULT_MAXIMUM_DOCUMENT_FREQUENCY: i32 = i32::MAX;
    /// Port of `DefaultBoost`.
    pub const DEFAULT_BOOST: bool = false;
    /// Port of `DefaultBoostFactor`.
    pub const DEFAULT_BOOST_FACTOR: f32 = 1.0;
    /// Port of `DefaultMinimumWordLength`.
    pub const DEFAULT_MINIMUM_WORD_LENGTH: i32 = 0;
    /// Port of `DefaultMaximumWordLength`.
    pub const DEFAULT_MAXIMUM_WORD_LENGTH: i32 = 0;
    /// Port of `DefaultMaximumQueryTerms`.
    pub const DEFAULT_MAXIMUM_QUERY_TERMS: i32 = 25;

    /// No options set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `MinimumTermFrequency`.
    #[must_use]
    pub fn minimum_term_frequency(mut self, value: i32) -> Self {
        self.minimum_term_frequency = Some(value);
        self
    }

    /// Port of `MaximumQueryTerms`.
    #[must_use]
    pub fn maximum_query_terms(mut self, value: i32) -> Self {
        self.maximum_query_terms = Some(value);
        self
    }

    /// Port of `MaximumNumberOfTokensParsed`.
    #[must_use]
    pub fn maximum_number_of_tokens_parsed(mut self, value: i32) -> Self {
        self.maximum_number_of_tokens_parsed = Some(value);
        self
    }

    /// Port of `MinimumWordLength`.
    #[must_use]
    pub fn minimum_word_length(mut self, value: i32) -> Self {
        self.minimum_word_length = Some(value);
        self
    }

    /// Port of `MaximumWordLength`.
    #[must_use]
    pub fn maximum_word_length(mut self, value: i32) -> Self {
        self.maximum_word_length = Some(value);
        self
    }

    /// Port of `MinimumDocumentFrequency`.
    #[must_use]
    pub fn minimum_document_frequency(mut self, value: i32) -> Self {
        self.minimum_document_frequency = Some(value);
        self
    }

    /// Port of `MaximumDocumentFrequency`.
    #[must_use]
    pub fn maximum_document_frequency(mut self, value: i32) -> Self {
        self.maximum_document_frequency = Some(value);
        self
    }

    /// Port of `MaximumDocumentFrequencyPercentage`.
    #[must_use]
    pub fn maximum_document_frequency_percentage(mut self, value: i32) -> Self {
        self.maximum_document_frequency_percentage = Some(value);
        self
    }

    /// Port of `Boost`.
    #[must_use]
    pub fn boost(mut self, value: bool) -> Self {
        self.boost = Some(value);
        self
    }

    /// Port of `BoostFactor`.
    #[must_use]
    pub fn boost_factor(mut self, value: f32) -> Self {
        self.boost_factor = Some(value);
        self
    }

    /// Port of `StopWordsDocumentId`.
    #[must_use]
    pub fn stop_words_document_id(mut self, id: impl Into<String>) -> Self {
        self.stop_words_document_id = Some(id.into());
        self
    }

    /// Port of `Fields`.
    #[must_use]
    pub fn fields<I, F>(mut self, fields: I) -> Self
    where
        I: IntoIterator<Item = F>,
        F: Into<String>,
    {
        self.fields = Some(fields.into_iter().map(Into::into).collect());
        self
    }
}

/// Port of `MoreLikeThisStopWords`: a document listing words that more-like-this queries
/// ignore, named by [`MoreLikeThisOptions::stop_words_document_id`]. Store it with the
/// session under the id the options name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, crate::Document)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct MoreLikeThisStopWords {
    /// Port of `Id`.
    pub id: Option<String>,
    /// Port of `StopWords`.
    pub stop_words: Vec<String>,
}

impl MoreLikeThisStopWords {
    /// A stop-words document with these words (its id is set when it is stored).
    pub fn new<I, W>(stop_words: I) -> Self
    where
        I: IntoIterator<Item = W>,
        W: Into<String>,
    {
        Self {
            id: None,
            stop_words: stop_words.into_iter().map(Into::into).collect(),
        }
    }
}

/// Port of `MoreLikeThisBase` (`MoreLikeThisUsingAnyDocument`,
/// `MoreLikeThisUsingDocument`): a more-like-this clause without a where clause, for
/// [`DocumentQuery::more_like_this_base`].
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct MoreLikeThisBase {
    /// Port of `Options`.
    pub options: Option<MoreLikeThisOptions>,
    /// Port of `MoreLikeThisUsingDocument.DocumentJson`: the source document as JSON text;
    /// `None` for `MoreLikeThisUsingAnyDocument` (`moreLikeThis(true)`).
    pub document_json: Option<String>,
}

impl MoreLikeThisBase {
    /// Port of `MoreLikeThisUsingAnyDocument`.
    pub fn using_any_document() -> Self {
        Self::default()
    }

    /// Port of `MoreLikeThisUsingDocument(documentJson)`: documents similar to this JSON
    /// document.
    pub fn using_document(document_json: impl Into<String>) -> Self {
        Self {
            options: None,
            document_json: Some(document_json.into()),
        }
    }

    /// Port of `Options`.
    #[must_use]
    pub fn with_options(mut self, options: MoreLikeThisOptions) -> Self {
        self.options = Some(options);
        self
    }
}

type SourceQuery<'s, T, M> =
    Box<dyn FnOnce(DocumentQuery<'s, T, M>) -> DocumentQuery<'s, T, M> + 's>;

pub(crate) enum MoreLikeThisSource<'s, T, M> {
    AnyDocument,
    Document(String),
    Query(SourceQuery<'s, T, M>),
}

/// Port of `MoreLikeThisBuilder<T>` (`IMoreLikeThisBuilderForAsyncDocumentQuery<T>` and
/// `IMoreLikeThisOperations<T>`): picks the source of
/// [`DocumentQuery::more_like_this`] and its options.
///
/// ```no_run
/// # use ravendb_client::prelude::*;
/// # use ravendb_client::documents::queries::more_like_this::MoreLikeThisOptions;
/// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
/// let similar: Vec<serde_json::Value> = session
///     .query_index::<serde_json::Value>("Articles/ByBody")
///     .more_like_this(|b| {
///         b.using_document(|q| q.where_equals("id()", "articles/1"))
///             .with_options(MoreLikeThisOptions::new().fields(["Body"]));
///     })
///     .as_projection()
///     .await?;
/// # Ok(())
/// # }
/// ```
pub struct MoreLikeThisBuilder<'s, T, M> {
    pub(crate) source: Option<MoreLikeThisSource<'s, T, M>>,
    pub(crate) options: Option<MoreLikeThisOptions>,
}

impl<T, M> fmt::Debug for MoreLikeThisBuilder<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let source = match &self.source {
            None => "None",
            Some(MoreLikeThisSource::AnyDocument) => "AnyDocument",
            Some(MoreLikeThisSource::Document(_)) => "Document",
            Some(MoreLikeThisSource::Query(_)) => "Query",
        };
        f.debug_struct("MoreLikeThisBuilder")
            .field("source", &source)
            .field("options", &self.options)
            .finish()
    }
}

impl<'s, T, M> MoreLikeThisBuilder<'s, T, M> {
    pub(crate) fn new() -> Self {
        Self {
            source: None,
            options: None,
        }
    }

    /// Port of `UsingAnyDocument`: `moreLikeThis(true)`.
    pub fn using_any_document(&mut self) -> &mut Self {
        self.source = Some(MoreLikeThisSource::AnyDocument);
        self
    }

    /// Port of `UsingDocument(string documentJson)`: documents similar to this JSON
    /// document.
    pub fn using_document_json(&mut self, document_json: impl Into<String>) -> &mut Self {
        self.source = Some(MoreLikeThisSource::Document(document_json.into()));
        self
    }

    /// Port of `UsingDocument(Action<IFilterDocumentQueryBase<T, …>>)`: documents similar to
    /// the one the conditions `predicate` adds select (`moreLikeThis(id() = $p0)`).
    pub fn using_document(
        &mut self,
        predicate: impl FnOnce(DocumentQuery<'s, T, M>) -> DocumentQuery<'s, T, M> + 's,
    ) -> &mut Self {
        self.source = Some(MoreLikeThisSource::Query(Box::new(predicate)));
        self
    }

    /// Port of `WithOptions`.
    pub fn with_options(&mut self, options: MoreLikeThisOptions) -> &mut Self {
        self.options = Some(options);
        self
    }
}

// The stop-words document is a `Document` (its collection is `MoreLikeThisStopWords`).
const _: fn() = || {
    fn assert_document<D: Document>() {}
    assert_document::<MoreLikeThisStopWords>();
};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn options_serialize_like_csharp() {
        let options = MoreLikeThisOptions::new()
            .minimum_term_frequency(1)
            .boost_factor(1.5)
            .fields(["Body"]);
        assert_eq!(
            serde_json::to_value(&options).unwrap(),
            json!({ "MinimumTermFrequency": 1, "BoostFactor": 1.5, "Fields": ["Body"] })
        );
        assert_eq!(
            serde_json::to_value(MoreLikeThisOptions::new()).unwrap(),
            json!({})
        );
    }
}
