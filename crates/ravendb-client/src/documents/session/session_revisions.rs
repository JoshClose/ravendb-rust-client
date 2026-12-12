//! Port of the session's revisions: `DocumentSessionRevisionsAsync.cs`,
//! `DocumentSessionRevisions.cs` (merged: `DocumentSessionRevisionsBase`, the sync twin),
//! `IRevisionsSessionOperations*.cs`, `ILazyRevisionsOperations*`,
//! `Operations/GetRevisionOperation.cs`, `Operations/Lazy/LazyRevisionOperation.cs` and the
//! revision parts of `InMemoryDocumentSessionOperations.cs` (`IncludeRevisionsByChangeVector`,
//! `IncludeRevisionsIdByDateTimeBefore`, `RegisterRevisionIncludes`,
//! `CheckIfAllChangeVectorsAreAlreadyIncluded`,
//! `CheckIfRevisionByDateTimeBeforeAlreadyIncluded`).
//!
//! Revisions come back as [`Doc`] handles the session tracks with "ignore changes": they
//! can be read (and their metadata looked at with
//! [`metadata_for`](AdvancedSessionOperations::metadata_for)) but `save_changes` never writes
//! them, and they don't replace the document's own entity in the session.

mod get_revision_operation;
mod lazy_revision_operation;

use self::get_revision_operation::{GetRevisionOperation, GetRevisionsCountCommand};
use self::lazy_revision_operation::{LazyRevisionOperation, Mode};
use super::document::Document;
use super::in_memory_document_session_operations::id_key;
use super::operations::lazy::{DocMap, LazySlot};
use super::{AdvancedSessionOperations, Doc, ForceRevisionStrategy, Lazy};
use crate::exceptions::{Error, Result};
use crate::http::RavenCommand;
use chrono::{DateTime, SubsecRound, Utc};
use futures_util::future::BoxFuture;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fmt;
use std::future::IntoFuture;
use std::marker::PhantomData;
use std::sync::Arc;

/// Revisions the session received as includes.
#[derive(Debug, Clone, Default)]
pub(crate) struct IncludedRevisions {
    /// Port of `IncludeRevisionsByChangeVector`: revision documents by lowercase change
    /// vector (C# compares them case-insensitively).
    pub(crate) by_change_vector: HashMap<String, Value>,
    /// Port of `IncludeRevisionsIdByDateTimeBefore`: by lowercase document id, then by date
    /// (to 100 ns, C#'s `DateTime` precision).
    pub(crate) by_date_time_before: HashMap<String, HashMap<DateTime<Utc>, Value>>,
}

impl IncludedRevisions {
    /// Port of `CheckIfAllChangeVectorsAreAlreadyIncluded`.
    pub(crate) fn has_all_change_vectors(&self, change_vectors: &[String]) -> bool {
        // C# answers `false` before any revision was included.
        !self.by_change_vector.is_empty()
            && change_vectors.iter().all(|change_vector| {
                self.by_change_vector
                    .contains_key(&change_vector_key(change_vector))
            })
    }

    /// Port of `CheckIfRevisionByDateTimeBeforeAlreadyIncluded`.
    pub(crate) fn has_revision_before(&self, id: &str, before: DateTime<Utc>) -> bool {
        self.by_date_time_before
            .get(&id_key(id))
            .is_some_and(|by_date| by_date.contains_key(&ticks(before)))
    }
}

/// The key of a change vector in [`IncludedRevisions`].
pub(crate) fn change_vector_key(change_vector: &str) -> String {
    change_vector.to_lowercase()
}

/// A date at C#'s `DateTime` precision (100 ns), as the server writes dates.
pub(crate) fn ticks(date: DateTime<Utc>) -> DateTime<Utc> {
    date.trunc_subsecs(7)
}

