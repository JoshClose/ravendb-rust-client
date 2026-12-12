//! Port of the session's counters: `SessionCountersBase.cs`, `AsyncSessionDocumentCounters.cs`
//! (with the merged sync twin `SessionDocumentCounters.cs`), `ISessionDocumentCounters*.cs`,
//! `IAsyncSessionDocumentCounters.cs`, `AsyncDocumentSession.CountersFor.cs` (and
//! `DocumentSession.CountersFor.cs`), the counter parts of
//! `InMemoryDocumentSessionOperations.cs` (`CountersByDocId`, `RegisterCounters`,
//! `RegisterMissingCounters`) and `BatchOperation.HandleCounters`.
//!
//! The session keeps the counter values it has seen per document (C#'s `CountersByDocId`):
//! from reads, from counter includes of loads (and, with Phase 3, queries) and from the
//! results of `save_changes`. Reads answer from that cache when it is enough, with C#'s
//! rules, and otherwise ask the server.

use super::in_memory_document_session_operations::{DeferredCommand, id_key};
use super::{AdvancedSessionOperations, Doc, DocumentSession};
use crate::constants::documents::metadata;
use crate::documents::commands::batches::{CommandType, CountersBatchCommandData};
use crate::documents::operations::counters::{
    CounterOperation, CountersDetail, GetCounterValuesCommand,
};
use crate::exceptions::{Error, Result};
use crate::http::RavenCommand;
use indexmap::IndexMap;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

/// C#'s `CountersByDocId`, keyed by lowercase document id (`id_key`).
pub(crate) type CountersByDocId = HashMap<String, CountersCache>;

/// The counters of one document the session knows (C#'s `(bool GotAll, Dictionary<string,
/// long?> Values)`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CountersCache {
    /// Every counter of the document is in `values`.
    pub(crate) got_all: bool,
    /// The values, by counter name compared case-insensitively.
    pub(crate) values: CounterValues,
}

/// Counter values by name, compared case-insensitively as C#'s
/// `Dictionary<string, long?>(StringComparer.OrdinalIgnoreCase)`: a name keeps the case it
/// was first added with. `None` marks a counter known not to exist.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CounterValues {
    by_key: IndexMap<String, (String, Option<i64>)>,
}

fn name_key(name: &str) -> String {
    name.to_lowercase()
}

impl CounterValues {
    /// Port of `TryGetValue`: `Some(value)` when the counter is in the cache.
    pub(crate) fn get(&self, name: &str) -> Option<Option<i64>> {
        self.by_key.get(&name_key(name)).map(|(_, value)| *value)
    }

    /// Port of `ContainsKey`.
    pub(crate) fn contains(&self, name: &str) -> bool {
        self.by_key.contains_key(&name_key(name))
    }

    /// Port of the indexer's setter: an existing name keeps its case.
    pub(crate) fn insert(&mut self, name: &str, value: Option<i64>) {
        match self.by_key.get_mut(&name_key(name)) {
            Some(entry) => entry.1 = value,
            None => {
                self.by_key.insert(name_key(name), (name.to_owned(), value));
            }
        }
    }

    /// Port of `Remove`.
    pub(crate) fn remove(&mut self, name: &str) {
        self.by_key.shift_remove(&name_key(name));
    }

    /// Port of `Clear`.
    pub(crate) fn clear(&mut self) {
        self.by_key.clear();
    }

    pub(crate) fn len(&self) -> usize {
        self.by_key.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }

    /// The names, as first added.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.by_key.values().map(|(name, _)| name.as_str())
    }

    /// The values by name, as first added.
    pub(crate) fn to_map(&self) -> HashMap<String, Option<i64>> {
        self.by_key.values().cloned().collect()
    }
}

/// Case-insensitive membership in a list of names (C#'s `BinarySearch` with
/// `StringComparison.OrdinalIgnoreCase` on the sorted `@counters` metadata).
fn contains_name(names: &[String], name: &str) -> bool {
    let key = name_key(name);
    names.iter().any(|n| name_key(n) == key)
}

