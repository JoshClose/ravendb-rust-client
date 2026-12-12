//! Port of `Raven.Client.Documents.Operations.Backups`: periodic and one-time backups, their
//! destinations (local, S3, Azure, Google Cloud, Glacier, FTP), backup status, and the
//! restore configurations.
//!
//! | C# | Rust |
//! |---|---|
//! | `PeriodicBackupConfiguration`, `BackupConfiguration` | [`PeriodicBackupConfiguration`] (dereferences to its [`BackupConfiguration`]) |
//! | `LocalSettings`, `S3Settings`, `GlacierSettings`, `AzureSettings`, `FtpSettings`, `GoogleCloudSettings` | the same names |
//! | `UpdatePeriodicBackupOperation`, `StartBackupOperation`, `BackupOperation`, `DelayBackupOperation`, `GetPeriodicBackupStatusOperation` | the same names |
//! | `RestoreBackupConfigurationBase` and its subclasses | [`RestoreBackupConfigurationBase`], flattened into [`RestoreBackupConfiguration`], [`RestoreFromS3Configuration`], …; [`RestoreConfiguration`] takes any of them |
//! | `RestoreBackupOperation` (in `ServerWide.Operations`) | [`RestoreBackupOperation`](crate::server_wide::operations::RestoreBackupOperation) |
//! | `BackupResult`, `BackupProgress` | [`BackupResult`], [`BackupProgress`]: the [`OperationResult::Backup`](crate::documents::operations::OperationResult::Backup) and [`OperationProgress::Backup`](crate::documents::operations::OperationProgress::Backup) variants |
//! | `RestoreResult`, `RestoreProgress` (in `ServerWide.Operations`) | [`RestoreResult`](crate::server_wide::operations::RestoreResult), [`RestoreProgress`](crate::server_wide::operations::RestoreProgress) |
//!
//! The commands send configurations as C#'s default serializer writes them (a type's own
//! properties before its base classes'), so the structs keep that field order.

mod backup_operation;
mod backup_type;
mod configuration;
mod delay_backup;
mod encryption_settings;
pub(crate) mod get_periodic_backup_status;
mod periodic_backup_configuration;
mod periodic_backup_status;
mod restore_configuration;
mod result;
mod retention_policy;
mod s3_storage_class;
mod settings;
pub mod sharding;
mod snapshot_settings;
mod start_backup;
mod status;
mod update_periodic_backup;

pub use backup_operation::{BackupCommand, BackupOperation};
pub use backup_type::{BackupTaskType, BackupType, BackupUploadMode};
pub use configuration::BackupConfiguration;
pub use delay_backup::{DelayBackupCommand, DelayBackupOperation};
pub use encryption_settings::{BackupEncryptionSettings, EncryptionMode};
pub use get_periodic_backup_status::{
    GetPeriodicBackupStatusCommand, GetPeriodicBackupStatusOperation,
    GetPeriodicBackupStatusOperationResult,
};
pub use periodic_backup_configuration::PeriodicBackupConfiguration;
pub use periodic_backup_status::{BackupStatusError, PeriodicBackupStatus};
pub use restore_configuration::{
    RestoreBackupConfiguration, RestoreBackupConfigurationBase, RestoreConfiguration,
    RestoreFromAzureConfiguration, RestoreFromGoogleCloudConfiguration, RestoreFromS3Configuration,
    RestoreType,
};
pub use result::{
    BackupProgress, BackupResult, ShardNodeBackupResult, ShardedBackupProgress, ShardedBackupResult,
};
pub use retention_policy::RetentionPolicy;
pub use s3_storage_class::S3StorageClass;
pub use settings::{
    AzureSettings, FtpSettings, GetBackupConfigurationScript, GlacierSettings, GoogleCloudSettings,
    LocalSettings, S3Settings,
};
pub use snapshot_settings::{
    CompressionLevel, SnapshotBackupCompressionAlgorithm, SnapshotSettings,
};
pub use start_backup::{StartBackupCommand, StartBackupOperation, StartBackupOperationResult};
pub use status::{
    CloudUploadStatus, LastRaftIndex, LocalBackup, UploadProgress, UploadState, UploadToAzure,
    UploadToFtp, UploadToGlacier, UploadToGoogleCloud, UploadToS3, UploadType,
};
pub use update_periodic_backup::{
    UpdatePeriodicBackupCommand, UpdatePeriodicBackupOperation, UpdatePeriodicBackupOperationResult,
};

#[cfg(test)]
mod fixture_tests;