impl AdvancedSessionOperations {
    /// Port of `RegisterRevisionIncludes`: the revisions a load (or query) included, by
    /// change vector and, for `include_revisions_before`, by document id and date.
    pub(crate) fn register_revision_includes(
        &mut self,
        revision_includes: Option<&Value>,
    ) -> Result<()> {
        if self.no_tracking {
            return Ok(());
        }
        let Some(Value::Array(revision_includes)) = revision_includes else {
            return Ok(());
        };
        for include in revision_includes {
            let Value::Object(include) = include else {
                continue;
            };
            let id = include.get("Id").and_then(Value::as_str);
            let change_vector = include.get("ChangeVector").and_then(Value::as_str);
            let before = include
                .get("Before")
                .and_then(Value::as_str)
                .and_then(parse_date);
            let revision = include.get("Revision").cloned().unwrap_or(Value::Null);
            if let Some(change_vector) = change_vector {
                // C# keeps the first revision registered for a change vector.
                self.included_revisions
                    .by_change_vector
                    .entry(change_vector_key(change_vector))
                    .or_insert_with(|| revision.clone());
            }
            if let (Some(before), Some(id)) = (before, id)
                && !id.trim().is_empty()
            {
                // C# replaces the document's dictionary with this one date.
                self.included_revisions
                    .by_date_time_before
                    .insert(id_key(id), HashMap::from([(ticks(before), revision)]));
            }
        }
        Ok(())
    }

    /// Port of `Advanced.Revisions`: the revisions of documents, and forced revision
    /// creation on `save_changes`.
    pub fn revisions(&mut self) -> RevisionsSessionOperations<'_> {
        RevisionsSessionOperations { session: self }
    }

    /// Runs a revisions operation: the request when needed (counted as a session request).
    async fn run_revision_operation(
        &mut self,
        operation: &mut GetRevisionOperation,
    ) -> Result<bool> {
        let Some(mut command) = operation.create_request(self) else {
            return Ok(false);
        };
        self.increment_request_count()?;
        let executor = Arc::clone(&self.request_executor);
        executor
            .execute(&mut command, Some(&self.session_info))
            .await?;
        operation.set_result(command.into_result());
        Ok(true)
    }
}

/// Parses a date the server wrote (`2024-01-02T03:04:05.1234567Z`, or without the `Z`); the
/// default `DateTime` (`0001-01-01…`) counts as none, as in C#.
fn parse_date(text: &str) -> Option<DateTime<Utc>> {
    let date = DateTime::parse_from_rfc3339(text)
        .map(|date| date.with_timezone(&Utc))
        .or_else(|_| {
            chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f").map(|d| d.and_utc())
        })
        .ok()?;
    (chrono::Datelike::year(&date) > 1).then_some(date)
}

/// Port of `IRevisionsSessionOperationsAsync` (and the sync twin): from
/// [`AdvancedSessionOperations::revisions`].
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String>, name: String }
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// // Newest first.
/// let revisions = session.advanced().revisions().get_for::<User>("users/1").await?;
/// let count = session.advanced().revisions().get_count_for("users/1").await?;
/// assert_eq!(revisions.len() as i64, count.min(25));
/// # Ok(()) }
/// ```
pub struct RevisionsSessionOperations<'s> {
    session: &'s mut AdvancedSessionOperations,
}

impl fmt::Debug for RevisionsSessionOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RevisionsSessionOperations")
            .finish_non_exhaustive()
    }
}

