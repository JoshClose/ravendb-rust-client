//! Port of `Raven.Client/Documents/Operations/Backups/RestoreBackupConfiguration.cs`: what
//! [`RestoreBackupOperation`](crate::server_wide::operations::RestoreBackupOperation)
//! restores, and from where.
//!
//! C#'s abstract `RestoreBackupConfigurationBase` is [`RestoreBackupConfigurationBase`] (the
//! common properties), flattened into each source's struct, which dereferences to it; the
//! operation takes any of them through [`RestoreConfiguration`]. Fields serialize as C#'s
//! default serializer writes them (what the command sends): the source's own properties, the
//! restore `Type`, then the common properties. Encryption keys and the sources' secrets never
//! appear in `Debug` output. Not ported: `ToJson` (C#'s throws for the cloud sources),
//! `ToAuditJson` and `Clone` (Rust's `Clone` does it).

use super::sharding::ShardedRestoreSettings;
use super::{AzureSettings, BackupEncryptionSettings, GoogleCloudSettings, S3Settings};
use crate::util::macros::{debug_with_secrets, server_enum};
use serde::{Deserialize, Serialize};
use std::ops::{Deref, DerefMut};

server_enum! {
    /// Port of `RestoreType`: where the backup to restore is.
    pub enum RestoreType {
        /// `Local`: a folder on the server.
        Local,
        /// `S3`.
        S3,
        /// `Azure`.
        Azure,
        /// `GoogleCloud`.
        GoogleCloud,
    }
}

/// Port of `RestoreBackupConfigurationBase`: the properties every restore source has.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RestoreBackupConfigurationBase {
    /// Port of `DatabaseName`: the database to create (it must not exist).
    #[serde(default)]
    pub database_name: Option<String>,
    /// Port of `LastFileNameToRestore`: restore up to this backup file (the last one when
    /// `None`).
    #[serde(default)]
    pub last_file_name_to_restore: Option<String>,
    /// Port of `DataDirectory`: where the restored database's files go.
    #[serde(default)]
    pub data_directory: Option<String>,
    /// Port of `EncryptionKey`: the key of the restored database, to make it encrypted.
    #[serde(default)]
    pub encryption_key: Option<String>,
    /// Port of `DisableOngoingTasks`: restore the ongoing tasks disabled.
    #[serde(default)]
    pub disable_ongoing_tasks: bool,
    /// Port of `SkipIndexes`.
    #[serde(default)]
    pub skip_indexes: bool,
    /// Port of `ShardRestoreSettings`, for a sharded database.
    #[serde(default)]
    pub shard_restore_settings: Option<ShardedRestoreSettings>,
    /// Port of `BackupEncryptionSettings`: how the backup is encrypted.
    #[serde(default)]
    pub backup_encryption_settings: Option<BackupEncryptionSettings>,
    /// Port of `MaxReadOpsPerSecond`: throttles the restore's reads.
    #[serde(default)]
    pub max_read_ops_per_second: Option<i32>,
}

debug_with_secrets!(RestoreBackupConfigurationBase {
    database_name,
    last_file_name_to_restore,
    data_directory,
    disable_ongoing_tasks,
    skip_indexes,
    shard_restore_settings,
    backup_encryption_settings,
    max_read_ops_per_second,
} secrets {
    encryption_key,
});

impl RestoreBackupConfigurationBase {
    fn named(database_name: impl Into<String>) -> Self {
        Self {
            database_name: Some(database_name.into()),
            ..Self::default()
        }
    }
}

fn local_type() -> RestoreType {
    RestoreType::Local
}

fn s3_type() -> RestoreType {
    RestoreType::S3
}

fn azure_type() -> RestoreType {
    RestoreType::Azure
}

fn google_cloud_type() -> RestoreType {
    RestoreType::GoogleCloud
}

/// Port of `RestoreBackupConfiguration`: restores a backup from a folder on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RestoreBackupConfiguration {
    /// Port of `BackupLocation`: the folder of the backup files (the folder a backup run
    /// created, under the destination folder).
    #[serde(default)]
    pub backup_location: Option<String>,
    /// Port of the protected `Type`, always [`RestoreType::Local`].
    #[serde(rename = "Type", default = "local_type", skip_deserializing)]
    restore_type: RestoreType,
    /// The properties every restore source has.
    #[serde(flatten)]
    pub base: RestoreBackupConfigurationBase,
}

impl Default for RestoreBackupConfiguration {
    fn default() -> Self {
        Self {
            backup_location: None,
            restore_type: local_type(),
            base: RestoreBackupConfigurationBase::default(),
        }
    }
}

