//! Port of `AsyncDocumentQuery.Suggestions.cs` and `AsyncSuggestionDocumentQuery.cs`
//! (`IAsyncSuggestionDocumentQuery<T>`): suggestion queries.

use super::Lazy;
use super::abstract_document_query::AbstractDocumentQuery;
use super::document_query::DocumentQuery;
use super::query_result_mode::Tracked;
use crate::documents::queries::IndexQuery;
use crate::documents::queries::suggestions::{SuggestionBase, SuggestionBuilder, SuggestionResult};
use crate::exceptions::Result;
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::fmt;
use std::future::IntoFuture;
use std::marker::PhantomData;

impl<'s, T, M> DocumentQuery<'s, T, M> {
    /// Port of `SuggestUsing(Action<ISuggestionBuilder<T>>)`: turns the query into a
    /// suggestion query with the suggestion `builder` makes.
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// let suggestions = session
    ///     .query_index::<serde_json::Value>("Users/ByName")
    ///     .suggest_using(|b| b.by_field("Name", "jhon"))
    ///     .await?;
    /// println!("{:?}", suggestions["Name"].suggestions);
    /// # Ok(())
    /// # }
    /// ```
    pub fn suggest_using(
        self,
        builder: impl FnOnce(SuggestionBuilder) -> SuggestionBuilder,
    ) -> SuggestionDocumentQuery<'s, T, M> {
        SuggestionDocumentQuery::new(self).and_suggest_using(builder)
    }

    /// Port of `SuggestUsing(SuggestionBase)`: turns the query into a suggestion query with
    /// `suggestion`.
    pub fn suggest_using_suggestion(
        self,
        suggestion: impl Into<SuggestionBase>,
    ) -> SuggestionDocumentQuery<'s, T, M> {
        SuggestionDocumentQuery::new(self).and_suggest_using_suggestion(suggestion)
    }
}

/// Port of `IAsyncSuggestionDocumentQuery<T>`: a query that returns suggestions (one
/// [`SuggestionResult`] per field, by name) when awaited.
///
/// Get one from [`DocumentQuery::suggest_using`] or
/// [`DocumentQuery::suggest_using_suggestion`].
#[must_use = "a query does nothing until it is awaited"]
pub struct SuggestionDocumentQuery<'s, T, M = Tracked> {
    inner: AbstractDocumentQuery<'s>,
    _marker: PhantomData<fn() -> (T, M)>,
}

impl<'s, T, M> SuggestionDocumentQuery<'s, T, M> {
    fn new(query: DocumentQuery<'s, T, M>) -> Self {
        Self {
            inner: query.inner,
            _marker: PhantomData,
        }
    }

    /// Port of `AndSuggestUsing(Action<ISuggestionBuilder<T>>)`: adds the suggestion
    /// `builder` makes.
    pub fn and_suggest_using(
        mut self,
        builder: impl FnOnce(SuggestionBuilder) -> SuggestionBuilder,
    ) -> Self {
        let suggestion = builder(SuggestionBuilder::new()).build();
        self.inner.apply(|q| q.suggest_using(&suggestion?));
        self
    }

    /// Port of `AndSuggestUsing(SuggestionBase)`: adds `suggestion`.
    pub fn and_suggest_using_suggestion(mut self, suggestion: impl Into<SuggestionBase>) -> Self {
        let suggestion = suggestion.into();
        self.inner.apply(|q| q.suggest_using(&suggestion));
        self
    }

    /// Port of `GetIndexQuery()`: the query as it will be sent (a builder error, if any).
    pub fn index_query(&self) -> Result<IndexQuery> {
        self.inner.index_query()
    }

    /// Port of `ExecuteLazyAsync()`: the suggestion results, fetched when the [`Lazy`] is first
    /// asked for its value, in one request with the session's other lazy operations. As
    /// with [`DocumentQuery::lazily`], a query with out parameters or
    /// `after_query_executed` callbacks fails.
    pub fn execute_lazy(self) -> Lazy<HashMap<String, SuggestionResult>> {
        self.inner.execute_suggestions_lazy(None)
    }

    /// Port of `ExecuteLazyAsync(onEval)`: as [`execute_lazy`](Self::execute_lazy), running
    /// `on_eval` with the results once they arrive.
    pub fn execute_lazy_with<F>(self, on_eval: F) -> Lazy<HashMap<String, SuggestionResult>>
    where
        F: FnOnce(&HashMap<String, SuggestionResult>) + Send + 'static,
    {
        self.inner.execute_suggestions_lazy(Some(Box::new(on_eval)))
    }

    /// Port of `ExecuteAsync`: runs the query. Awaiting the query does the same.
    pub async fn execute(self) -> Result<HashMap<String, SuggestionResult>> {
        self.inner.execute_suggestions().await
    }
}

impl<T, M> fmt::Debug for SuggestionDocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.fmt(f)
    }
}

impl<T, M> fmt::Display for SuggestionDocumentQuery<'_, T, M> {
    /// Port of `ToString()`: the RQL text of the query.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.inner, f)
    }
}

impl<'s, T: 's, M: 's> IntoFuture for SuggestionDocumentQuery<'s, T, M> {
    type Output = Result<HashMap<String, SuggestionResult>>;
    type IntoFuture = BoxFuture<'s, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.execute())
    }
}