impl<'s> RevisionsSessionOperations<'s> {
    /// Port of `GetForAsync<T>(id, start, pageSize)`: the revisions of a document, newest
    /// first. Set [`start`](RevisionsForBuilder::start) and
    /// [`page_size`](RevisionsForBuilder::page_size) (default 0 and 25) on the builder, then
    /// `.await` it.
    pub fn get_for<T: Document>(self, id: impl Into<String>) -> RevisionsForBuilder<'s, T> {
        RevisionsForBuilder {
            session: self.session,
            id: id.into(),
            start: 0,
            page_size: 25,
            _type: PhantomData,
        }
    }

    /// Port of `GetMetadataForAsync(id, start, pageSize)`: the `@metadata` of a document's
    /// revisions, newest first (the server sends only the metadata).
    pub fn get_metadata_for(self, id: impl Into<String>) -> RevisionsMetadataForBuilder<'s> {
        RevisionsMetadataForBuilder {
            session: self.session,
            id: id.into(),
            start: 0,
            page_size: 25,
        }
    }

    /// Port of `GetAsync<T>(changeVector)`: the revision with this change vector, `None` if
    /// there is none. A revision included by an earlier load needs no request.
    pub async fn get<T: Document>(self, change_vector: &str) -> Result<Option<Doc<T>>> {
        let mut operation = GetRevisionOperation::by_change_vector(change_vector);
        self.session.run_revision_operation(&mut operation).await?;
        operation.revision_result(self.session)
    }

    /// Port of `GetAsync<T>(changeVectors)`: revisions by change vector (`None` for those
    /// that don't exist).
    pub async fn get_many<T, I, S>(
        self,
        change_vectors: I,
    ) -> Result<HashMap<String, Option<Doc<T>>>>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let change_vectors: Vec<String> = change_vectors.into_iter().map(Into::into).collect();
        let mut operation = GetRevisionOperation::by_change_vectors(change_vectors);
        self.session.run_revision_operation(&mut operation).await?;
        operation.revisions(self.session)
    }

    /// Port of `GetAsync<T>(id, date)`: the revision of the document as it was at `date`
    /// (the newest revision created at or before it), `None` if there is none. A revision
    /// included with `include_revisions_before` for that date needs no request.
    pub async fn get_before<T: Document>(
        self,
        id: &str,
        date: DateTime<Utc>,
    ) -> Result<Option<Doc<T>>> {
        let mut operation = GetRevisionOperation::before(id, date);
        if !self.session.run_revision_operation(&mut operation).await? {
            return operation.revision_result(self.session);
        }
        Ok(operation.revisions_for(self.session)?.into_iter().next())
    }

    /// Port of `GetCountForAsync(id)`: how many revisions the document has.
    pub async fn get_count_for(self, id: &str) -> Result<i64> {
        let mut command = GetRevisionsCountCommand::new(id)?;
        self.session.increment_request_count()?;
        let executor = Arc::clone(&self.session.request_executor);
        executor
            .execute(&mut command, Some(&self.session.session_info))
            .await?;
        Ok(command.into_result())
    }

    /// Port of `ForceRevisionCreationFor<T>(entity, strategy)`: `save_changes` creates a
    /// revision of the tracked entity's document, even when revisions aren't configured for
    /// its collection. Use [`ForceRevisionStrategy::Before`] (C#'s default): the revision
    /// holds the document as stored before the session's changes.
    pub fn force_revision_creation_for<T>(
        self,
        doc: &Doc<T>,
        strategy: ForceRevisionStrategy,
    ) -> Result<()> {
        let Some(id) = self
            .session
            .documents_by_entity
            .get(&doc.key())
            .map(|info| info.id.clone())
        else {
            return Err(Error::invalid_operation(
                "Cannot create a revision for the requested entity because it is Not tracked by the session",
            ));
        };
        self.add_id_to_list(&id, strategy)
    }

    /// Port of `ForceRevisionCreationFor(id, strategy)`: like
    /// [`force_revision_creation_for`](Self::force_revision_creation_for), by document id.
    pub fn force_revision_creation_for_id(
        self,
        id: &str,
        strategy: ForceRevisionStrategy,
    ) -> Result<()> {
        self.add_id_to_list(id, strategy)
    }

    /// Port of `AddIdToList`.
    fn add_id_to_list(self, id: &str, strategy: ForceRevisionStrategy) -> Result<()> {
        if id.is_empty() {
            return Err(Error::invalid_operation("Id cannot be null or empty."));
        }
        match self
            .session
            .ids_for_creating_forced_revisions
            .get(&id_key(id))
        {
            Some((_, existing)) if *existing != strategy => Err(Error::invalid_operation(format!(
                "A request for creating a revision was already made for document {id} in the current session but with a different force strategy.New strategy requested: {strategy}. Previous strategy: {existing}."
            ))),
            Some(_) => Ok(()),
            None => {
                self.session
                    .ids_for_creating_forced_revisions
                    .insert(id_key(id), (id.to_owned(), strategy));
                Ok(())
            }
        }
    }

    /// Port of `Revisions.Lazily`: revision lookups that run with the session's other lazy
    /// operations, in one request.
    pub fn lazily(self) -> LazyRevisionsOperations<'s> {
        LazyRevisionsOperations {
            session: self.session,
        }
    }
}

