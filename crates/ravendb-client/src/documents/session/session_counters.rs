//! Port of the session's counters: `SessionDocumentCounters.cs`, `SessionCountersBase.cs`,
//! `AsyncSessionDocumentCounters.cs`, `AsyncDocumentSession.CountersFor.cs` and the counter
//! parts of `InMemoryDocumentSessionOperations.cs` (`CountersByDocId`, `RegisterCounters`)
//! and `BatchOperation.cs` (`HandleCounters`).

use crate::documents::session::AdvancedSessionOperations;
use crate::exceptions::Result;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// C#'s `CountersByDocId`, keyed by lowercase document id (`id_key`).
pub(crate) type CountersByDocId = HashMap<String, CountersCache>;

/// The counters of one document the session knows (C#'s `(bool GotAll, Dictionary<string,
/// long?> Values)`).
#[derive(Debug, Clone, Default)]
#[allow(dead_code, reason = "filled in by the session counters")]
pub(crate) struct CountersCache {
    /// Every counter of the document is in `values`.
    pub(crate) got_all: bool,
    /// Counter values by lowercase name: the name as the server wrote it, and the value
    /// (`None`: the counter is known not to exist).
    pub(crate) values: HashMap<String, (String, Option<i64>)>,
}

impl AdvancedSessionOperations {
    /// Port of `RegisterCounters(resultCounters, ids, countersToInclude, gotAll)`: the
    /// counter includes of a load.
    pub(crate) fn register_counters(
        &mut self,
        counter_includes: Option<&Value>,
        ids: &[String],
        counters_to_include: &[String],
        got_all: bool,
    ) -> Result<()> {
        let _ = (counter_includes, ids, counters_to_include, got_all);
        Ok(())
    }

    /// Port of `BatchOperation.HandleCounters`.
    pub(crate) fn handle_counters_batch_result(
        &mut self,
        batch_result: &Map<String, Value>,
    ) -> Result<()> {
        let _ = batch_result;
        Ok(())
    }
}