impl RestoreBackupConfiguration {
    /// Restores the backup in `backup_location` as the new database `database_name`.
    pub fn new(database_name: impl Into<String>, backup_location: impl Into<String>) -> Self {
        Self {
            backup_location: Some(backup_location.into()),
            restore_type: local_type(),
            base: RestoreBackupConfigurationBase::named(database_name),
        }
    }
}

/// Port of `RestoreFromS3Configuration`: restores a backup from Amazon S3.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RestoreFromS3Configuration {
    /// Port of `Settings`: the bucket and folder of the backup.
    #[serde(default)]
    pub settings: S3Settings,
    /// Port of the protected `Type`, always [`RestoreType::S3`].
    #[serde(rename = "Type", default = "s3_type", skip_deserializing)]
    restore_type: RestoreType,
    /// The properties every restore source has.
    #[serde(flatten)]
    pub base: RestoreBackupConfigurationBase,
}

impl Default for RestoreFromS3Configuration {
    fn default() -> Self {
        Self::new_with(
            S3Settings::default(),
            RestoreBackupConfigurationBase::default(),
        )
    }
}

impl RestoreFromS3Configuration {
    /// Restores the backup at `settings` as the new database `database_name`.
    pub fn new(database_name: impl Into<String>, settings: S3Settings) -> Self {
        Self::new_with(
            settings,
            RestoreBackupConfigurationBase::named(database_name),
        )
    }

    fn new_with(settings: S3Settings, base: RestoreBackupConfigurationBase) -> Self {
        Self {
            settings,
            restore_type: s3_type(),
            base,
        }
    }
}

/// Port of `RestoreFromAzureConfiguration`: restores a backup from Azure Blob Storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RestoreFromAzureConfiguration {
    /// Port of `Settings`: the container and folder of the backup.
    #[serde(default)]
    pub settings: AzureSettings,
    /// Port of the protected `Type`, always [`RestoreType::Azure`].
    #[serde(rename = "Type", default = "azure_type", skip_deserializing)]
    restore_type: RestoreType,
    /// The properties every restore source has.
    #[serde(flatten)]
    pub base: RestoreBackupConfigurationBase,
}

impl Default for RestoreFromAzureConfiguration {
    fn default() -> Self {
        Self::new_with(
            AzureSettings::default(),
            RestoreBackupConfigurationBase::default(),
        )
    }
}

impl RestoreFromAzureConfiguration {
    /// Restores the backup at `settings` as the new database `database_name`.
    pub fn new(database_name: impl Into<String>, settings: AzureSettings) -> Self {
        Self::new_with(
            settings,
            RestoreBackupConfigurationBase::named(database_name),
        )
    }

    fn new_with(settings: AzureSettings, base: RestoreBackupConfigurationBase) -> Self {
        Self {
            settings,
            restore_type: azure_type(),
            base,
        }
    }
}

/// Port of `RestoreFromGoogleCloudConfiguration`: restores a backup from Google Cloud
/// Storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RestoreFromGoogleCloudConfiguration {
    /// Port of `Settings`: the bucket and folder of the backup.
    #[serde(default)]
    pub settings: GoogleCloudSettings,
    /// Port of the protected `Type`, always [`RestoreType::GoogleCloud`].
    #[serde(rename = "Type", default = "google_cloud_type", skip_deserializing)]
    restore_type: RestoreType,
    /// The properties every restore source has.
    #[serde(flatten)]
    pub base: RestoreBackupConfigurationBase,
}

impl Default for RestoreFromGoogleCloudConfiguration {
    fn default() -> Self {
        Self::new_with(
            GoogleCloudSettings::default(),
            RestoreBackupConfigurationBase::default(),
        )
    }
}

impl RestoreFromGoogleCloudConfiguration {
    /// Restores the backup at `settings` as the new database `database_name`.
    pub fn new(database_name: impl Into<String>, settings: GoogleCloudSettings) -> Self {
        Self::new_with(
            settings,
            RestoreBackupConfigurationBase::named(database_name),
        )
    }

    fn new_with(settings: GoogleCloudSettings, base: RestoreBackupConfigurationBase) -> Self {
        Self {
            settings,
            restore_type: google_cloud_type(),
            base,
        }
    }
}