/// [`RevisionsSessionOperations::get_for`]: await it for the revisions.
#[must_use = "a request does nothing until it is awaited"]
pub struct RevisionsForBuilder<'s, T> {
    session: &'s mut AdvancedSessionOperations,
    id: String,
    start: i32,
    page_size: i32,
    _type: PhantomData<fn() -> T>,
}

impl<T> fmt::Debug for RevisionsForBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RevisionsForBuilder")
            .field("id", &self.id)
            .field("start", &self.start)
            .field("page_size", &self.page_size)
            .finish_non_exhaustive()
    }
}

impl<T> RevisionsForBuilder<'_, T> {
    /// Port of `start`: how many revisions to skip (default 0).
    pub fn start(mut self, start: i32) -> Self {
        self.start = start;
        self
    }

    /// Port of `pageSize`: the most revisions to return (default 25).
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }
}

impl<'s, T: Document> IntoFuture for RevisionsForBuilder<'s, T> {
    type Output = Result<Vec<Doc<T>>>;
    type IntoFuture = BoxFuture<'s, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut operation = GetRevisionOperation::for_id(
                &self.id,
                Some(self.start),
                Some(self.page_size),
                false,
            );
            self.session.run_revision_operation(&mut operation).await?;
            operation.revisions_for(self.session)
        })
    }
}

/// [`RevisionsSessionOperations::get_metadata_for`]: await it for the metadata.
#[must_use = "a request does nothing until it is awaited"]
pub struct RevisionsMetadataForBuilder<'s> {
    session: &'s mut AdvancedSessionOperations,
    id: String,
    start: i32,
    page_size: i32,
}

impl fmt::Debug for RevisionsMetadataForBuilder<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RevisionsMetadataForBuilder")
            .field("id", &self.id)
            .field("start", &self.start)
            .field("page_size", &self.page_size)
            .finish_non_exhaustive()
    }
}

impl RevisionsMetadataForBuilder<'_> {
    /// Port of `start` (default 0).
    pub fn start(mut self, start: i32) -> Self {
        self.start = start;
        self
    }

    /// Port of `pageSize` (default 25).
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }
}

impl<'s> IntoFuture for RevisionsMetadataForBuilder<'s> {
    type Output = Result<Vec<Map<String, Value>>>;
    type IntoFuture = BoxFuture<'s, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut operation = GetRevisionOperation::for_id(
                &self.id,
                Some(self.start),
                Some(self.page_size),
                true,
            );
            self.session.run_revision_operation(&mut operation).await?;
            Ok(operation.revisions_metadata_for())
        })
    }
}

/// Port of `ILazyRevisionsOperationsAsync`: from [`RevisionsSessionOperations::lazily`].
pub struct LazyRevisionsOperations<'s> {
    session: &'s mut AdvancedSessionOperations,
}

impl fmt::Debug for LazyRevisionsOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LazyRevisionsOperations")
            .finish_non_exhaustive()
    }
}