/// The `@counters` names in a tracked document's metadata (`None` if it has none).
fn metadata_counters(metadata: &Map<String, Value>) -> Option<Vec<String>> {
    metadata
        .get(metadata::COUNTERS)
        .and_then(Value::as_array)
        .map(|names| {
            names
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
}

fn missing_field(command_type: &str, field: &str) -> Error {
    Error::invalid_operation(format!(
        "{command_type} response is invalid. Field '{field}' is missing."
    ))
}

// --- the cache, filled by loads, queries and save_changes ---------------------------------

impl AdvancedSessionOperations {
    /// Port of `RegisterCounters(resultCounters, ids, countersToInclude, gotAll)`: the
    /// counter includes of a load (`counters_to_include` empty with `got_all` for
    /// `include_all_counters`).
    pub(crate) fn register_counters(
        &mut self,
        counter_includes: Option<&Value>,
        ids: &[String],
        counters_to_include: &[String],
        got_all: bool,
    ) -> Result<()> {
        if self.no_tracking {
            return Ok(());
        }
        match counter_includes
            .and_then(Value::as_object)
            .filter(|counters| !counters.is_empty())
        {
            None => {
                if got_all {
                    for id in ids {
                        self.set_got_all_counters_for_document(id);
                    }
                    return Ok(());
                }
            }
            Some(result_counters) => {
                // C# passes no `countersToInclude` here and would fail on a cached
                // document; the counters asked for (all of them with `got_all`) are what a
                // load result replaces.
                let requested: &[String] = if got_all { &[] } else { counters_to_include };
                for (id, counters) in result_counters {
                    let Some(counters) = counters.as_array() else {
                        continue;
                    };
                    if counters.is_empty() && !got_all {
                        continue;
                    }
                    self.register_counters_for_document(id, got_all, counters, requested);
                }
            }
        }
        self.register_missing_counters_for_ids(ids, counters_to_include);
        Ok(())
    }

    /// Port of `RegisterCounters(resultCounters, countersToInclude)`: the counter includes
    /// of a query, by document id (an empty list means every counter). The hook for
    /// `QueryOperation` (Phase 3).
    #[allow(dead_code, reason = "used by queries (Phase 3)")]
    pub(crate) fn register_counters_by_source(
        &mut self,
        result_counters: Option<&Value>,
        counters_to_include: &HashMap<String, Vec<String>>,
    ) -> Result<()> {
        if self.no_tracking {
            return Ok(());
        }
        let included = |id: &str| -> Option<&Vec<String>> {
            counters_to_include.get(id).or_else(|| {
                let key = id_key(id);
                counters_to_include
                    .iter()
                    .find(|(doc_id, _)| id_key(doc_id) == key)
                    .map(|(_, names)| names)
            })
        };
        match result_counters
            .and_then(Value::as_object)
            .filter(|counters| !counters.is_empty())
        {
            // Port of `SetGotAllInCacheIfNeeded`.
            None => {
                for (id, names) in counters_to_include {
                    if names.is_empty() {
                        self.set_got_all_counters_for_document(id);
                    }
                }
            }
            // Port of `RegisterCountersInternal` with `fromQueryResult`.
            Some(result_counters) => {
                for (id, counters) in result_counters {
                    let Some(counters) = counters.as_array() else {
                        continue;
                    };
                    let names = included(id);
                    let got_all = names.is_some_and(Vec::is_empty);
                    if counters.is_empty() && !got_all {
                        if let (Some(cache), Some(names)) =
                            (self.counters_by_doc_id.get_mut(&id_key(id)), names)
                        {
                            for name in names {
                                cache.values.remove(name);
                            }
                        }
                        continue;
                    }
                    let requested = names.cloned().unwrap_or_default();
                    self.register_counters_for_document(id, got_all, counters, &requested);
                }
            }
        }
        // Port of `RegisterMissingCounters(countersToInclude)`.
        for (id, names) in counters_to_include {
            let cache = self.counters_by_doc_id.entry(id_key(id)).or_default();
            for name in names {
                if !cache.values.contains(name) {
                    cache.values.insert(name, None);
                }
            }
        }
        Ok(())
    }

    /// Port of `RegisterCountersForDocument`: the counters the server returned for `id`
    /// replace those asked for (`requested`; empty means all of them).
    fn register_counters_for_document(
        &mut self,
        id: &str,
        got_all: bool,
        counters: &[Value],
        requested: &[String],
    ) {
        let cache = self.counters_by_doc_id.entry(id_key(id)).or_default();
        let mut deleted: Vec<String> = if cache.values.is_empty() {
            Vec::new()
        } else if requested.is_empty() {
            cache.values.names().map(str::to_owned).collect()
        } else {
            requested.to_vec()
        };
        for counter in counters {
            let (Some(name), Some(value)) = (
                counter.get("CounterName").and_then(Value::as_str),
                counter.get("TotalValue").and_then(Value::as_i64),
            ) else {
                continue;
            };
            cache.values.insert(name, Some(value));
            let key = name_key(name);
            deleted.retain(|d| name_key(d) != key);
        }
        for name in deleted {
            cache.values.remove(&name);
        }
        cache.got_all = got_all;
    }

    /// Port of `SetGotAllCountersForDocument`.
    fn set_got_all_counters_for_document(&mut self, id: &str) {
        self.counters_by_doc_id
            .entry(id_key(id))
            .or_default()
            .got_all = true;
    }

    /// Port of `RegisterMissingCounters(ids, countersToInclude)`: included counters the
    /// server didn't return are known not to exist.
    fn register_missing_counters_for_ids(&mut self, ids: &[String], counters: &[String]) {
        for counter in counters {
            for id in ids {
                let cache = self.counters_by_doc_id.entry(id_key(id)).or_default();
                if !cache.values.contains(counter) {
                    cache.values.insert(counter, None);
                }
            }
        }
    }

    /// Port of `BatchOperation.HandleCounters`: the new totals of a counters command, and
    /// the document's new change vector.
    pub(crate) fn handle_counters_batch_result(
        &mut self,
        batch_result: &Map<String, Value>,
    ) -> Result<()> {
        let doc_id = batch_result
            .get("Id")
            .and_then(Value::as_str)
            .ok_or_else(|| missing_field("Counters", "Id"))?;
        let counters = batch_result
            .get("CountersDetail")
            .and_then(Value::as_object)
            .ok_or_else(|| missing_field("Counters", "CountersDetail"))?
            .get("Counters")
            .and_then(Value::as_array)
            .ok_or_else(|| missing_field("Counters", "Counters"))?;
        if let Some(change_vector) = batch_result
            .get("DocumentChangeVector")
            .and_then(Value::as_str)
            && let Some(info) = self.info_by_id_mut(doc_id)
        {
            info.change_vector = Some(change_vector.to_owned());
        }
        let cache = self.counters_by_doc_id.entry(id_key(doc_id)).or_default();
        for counter in counters {
            if let (Some(name), Some(value)) = (
                counter.get("CounterName").and_then(Value::as_str),
                counter.get("TotalValue").and_then(Value::as_i64),
            ) {
                cache.values.insert(name, Some(value));
            }
        }
        Ok(())
    }
}

// --- session.counters_for(…) --------------------------------------------------------------

/// Counters of the document a [`SessionDocumentCounters`] couldn't be created for; its
/// methods report the error, as C#'s constructor throws it.
#[derive(Debug, Clone, Copy)]
enum InvalidTarget {
    BlankId,
    EntityNotInSession,
}

impl InvalidTarget {
    fn error(self) -> Error {
        match self {
            InvalidTarget::BlankId => {
                Error::invalid_argument("document id cannot be null or whitespace")
            }
            InvalidTarget::EntityNotInSession => Error::invalid_argument(
                "entity is not associated with the session, cannot add counter to it. Use documentId instead or track the entity in the session.",
            ),
        }
    }
}

impl DocumentSession {
    /// Port of `CountersFor(documentId)`: the counters of a document, read and changed
    /// through the session. Changes are sent with the next
    /// [`save_changes`](DocumentSession::save_changes); reads use the values the session
    /// already has when they are enough.
    ///
    /// ```no_run
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// let mut session = store.open_session()?;
    /// session.counters_for("posts/1").increment("likes", 1)?;
    /// session.save_changes().await?;
    /// // No request: save_changes returned the new total.
    /// let likes = session.counters_for("posts/1").get("likes").await?;
    /// # Ok(()) }
    /// ```
    pub fn counters_for(&mut self, document_id: impl Into<String>) -> SessionDocumentCounters<'_> {
        let document_id = document_id.into();
        let target = if document_id.trim().is_empty() {
            Err(InvalidTarget::BlankId)
        } else {
            Ok(document_id)
        };
        SessionDocumentCounters {
            session: &mut self.advanced,
            target,
        }
    }

    /// Port of `CountersFor(entity)`: the counters of a tracked entity's document. Its
    /// methods fail with [`Error::InvalidArgument`] when the session doesn't track `doc`.
    pub fn counters_for_entity<T>(&mut self, doc: &Doc<T>) -> SessionDocumentCounters<'_> {
        let target = self
            .advanced
            .documents_by_entity
            .get(&doc.key())
            .map(|info| info.id.clone())
            .ok_or(InvalidTarget::EntityNotInSession);
        SessionDocumentCounters {
            session: &mut self.advanced,
            target,
        }
    }
}

