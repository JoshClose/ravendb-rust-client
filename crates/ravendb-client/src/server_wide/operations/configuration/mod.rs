//! Port of `Raven.Client.ServerWide.Operations.Configuration`: database settings, and the
//! server-wide client configuration, Studio configuration and backups.

mod database_settings;
mod server_wide_backup;
mod server_wide_client_configuration;
mod server_wide_studio_configuration;

pub use database_settings::{
    DatabaseSettings, GetDatabaseSettingsCommand, GetDatabaseSettingsOperation,
    PutDatabaseSettingsCommand, PutDatabaseSettingsOperation,
};
pub use server_wide_backup::{
    GetServerWideBackupConfigurationCommand, GetServerWideBackupConfigurationOperation,
    GetServerWideBackupConfigurationsCommand, GetServerWideBackupConfigurationsOperation,
    PutServerWideBackupConfigurationCommand, PutServerWideBackupConfigurationOperation,
    PutServerWideBackupConfigurationResponse, ServerWideBackupConfiguration,
};
pub use server_wide_client_configuration::{
    GetServerWideClientConfigurationCommand, GetServerWideClientConfigurationOperation,
    PutServerWideClientConfigurationCommand, PutServerWideClientConfigurationOperation,
};
pub use server_wide_studio_configuration::ServerWideStudioConfiguration;