impl LazyRevisionsOperations<'_> {
    /// Port of `Lazily.GetForAsync<T>(id)`: the first 25 revisions of a document.
    pub fn get_for<T: Document>(self, id: &str) -> Lazy<Vec<Doc<T>>> {
        self.get_for_page(id, 0, 25)
    }

    /// Port of `Lazily.GetForAsync<T>(id, start, pageSize)`.
    pub fn get_for_page<T: Document>(
        self,
        id: &str,
        start: i32,
        page_size: i32,
    ) -> Lazy<Vec<Doc<T>>> {
        let slot = LazySlot::new();
        let operation = GetRevisionOperation::for_id(id, Some(start), Some(page_size), false);
        let lazy = LazyRevisionOperation::new(operation, Mode::Multi(Arc::clone(&slot)));
        self.session.add_lazy_operation(Box::new(lazy), slot)
    }

    /// Port of `Lazily.GetMetadataForAsync(id)`: the metadata of the first 25 revisions.
    pub fn get_metadata_for(self, id: &str) -> Lazy<Vec<Map<String, Value>>> {
        self.get_metadata_for_page(id, 0, 25)
    }

    /// Port of `Lazily.GetMetadataForAsync(id, start, pageSize)`.
    pub fn get_metadata_for_page(
        self,
        id: &str,
        start: i32,
        page_size: i32,
    ) -> Lazy<Vec<Map<String, Value>>> {
        let slot = LazySlot::new();
        let operation = GetRevisionOperation::for_id(id, Some(start), Some(page_size), false);
        let lazy =
            LazyRevisionOperation::<Value>::new(operation, Mode::ListOfMetadata(Arc::clone(&slot)));
        self.session.add_lazy_operation(Box::new(lazy), slot)
    }

    /// Port of `Lazily.GetAsync<T>(changeVector)`.
    pub fn get<T: Document>(self, change_vector: &str) -> Lazy<Option<Doc<T>>> {
        let slot = LazySlot::new();
        let operation = GetRevisionOperation::by_change_vector(change_vector);
        let lazy = LazyRevisionOperation::new(operation, Mode::Single(Arc::clone(&slot)));
        self.session.add_lazy_operation(Box::new(lazy), slot)
    }

    /// Port of `Lazily.GetAsync<T>(changeVectors)`.
    pub fn get_many<T, I, S>(self, change_vectors: I) -> Lazy<HashMap<String, Option<Doc<T>>>>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let slot: Arc<LazySlot<DocMap<T>>> = LazySlot::new();
        let operation = GetRevisionOperation::by_change_vectors(
            change_vectors.into_iter().map(Into::into).collect(),
        );
        let lazy = LazyRevisionOperation::new(operation, Mode::Map(Arc::clone(&slot)));
        self.session.add_lazy_operation(Box::new(lazy), slot)
    }

    /// Port of `Lazily.GetAsync<T>(id, dateTime)`.
    pub fn get_before<T: Document>(self, id: &str, date: DateTime<Utc>) -> Lazy<Option<Doc<T>>> {
        let slot = LazySlot::new();
        let operation = GetRevisionOperation::before(id, date);
        let lazy = LazyRevisionOperation::new(operation, Mode::Single(Arc::clone(&slot)));
        self.session.add_lazy_operation(Box::new(lazy), slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn registers_included_revisions_like_csharp() {
        let mut included = IncludedRevisions::default();
        assert!(!included.has_all_change_vectors(&[]));
        included
            .by_change_vector
            .insert(change_vector_key("A:1-X"), json!({}));
        assert!(included.has_all_change_vectors(&["a:1-x".to_owned()]));
        assert!(!included.has_all_change_vectors(&["a:1-x".to_owned(), "B:2-y".to_owned()]));

        let date: DateTime<Utc> = "2024-01-02T03:04:05.123456789Z".parse().unwrap();
        included
            .by_date_time_before
            .insert(id_key("Users/1"), HashMap::from([(ticks(date), json!({}))]));
        assert!(included.has_revision_before("users/1", date));
        assert!(!included.has_revision_before("users/2", date));
    }

    #[test]
    fn parses_server_dates() {
        assert_eq!(
            parse_date("2024-01-02T03:04:05.1234567Z"),
            Some("2024-01-02T03:04:05.1234567Z".parse().unwrap())
        );
        assert_eq!(
            parse_date("2024-01-02T03:04:05.1234567"),
            Some("2024-01-02T03:04:05.1234567Z".parse().unwrap())
        );
        assert_eq!(parse_date("0001-01-01T00:00:00.0000000"), None);
        assert_eq!(parse_date("nonsense"), None);
    }
}