/// Port of `IAsyncSessionDocumentCounters` (`AsyncSessionDocumentCounters` and
/// `SessionCountersBase`): the counters of one document, from
/// [`DocumentSession::counters_for`] or [`DocumentSession::counters_for_entity`].
pub struct SessionDocumentCounters<'s> {
    session: &'s mut AdvancedSessionOperations,
    target: std::result::Result<String, InvalidTarget>,
}

impl fmt::Debug for SessionDocumentCounters<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionDocumentCounters")
            .field("document_id", &self.target.as_ref().ok())
            .finish_non_exhaustive()
    }
}

impl SessionDocumentCounters<'_> {
    fn target_id(&self) -> Result<String> {
        self.target.clone().map_err(InvalidTarget::error)
    }

    /// Port of `DocId`: the document whose counters these are (`None` for a blank id or an
    /// entity the session doesn't track).
    pub fn document_id(&self) -> Option<&str> {
        self.target.as_deref().ok()
    }

    /// Port of `Increment(counter, delta)`: adds `delta` to the counter (creating it) at the
    /// next `save_changes`; a negative delta decrements it. Increments of one document go
    /// in one command.
    ///
    /// Fails with [`Error::InvalidOperation`] when the document is deleted in the session,
    /// or when a delete of the same counter is already waiting.
    pub fn increment(&mut self, counter: &str, delta: i64) -> Result<()> {
        let doc_id = self.target_id()?;
        if counter.trim().is_empty() {
            return Err(Error::invalid_argument(
                "counter cannot be null or whitespace",
            ));
        }
        if self
            .session
            .info_by_id(&doc_id)
            .is_some_and(|info| info.deleted)
        {
            return Err(Error::invalid_operation(format!(
                "Can't increment counter {counter} of document {doc_id}, the document was already deleted in this session."
            )));
        }
        let operation = CounterOperation::increment(counter, delta);
        if let Some(command) = self.deferred_counters(&doc_id) {
            if command.has_delete(counter) {
                return Err(Error::invalid_operation(format!(
                    "Can't increment counter {counter} of document {doc_id}, there is a deferred command registered to delete a counter with the same name."
                )));
            }
            command.add_operation(operation);
        } else {
            let command = CountersBatchCommandData::new(doc_id, vec![operation])?;
            self.session
                .defer_command(DeferredCommand::Counters(command));
        }
        Ok(())
    }

    /// Port of `Delete(counter)`: deletes the counter at the next `save_changes`. Nothing
    /// happens when the document itself is deleted in the session.
    ///
    /// Fails with [`Error::InvalidOperation`] when an increment of the same counter is
    /// already waiting.
    pub fn delete(&mut self, counter: &str) -> Result<()> {
        let doc_id = self.target_id()?;
        if counter.trim().is_empty() {
            return Err(Error::invalid_argument(
                "counter cannot be null or whitespace",
            ));
        }
        if self.session.deferred_commands_dictionary.contains_key(&(
            doc_id.clone(),
            CommandType::Delete,
            None,
        )) {
            return Ok(());
        }
        if self
            .session
            .info_by_id(&doc_id)
            .is_some_and(|info| info.deleted)
        {
            return Ok(());
        }
        let operation = CounterOperation::delete(counter);
        if let Some(command) = self.deferred_counters(&doc_id) {
            if command.has_increment(counter) {
                return Err(Error::invalid_operation(format!(
                    "Can't delete counter {counter} of document {doc_id}, there is a deferred command registered to increment a counter with the same name."
                )));
            }
            command.add_operation(operation);
        } else {
            let command = CountersBatchCommandData::new(doc_id.clone(), vec![operation])?;
            self.session
                .defer_command(DeferredCommand::Counters(command));
        }
        if let Some(cache) = self.session.counters_by_doc_id.get_mut(&id_key(&doc_id)) {
            cache.values.remove(counter);
        }
        Ok(())
    }

    /// The deferred counters command of the document (C#'s `DeferredCommandsDictionary`
    /// entry `(id, Counters, null)`).
    fn deferred_counters(&mut self, doc_id: &str) -> Option<&mut CountersBatchCommandData> {
        let index = *self.session.deferred_commands_dictionary.get(&(
            doc_id.to_owned(),
            CommandType::Counters,
            None,
        ))?;
        match self.session.deferred_commands.get_mut(index)? {
            DeferredCommand::Counters(command) => Some(command),
            _ => None,
        }
    }

    /// Port of `GetAsync(counter)`: the counter's value (`None` if it doesn't exist).
    ///
    /// Answered from the session when it knows the value, when it has every counter of the
    /// document, or when the tracked document's `@counters` metadata doesn't list it;
    /// otherwise one request.
    pub async fn get(&mut self, counter: &str) -> Result<Option<i64>> {
        let doc_id = self.target_id()?;
        let key = id_key(&doc_id);
        let existing = self.session.counters_by_doc_id.get(&key).cloned();
        if let Some(value) = existing
            .as_ref()
            .and_then(|cache| cache.values.get(counter))
        {
            return Ok(value);
        }
        let mut cache = existing.unwrap_or_default();
        let ask_server = match self.session.info_by_id(&doc_id) {
            None => !cache.got_all,
            Some(info) => metadata_counters(&info.metadata)
                .is_some_and(|names| contains_name(&names, counter)),
        };
        let mut value = None;
        if ask_server {
            // We either don't have the document in the session and don't have every counter,
            // or its metadata lists the counter.
            let details = self
                .fetch(GetCounterValuesCommand::new(
                    doc_id.clone(),
                    vec![counter.to_owned()],
                    false,
                ))
                .await?;
            value = details
                .counters
                .into_iter()
                .next()
                .flatten()
                .map(|detail| detail.total_value);
        }
        cache.values.insert(counter, value);
        if !self.session.no_tracking {
            self.session.counters_by_doc_id.insert(key, cache);
        }
        Ok(value)
    }

    /// Port of `GetAsync(counters)`: the values of several counters, by name. Counters that
    /// don't exist are `None` when the session knows it, and left out when the server was
    /// asked.
    pub async fn get_many<I, S>(&mut self, counters: I) -> Result<HashMap<String, Option<i64>>>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let doc_id = self.target_id()?;
        let counters: Vec<String> = counters.into_iter().map(Into::into).collect();
        let key = id_key(&doc_id);
        let mut cache = self
            .session
            .counters_by_doc_id
            .get(&key)
            .cloned()
            .unwrap_or_default();
        let (tracked, in_metadata) = match self.session.info_by_id(&doc_id) {
            Some(info) => (true, metadata_counters(&info.metadata)),
            None => (false, None),
        };
        let mut result = HashMap::new();
        let mut ask_server = false;
        for counter in &counters {
            let value = cache.values.get(counter);
            let not_in_metadata = tracked
                && in_metadata
                    .as_ref()
                    .is_some_and(|names| !contains_name(names, counter));
            if value.is_some() || not_in_metadata || cache.got_all {
                // We either have the value, or the metadata doesn't list the counter, or we
                // have every counter.
                result.insert(counter.clone(), value.flatten());
                continue;
            }
            ask_server = true;
            break;
        }
        if ask_server {
            result.clear();
            let details = self
                .fetch(GetCounterValuesCommand::new(doc_id, counters, false))
                .await?;
            for detail in details.counters.into_iter().flatten() {
                let Some(name) = detail.counter_name else {
                    continue;
                };
                cache.values.insert(&name, Some(detail.total_value));
                result.insert(name, Some(detail.total_value));
            }
        }
        if !self.session.no_tracking {
            self.session.counters_by_doc_id.insert(key, cache);
        }
        Ok(result)
    }

    /// Port of `GetAllAsync()`: every counter of the document, by name. Counters the
    /// session knows don't exist (from includes) are listed as `None`, as in C#.
    ///
    /// Answered from the session when it already has every counter, or every counter the
    /// tracked document's `@counters` metadata lists; otherwise one request.
    pub async fn get_all(&mut self) -> Result<HashMap<String, Option<i64>>> {
        let doc_id = self.target_id()?;
        let key = id_key(&doc_id);
        let mut cache = self
            .session
            .counters_by_doc_id
            .get(&key)
            .cloned()
            .unwrap_or_default();
        let mut missing_counters = !cache.got_all;
        if let Some(info) = self.session.info_by_id(&doc_id) {
            match metadata_counters(&info.metadata) {
                None => missing_counters = false,
                Some(names) if cache.values.len() >= names.len() => {
                    missing_counters = names.iter().any(|name| !cache.values.contains(name));
                }
                Some(_) => {}
            }
        }
        if missing_counters {
            // We either don't have the document in the session and don't have every counter,
            // or the cache lacks counters its metadata lists.
            let details = self
                .fetch(GetCounterValuesCommand::new(doc_id, Vec::new(), false))
                .await?;
            cache.values.clear();
            for detail in details.counters.into_iter().flatten() {
                if let Some(name) = detail.counter_name {
                    cache.values.insert(&name, Some(detail.total_value));
                }
            }
        }
        cache.got_all = true;
        let values = cache.values.to_map();
        if !self.session.no_tracking {
            self.session.counters_by_doc_id.insert(key, cache);
        }
        Ok(values)
    }

    /// Sends a counters read for the session (counted as one of its requests).
    async fn fetch(&mut self, mut command: GetCounterValuesCommand) -> Result<CountersDetail> {
        self.session.increment_request_count()?;
        let executor = Arc::clone(&self.session.request_executor);
        executor
            .execute(&mut command, Some(&self.session.session_info))
            .await?;
        Ok(command.into_result().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session() -> DocumentSession {
        let store = crate::DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .expect("store");
        store.open_session().expect("session")
    }

    fn assert_send<T: Send>(_: &T) {}

    #[test]
    fn counter_values_ignore_case_and_keep_the_first_name() {
        let mut values = CounterValues::default();
        values.insert("Likes", Some(1));
        values.insert("likes", Some(2));
        assert_eq!(values.get("LIKES"), Some(Some(2)));
        assert_eq!(values.names().collect::<Vec<_>>(), ["Likes"]);
        values.insert("missing", None);
        assert_eq!(values.get("Missing"), Some(None));
        assert_eq!(values.get("other"), None);
        values.remove("LIKES");
        assert!(!values.contains("likes"));
        assert_eq!(values.len(), 1);
    }

    #[test]
    fn increments_and_deletes_merge_into_one_command_per_document() {
        let mut session = session();
        session
            .counters_for("users/1")
            .increment("likes", 1)
            .unwrap();
        session
            .counters_for("users/1")
            .increment("views", 2)
            .unwrap();
        session.counters_for("users/2").delete("likes").unwrap();
        assert_eq!(session.advanced().deferred_commands_count(), 2);

        let error = session.counters_for("users/1").delete("likes").unwrap_err();
        assert!(
            error
                .to_string()
                .contains("there is a deferred command registered to increment"),
            "{error}"
        );
        let error = session
            .counters_for("users/2")
            .increment("likes", 1)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("there is a deferred command registered to delete"),
            "{error}"
        );
        assert!(matches!(
            session.counters_for(" ").increment("likes", 1),
            Err(Error::InvalidArgument { .. })
        ));
        assert!(matches!(
            session.counters_for("users/1").increment(" ", 1),
            Err(Error::InvalidArgument { .. })
        ));
        let json = session.advanced.deferred_commands[0]
            .command()
            .to_json(&session.advanced.conventions)
            .unwrap();
        assert_eq!(
            json.get(),
            r#"{"Id":"users/1","Counters":{"DocumentId":"users/1","Operations":[{"Type":"Increment","CounterName":"likes","Delta":1},{"Type":"Increment","CounterName":"views","Delta":2}]},"Type":"Counters"}"#
        );
    }

    #[test]
    fn deferred_counters_commands_are_merged_too() {
        let mut session = session();
        session.advanced().defer(
            CountersBatchCommandData::new("users/1", vec![CounterOperation::delete("likes")])
                .unwrap(),
        );
        assert!(
            session
                .counters_for("users/1")
                .increment("likes", 1)
                .is_err()
        );
        session.counters_for("users/1").delete("views").unwrap();
        assert_eq!(session.advanced().deferred_commands_count(), 1);
    }

    #[test]
    fn deleting_a_counter_of_a_deleted_document_does_nothing() {
        let mut session = session();
        session.delete_by_id("users/1").unwrap();
        session.counters_for("users/1").delete("likes").unwrap();
        assert_eq!(session.advanced().deferred_commands_count(), 1);
    }

    #[test]
    fn untracked_entities_have_no_counters() {
        let mut session = session();
        let doc = Doc::new(json!({}), None);
        let mut counters = session.counters_for_entity(&doc);
        assert!(counters.document_id().is_none());
        assert!(matches!(
            counters.increment("likes", 1),
            Err(Error::InvalidArgument { .. })
        ));
    }

    #[test]
    fn load_includes_fill_the_cache() {
        let mut session = session();
        let advanced = session.advanced();
        let includes = json!({
            "users/1": [
                {"DocumentId": "users/1", "CounterName": "Likes", "TotalValue": 10},
                null
            ]
        });
        advanced
            .register_counters(
                Some(&includes),
                &["users/1".to_owned()],
                &["likes".to_owned(), "dislikes".to_owned()],
                false,
            )
            .unwrap();
        let cache = &advanced.counters_by_doc_id["users/1"];
        assert!(!cache.got_all);
        assert_eq!(cache.values.get("likes"), Some(Some(10)));
        assert_eq!(cache.values.get("dislikes"), Some(None));

        // All counters, none returned: the document has none.
        advanced
            .register_counters(None, &["users/2".to_owned()], &[], true)
            .unwrap();
        assert!(advanced.counters_by_doc_id["users/2"].got_all);
        assert!(advanced.counters_by_doc_id["users/2"].values.is_empty());

        // All counters: those the server no longer returns are dropped.
        let includes = json!({
            "users/1": [{"DocumentId": "users/1", "CounterName": "views", "TotalValue": 3}]
        });
        advanced
            .register_counters(Some(&includes), &["users/1".to_owned()], &[], true)
            .unwrap();
        let cache = &advanced.counters_by_doc_id["users/1"];
        assert!(cache.got_all);
        assert_eq!(
            cache.values.to_map(),
            HashMap::from([("views".to_owned(), Some(3))])
        );
    }

    #[test]
    fn query_includes_fill_the_cache() {
        let mut session = session();
        let advanced = session.advanced();
        let includes = json!({
            "users/1": [{"CounterName": "likes", "TotalValue": 1}],
            "users/2": []
        });
        let requested = HashMap::from([
            ("users/1".to_owned(), Vec::new()),
            ("users/2".to_owned(), vec!["likes".to_owned()]),
        ]);
        advanced
            .register_counters_by_source(Some(&includes), &requested)
            .unwrap();
        assert!(advanced.counters_by_doc_id["users/1"].got_all);
        assert_eq!(
            advanced.counters_by_doc_id["users/2"].values.get("likes"),
            Some(None)
        );

        advanced
            .register_counters_by_source(None, &HashMap::from([("users/3".to_owned(), Vec::new())]))
            .unwrap();
        assert!(advanced.counters_by_doc_id["users/3"].got_all);
    }

    #[test]
    fn batch_results_update_the_cache() {
        let mut session = session();
        let advanced = session.advanced();
        let result = json!({
            "Type": "Counters",
            "Id": "users/1",
            "CountersDetail": {"Counters": [{"CounterName": "likes", "TotalValue": 150}]},
            "DocumentChangeVector": "A:2-x"
        });
        advanced
            .handle_counters_batch_result(result.as_object().unwrap())
            .unwrap();
        assert_eq!(
            advanced.counters_by_doc_id["users/1"].values.get("likes"),
            Some(Some(150))
        );
        let error = advanced
            .handle_counters_batch_result(json!({"Id": "users/1"}).as_object().unwrap())
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Field 'CountersDetail' is missing"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn reads_answered_by_the_cache_send_nothing() {
        let mut session = session();
        session.advanced().counters_by_doc_id.insert(
            "users/1".to_owned(),
            CountersCache {
                got_all: true,
                values: {
                    let mut values = CounterValues::default();
                    values.insert("likes", Some(5));
                    values
                },
            },
        );
        let mut counters = session.counters_for("users/1");
        assert_eq!(counters.get("likes").await.unwrap(), Some(5));
        // Every counter is known: a missing one doesn't exist.
        assert_eq!(counters.get("votes").await.unwrap(), None);
        let many = counters.get_many(["likes", "votes"]).await.unwrap();
        assert_eq!(many["likes"], Some(5));
        let all = counters.get_all().await.unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(session.advanced().number_of_requests(), 0);
        let mut counters = session.counters_for("users/1");
        assert_send(&counters.get("likes"));
    }
}