macro_rules! deref_base {
    ($($name:ident),+) => {
        $(
            impl $name {
                /// Port of the protected `Type`.
                pub fn restore_type(&self) -> RestoreType {
                    self.restore_type.clone()
                }
            }

            impl Deref for $name {
                type Target = RestoreBackupConfigurationBase;

                fn deref(&self) -> &RestoreBackupConfigurationBase {
                    &self.base
                }
            }

            impl DerefMut for $name {
                fn deref_mut(&mut self) -> &mut RestoreBackupConfigurationBase {
                    &mut self.base
                }
            }

            impl From<$name> for RestoreConfiguration {
                fn from(value: $name) -> Self {
                    RestoreConfiguration::$name(value)
                }
            }
        )+
    };
}

/// Any restore source: what C# accepts as a `RestoreBackupConfigurationBase`. Each source
/// converts into it with `From`, so
/// [`RestoreBackupOperation::new`](crate::server_wide::operations::RestoreBackupOperation::new)
/// takes them directly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
#[non_exhaustive]
#[allow(clippy::enum_variant_names)]
pub enum RestoreConfiguration {
    /// A [`RestoreBackupConfiguration`] (a folder on the server).
    RestoreBackupConfiguration(RestoreBackupConfiguration),
    /// A [`RestoreFromS3Configuration`].
    RestoreFromS3Configuration(RestoreFromS3Configuration),
    /// A [`RestoreFromAzureConfiguration`].
    RestoreFromAzureConfiguration(RestoreFromAzureConfiguration),
    /// A [`RestoreFromGoogleCloudConfiguration`].
    RestoreFromGoogleCloudConfiguration(RestoreFromGoogleCloudConfiguration),
}

deref_base!(
    RestoreBackupConfiguration,
    RestoreFromS3Configuration,
    RestoreFromAzureConfiguration,
    RestoreFromGoogleCloudConfiguration
);

impl RestoreConfiguration {
    /// The properties every restore source has.
    pub fn base(&self) -> &RestoreBackupConfigurationBase {
        match self {
            RestoreConfiguration::RestoreBackupConfiguration(c) => &c.base,
            RestoreConfiguration::RestoreFromS3Configuration(c) => &c.base,
            RestoreConfiguration::RestoreFromAzureConfiguration(c) => &c.base,
            RestoreConfiguration::RestoreFromGoogleCloudConfiguration(c) => &c.base,
        }
    }

    /// Port of `Type`: where the backup is.
    pub fn restore_type(&self) -> RestoreType {
        match self {
            RestoreConfiguration::RestoreBackupConfiguration(c) => c.restore_type(),
            RestoreConfiguration::RestoreFromS3Configuration(c) => c.restore_type(),
            RestoreConfiguration::RestoreFromAzureConfiguration(c) => c.restore_type(),
            RestoreConfiguration::RestoreFromGoogleCloudConfiguration(c) => c.restore_type(),
        }
    }
}

#[cfg(test)]
// Tests set fields one by one, as callers outside the crate must (`#[non_exhaustive]`).
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_own_output_and_keeps_the_type() {
        let mut configuration = RestoreBackupConfiguration::new("restored", "/tmp/b");
        configuration.skip_indexes = true;
        let json = serde_json::to_string(&configuration).unwrap();
        assert!(
            json.starts_with(
                r#"{"BackupLocation":"/tmp/b","Type":"Local","DatabaseName":"restored""#
            ),
            "{json}"
        );
        let read: RestoreBackupConfiguration = serde_json::from_str(&json).unwrap();
        assert_eq!(read, configuration);

        // A type in the input can't change the source's type.
        let read: RestoreFromS3Configuration =
            serde_json::from_str(r#"{"Type":"Local","DatabaseName":"x"}"#).unwrap();
        assert_eq!(read.restore_type(), RestoreType::S3);
        assert_eq!(read.database_name.as_deref(), Some("x"));
        assert_eq!(
            RestoreConfiguration::from(read).restore_type(),
            RestoreType::S3
        );
    }

    #[test]
    fn secrets_do_not_show_in_debug_output() {
        let mut s3 = S3Settings::default();
        s3.aws_secret_key = Some("aws-secret".into());
        let mut configuration = RestoreFromS3Configuration::new("restored", s3);
        configuration.encryption_key = Some("database-key".into());
        configuration.backup_encryption_settings =
            Some(BackupEncryptionSettings::with_key("backup-key"));
        let debug = format!("{configuration:?}");
        for secret in ["aws-secret", "database-key", "backup-key"] {
            assert!(!debug.contains(secret), "{debug}");
        }
        assert!(debug.contains("restored"), "{debug}");
    }
}
