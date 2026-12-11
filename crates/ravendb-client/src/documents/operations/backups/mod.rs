//! Port of `Raven.Client.Documents.Operations.Backups`: periodic and one-time backups, their
//! destinations (local, S3, Azure, Google Cloud, Glacier, FTP), backup status, and the
//! restore configurations.

mod s3_storage_class;
mod settings;

pub use s3_storage_class::S3StorageClass;
pub use settings::{
    AzureSettings, FtpSettings, GetBackupConfigurationScript, GlacierSettings, GoogleCloudSettings,
    LocalSettings, S3Settings,
};

#[cfg(test)]
mod fixture_tests;
