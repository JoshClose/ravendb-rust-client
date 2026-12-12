//! Port of `Raven.Client/Documents/Operations/Backups/PeriodicBackupConfiguration.cs`.
//!
//! C#'s base class `BackupConfiguration` becomes the flattened
//! [`configuration`](PeriodicBackupConfiguration::configuration) field, which the struct
//! dereferences to. Not ported: `ToJson`/`ToAuditJson` (server forms) and the `IDatabaseTask`
//! members the server uses (`GetTaskKey`, `IsResourceIntensive`, …).

use super::{BackupConfiguration, RetentionPolicy};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::ops::{Deref, DerefMut};

/// Port of `PeriodicBackupConfiguration`: a backup task that runs on a schedule (cron
/// expressions), stored in the database record and sent with
/// [`UpdatePeriodicBackupOperation`](super::UpdatePeriodicBackupOperation).
///
/// ```
/// use ravendb_client::documents::operations::backups::{
///     BackupConfiguration, BackupType, PeriodicBackupConfiguration,
/// };
///
/// let mut task = PeriodicBackupConfiguration::new(
///     "nightly",
///     BackupConfiguration::local(BackupType::Backup, "/var/backups/northwind"),
/// );
/// task.full_backup_frequency = Some("0 2 * * *".into());
/// task.incremental_backup_frequency = Some("*/30 * * * *".into());
/// assert!(task.has_backup()); // dereferences to the BackupConfiguration
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PeriodicBackupConfiguration {
    /// Port of `Name`: the task's name (the server picks one when `None`).
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `TaskId`: 0 for a new task; set it to update an existing one.
    #[serde(default)]
    pub task_id: i64,
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `MentorNode`: the node that should run the task.
    #[serde(default)]
    pub mentor_node: Option<String>,
    /// Port of `PinToMentorNode`: never move the task to another node.
    #[serde(default)]
    pub pin_to_mentor_node: bool,
    /// Port of `RetentionPolicy`.
    #[serde(default)]
    pub retention_policy: Option<RetentionPolicy>,
    /// Port of `CreatedAt`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub created_at: Option<DateTime<Utc>>,
    /// Port of `FullBackupFrequency`: a cron expression.
    #[serde(default)]
    pub full_backup_frequency: Option<String>,
    /// Port of `IncrementalBackupFrequency`: a cron expression; `None` disables incremental
    /// backups.
    #[serde(default)]
    pub incremental_backup_frequency: Option<String>,
    /// The properties of the base class, `BackupConfiguration`.
    #[serde(flatten)]
    pub configuration: BackupConfiguration,
}

impl PeriodicBackupConfiguration {
    /// A task named `name` backing up as `configuration` says (set the frequencies before
    /// sending it).
    pub fn new(name: impl Into<String>, configuration: BackupConfiguration) -> Self {
        Self {
            name: Some(name.into()),
            configuration,
            ..Self::default()
        }
    }

    /// Port of `GetDefaultTaskName`: `"Backup to Local, Amazon S3"`, or
    /// `"Snapshot w/o destinations"`.
    pub fn default_task_name(&self) -> String {
        let destinations = self.full_backup_destinations();
        if destinations.is_empty() {
            format!("{} w/o destinations", self.backup_type)
        } else {
            format!("{} to {}", self.backup_type, destinations.join(", "))
        }
    }

    /// Port of `HasBackupFrequencyChanged`.
    pub fn has_backup_frequency_changed(
        &self,
        other: Option<&PeriodicBackupConfiguration>,
    ) -> bool {
        match other {
            None => true,
            Some(other) => {
                other.full_backup_frequency != self.full_backup_frequency
                    || other.incremental_backup_frequency != self.incremental_backup_frequency
            }
        }
    }

    /// Port of the `ValidateDestinations` override: a disabled task needs no destination.
    pub fn validate_destinations(&self) -> Result<(), String> {
        if self.has_backup() || self.disabled {
            Ok(())
        } else {
            Err("The backup configuration is enabled without target any destinations".to_owned())
        }
    }
}

impl Deref for PeriodicBackupConfiguration {
    type Target = BackupConfiguration;

    fn deref(&self) -> &BackupConfiguration {
        &self.configuration
    }
}

impl DerefMut for PeriodicBackupConfiguration {
    fn deref_mut(&mut self) -> &mut BackupConfiguration {
        &mut self.configuration
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::backups::{BackupType, S3Settings};

    #[test]
    fn helpers_follow_csharp() {
        let mut task = PeriodicBackupConfiguration::default();
        assert_eq!(task.default_task_name(), "Backup w/o destinations");
        assert_eq!(
            task.validate_destinations().unwrap_err(),
            "The backup configuration is enabled without target any destinations"
        );
        task.disabled = true;
        assert!(task.validate_destinations().is_ok());

        task.backup_type = BackupType::Snapshot;
        task.local_settings = Some(crate::documents::operations::backups::LocalSettings::new(
            "/b",
        ));
        task.s3_settings = Some(S3Settings::default());
        assert_eq!(task.default_task_name(), "Snapshot to Local, Amazon S3");

        let mut other = task.clone();
        assert!(!task.has_backup_frequency_changed(Some(&other)));
        other.full_backup_frequency = Some("* * * * *".into());
        assert!(task.has_backup_frequency_changed(Some(&other)));
        assert!(task.has_backup_frequency_changed(None));
    }

    #[test]
    fn reads_the_servers_form() {
        // The server writes C#'s ToJson order; reading doesn't depend on it.
        let json = r#"{"BackupType":"Backup","BackupUploadMode":"Default","SnapshotSettings":null,"BackupEncryptionSettings":null,"MaxReadOpsPerSecond":null,"LocalSettings":{"Disabled":false,"GetBackupConfigurationScript":null,"FolderPath":"/tmp/b","ShardNumber":null},"S3Settings":null,"GlacierSettings":null,"AzureSettings":null,"GoogleCloudSettings":null,"FtpSettings":null,"Name":"n","TaskId":3,"Disabled":false,"MentorNode":null,"PinToMentorNode":false,"FullBackupFrequency":"0 2 * * *","IncrementalBackupFrequency":null,"RetentionPolicy":{"Disabled":false,"MinimumBackupAgeToKeep":"1.00:00:00"},"CreatedAt":"2026-12-11T10:15:30.1234567Z","Future":1}"#;
        let task: PeriodicBackupConfiguration = serde_json::from_str(json).unwrap();
        assert_eq!(task.task_id, 3);
        assert_eq!(
            task.local_settings.as_ref().unwrap().folder_path.as_deref(),
            Some("/tmp/b")
        );
        assert_eq!(
            task.retention_policy
                .as_ref()
                .unwrap()
                .minimum_backup_age_to_keep,
            Some(std::time::Duration::from_secs(86_400))
        );
        assert!(task.created_at.is_some());
    }
}
