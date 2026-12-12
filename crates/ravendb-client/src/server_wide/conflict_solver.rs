//! Port of `Raven.Client/ServerWide/ConflictSolver.cs` (with `ScriptResolver`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// How the database resolves replication conflicts (C#'s `ConflictSolver`): a script per
/// collection, or the latest version.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ConflictSolver {
    /// Port of `ResolveByCollection`: a resolution script per collection.
    #[serde(default)]
    pub resolve_by_collection: Option<HashMap<String, ScriptResolver>>,
    /// Port of `ResolveToLatest`: resolve the remaining conflicts to the most recent version.
    #[serde(default)]
    pub resolve_to_latest: bool,
}

impl ConflictSolver {
    /// A solver with no scripts that doesn't resolve to the latest version.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `ConflictResolutionChanged`.
    pub fn conflict_resolution_changed(&self, other: Option<&ConflictSolver>) -> bool {
        let Some(other) = other else {
            return true;
        };
        if self.resolve_to_latest != other.resolve_to_latest {
            return true;
        }
        match (&self.resolve_by_collection, &other.resolve_by_collection) {
            (None, None) => false,
            (Some(mine), Some(theirs)) => mine != theirs,
            _ => true,
        }
    }

    /// Port of `IsEmpty`: as in C#, a solver without a script map isn't empty.
    pub fn is_empty(&self) -> bool {
        self.resolve_by_collection
            .as_ref()
            .is_some_and(HashMap::is_empty)
            && !self.resolve_to_latest
    }
}

/// Port of `ScriptResolver`: a conflict resolution script.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ScriptResolver {
    /// Port of `Script`: JavaScript that returns the resolved document from `docs`.
    #[serde(default)]
    pub script: Option<String>,
    /// Port of `LastModifiedTime`: when the script was created (C# sets it to the current
    /// time).
    #[serde(with = "crate::serde::date_time")]
    pub(crate) last_modified_time: DateTime<Utc>,
}

impl ScriptResolver {
    /// A resolver for `script`, modified now.
    pub fn new(script: impl Into<String>) -> Self {
        Self {
            script: Some(script.into()),
            last_modified_time: crate::serde::utc_now(),
        }
    }

    /// Port of `LastModifiedTime`.
    pub fn last_modified_time(&self) -> DateTime<Utc> {
        self.last_modified_time
    }
}

impl Default for ScriptResolver {
    fn default() -> Self {
        Self {
            script: None,
            last_modified_time: crate::serde::utc_now(),
        }
    }
}

/// C#'s `Equals`: scripts compare case-insensitively.
impl PartialEq for ScriptResolver {
    fn eq(&self, other: &Self) -> bool {
        let lower = |script: &Option<String>| script.as_deref().map(str::to_lowercase);
        lower(&self.script) == lower(&other.script)
            && self.last_modified_time == other.last_modified_time
    }
}

impl Eq for ScriptResolver {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_like_csharp() {
        let mut solver = ConflictSolver::new();
        assert!(!solver.is_empty());
        solver.resolve_by_collection = Some(HashMap::new());
        assert!(solver.is_empty());
        assert!(solver.conflict_resolution_changed(None));

        let resolver = ScriptResolver::new("return docs[0];");
        let mut upper = resolver.clone();
        upper.script = Some("RETURN DOCS[0];".into());
        assert_eq!(resolver, upper);

        let mut other = solver.clone();
        assert!(!solver.conflict_resolution_changed(Some(&other)));
        other
            .resolve_by_collection
            .as_mut()
            .unwrap()
            .insert("Users".into(), resolver);
        assert!(solver.conflict_resolution_changed(Some(&other)));
        other.resolve_by_collection = None;
        assert!(solver.conflict_resolution_changed(Some(&other)));
    }

    #[test]
    fn reads_the_server_format() {
        let solver: ConflictSolver = serde_json::from_str(
            r#"{"ResolveByCollection":{"Users":{"Script":"x","LastModifiedTime":"2024-01-02T03:04:05.1234567Z"}},"ResolveToLatest":true}"#,
        )
        .unwrap();
        let resolver = &solver.resolve_by_collection.as_ref().unwrap()["Users"];
        assert_eq!(resolver.script.as_deref(), Some("x"));
        assert_eq!(
            crate::serde::format_date_time(&resolver.last_modified_time()),
            "2024-01-02T03:04:05.1234567Z"
        );
    }
}
