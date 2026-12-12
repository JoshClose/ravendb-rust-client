//! Port of `Raven.Client/Documents/Operations/Backups/BackupConfiguration.cs`.
//!
//! Not ported: `ToJson` and `ToAuditJson` (the server's forms; the commands send the default
//! serializer's form, which `Serialize` writes).

use super::settings::BackupSettings;
use super::{
    AzureSettings, BackupEncryptionSettings, BackupType, BackupUploadMode, FtpSettings,
    GlacierSettings, GoogleCloudSettings, LocalSettings, S3Settings, SnapshotSettings,
};
use serde::{Deserialize, Serialize};

/// Port of `BackupConfiguration`: what a backup contains and where it goes. A one-time
/// backup ([`BackupOperation`](super::BackupOperation)) takes one directly; a periodic backup
/// task ([`PeriodicBackupConfiguration`](super::PeriodicBackupConfiguration)) adds a schedule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct BackupConfiguration {
    /// Port of `BackupType`.
    #[serde(default)]
    pub backup_type: BackupType,
    /// Port of `BackupUploadMode`.
    #[serde(default)]
    pub backup_upload_mode: BackupUploadMode,
    /// Port of `SnapshotSettings`, for [`BackupType::Snapshot`].
    #[serde(default)]
    pub snapshot_settings: Option<SnapshotSettings>,
    /// Port of `BackupEncryptionSettings`.
    #[serde(default)]
    pub backup_encryption_settings: Option<BackupEncryptionSettings>,
    /// Port of `MaxReadOpsPerSecond`: throttles the backup's reads.
    #[serde(default)]
    pub max_read_ops_per_second: Option<i32>,
    /// Port of `LocalSettings`.
    #[serde(default)]
    pub local_settings: Option<LocalSettings>,
    /// Port of `S3Settings`.
    #[serde(default)]
    pub s3_settings: Option<S3Settings>,
    /// Port of `GlacierSettings`.
    #[serde(default)]
    pub glacier_settings: Option<GlacierSettings>,
    /// Port of `AzureSettings`.
    #[serde(default)]
    pub azure_settings: Option<AzureSettings>,
    /// Port of `FtpSettings`.
    #[serde(default)]
    pub ftp_settings: Option<FtpSettings>,
    /// Port of `GoogleCloudSettings`.
    #[serde(default)]
    pub google_cloud_settings: Option<GoogleCloudSettings>,
}

/// Port of the internal `CanBackupUsing`: the destination is set, enabled and configured.
fn can_backup_using<S: BackupSettings>(settings: &Option<S>) -> bool {
    settings
        .as_ref()
        .is_some_and(|s| !s.is_disabled() && s.has_settings())
}

/// Port of `AddBackupDestination`: the destination is set and enabled.
fn is_enabled<S: BackupSettings>(settings: &Option<S>) -> bool {
    settings.as_ref().is_some_and(|s| !s.is_disabled())
}

impl BackupConfiguration {
    /// A backup of `backup_type` to a folder on the server.
    pub fn local(backup_type: BackupType, folder_path: impl Into<String>) -> Self {
        Self {
            backup_type,
            local_settings: Some(LocalSettings::new(folder_path)),
            ..Self::default()
        }
    }

    /// Port of the internal `HasBackup`: at least one destination can be used.
    pub fn has_backup(&self) -> bool {
        can_backup_using(&self.local_settings) || self.has_cloud_backup()
    }

    /// Port of the internal `HasCloudBackup`: at least one remote destination (S3, Glacier,
    /// Azure, Google Cloud or FTP) can be used.
    pub fn has_cloud_backup(&self) -> bool {
        can_backup_using(&self.s3_settings)
            || can_backup_using(&self.glacier_settings)
            || can_backup_using(&self.azure_settings)
            || can_backup_using(&self.google_cloud_settings)
            || can_backup_using(&self.ftp_settings)
    }

    /// Port of `ValidateDestinations`: fails with C#'s message when no destination can be
    /// used.
    pub fn validate_destinations(&self) -> Result<(), String> {
        if self.has_backup() {
            Ok(())
        } else {
            Err("The backup configuration target no destinations".to_owned())
        }
    }

    /// Port of the internal `GetDestinations`: the enabled destinations (`Local`,
    /// `AmazonS3`, `AmazonGlacier`, `Azure`, `GoogleCloud`, `FTP`).
    pub fn destinations(&self) -> Vec<&'static str> {
        self.backup_destinations()
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    /// Port of the internal `GetFullBackupDestinations`: the enabled destinations with their
    /// display names (`Local`, `Amazon S3`, `Amazon Glacier`, `Azure`, `Google Cloud`, `FTP`),
    /// as the Studio and the default task name use them.
    pub fn full_backup_destinations(&self) -> Vec<&'static str> {
        self.backup_destinations()
            .into_iter()
            .map(|(_, description)| description)
            .collect()
    }

    /// Port of `GetBackupDestinations`: (name, description) of each enabled destination.
    fn backup_destinations(&self) -> Vec<(&'static str, &'static str)> {
        let candidates = [
            (is_enabled(&self.local_settings), "Local", "Local"),
            (is_enabled(&self.s3_settings), "AmazonS3", "Amazon S3"),
            (
                is_enabled(&self.glacier_settings),
                "AmazonGlacier",
                "Amazon Glacier",
            ),
            (is_enabled(&self.azure_settings), "Azure", "Azure"),
            (
                is_enabled(&self.google_cloud_settings),
                "GoogleCloud",
                "Google Cloud",
            ),
            (is_enabled(&self.ftp_settings), "FTP", "FTP"),
        ];
        candidates
            .into_iter()
            .filter(|(enabled, _, _)| *enabled)
            .map(|(_, name, description)| (name, description))
            .collect()
    }
}

#[cfg(test)]
// Tests set fields one by one, as callers outside the crate must (`#[non_exhaustive]`).
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    #[test]
    fn destinations_follow_csharp() {
        let mut configuration = BackupConfiguration::default();
        assert!(!configuration.has_backup());
        assert_eq!(
            configuration.validate_destinations().unwrap_err(),
            "The backup configuration target no destinations"
        );

        configuration.local_settings = Some(LocalSettings::new("/tmp/backups"));
        assert!(configuration.has_backup());
        assert!(!configuration.has_cloud_backup());

        let mut s3 = S3Settings::default();
        s3.bucket_name = Some("bucket".into());
        configuration.s3_settings = Some(s3);
        // Configured but empty: listed as a destination, but can't be used.
        configuration.ftp_settings = Some(FtpSettings::default());
        assert!(configuration.has_cloud_backup());
        assert_eq!(configuration.destinations(), ["Local", "AmazonS3", "FTP"]);
        assert_eq!(
            configuration.full_backup_destinations(),
            ["Local", "Amazon S3", "FTP"]
        );

        configuration.s3_settings.as_mut().unwrap().disabled = true;
        configuration.local_settings.as_mut().unwrap().disabled = true;
        assert!(!configuration.has_backup());
        assert_eq!(configuration.destinations(), ["FTP"]);
    }
}
