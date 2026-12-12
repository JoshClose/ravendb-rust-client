//! Port of `Raven.Client/Documents/Operations/Backups/RetentionPolicy.cs`.

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Port of `RetentionPolicy`: how long a periodic backup task keeps its backups.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RetentionPolicy {
    /// Port of `Disabled`: keep every backup.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `MinimumBackupAgeToKeep`: backups older than this are deleted (with the
    /// incremental backups that depend on them).
    #[serde(default, with = "crate::serde::time_span::option")]
    pub minimum_backup_age_to_keep: Option<Duration>,
}

impl RetentionPolicy {
    /// A policy deleting backups older than `minimum_backup_age_to_keep`.
    pub fn new(minimum_backup_age_to_keep: Duration) -> Self {
        Self {
            disabled: false,
            minimum_backup_age_to_keep: Some(minimum_backup_age_to_keep),
        }
    }
}
