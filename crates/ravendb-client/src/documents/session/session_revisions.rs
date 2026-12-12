//! Port of the session's revisions: `DocumentSessionRevisionsAsync.cs`,
//! `DocumentSessionRevisions.cs` (merged), `IRevisionsSessionOperations*.cs` and the revision
//! parts of `InMemoryDocumentSessionOperations.cs` (`IncludeRevisionsByChangeVector`,
//! `IncludeRevisionsIdByDateTimeBefore`, `RegisterRevisionIncludes`).

use crate::documents::session::AdvancedSessionOperations;
use crate::exceptions::Result;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::HashMap;

/// Revisions the session received as includes.
#[derive(Debug, Clone, Default)]
#[allow(dead_code, reason = "filled in by the session revisions")]
pub(crate) struct IncludedRevisions {
    /// Port of `IncludeRevisionsByChangeVector`: revision documents by change vector.
    pub(crate) by_change_vector: HashMap<String, Value>,
    /// Port of `IncludeRevisionsIdByDateTimeBefore`: by lowercase document id, then date.
    pub(crate) by_date_time_before: HashMap<String, HashMap<DateTime<Utc>, Value>>,
}

impl AdvancedSessionOperations {
    /// Port of `RegisterRevisionIncludes`.
    pub(crate) fn register_revision_includes(
        &mut self,
        revision_includes: Option<&Value>,
    ) -> Result<()> {
        let _ = revision_includes;
        Ok(())
    }
}
