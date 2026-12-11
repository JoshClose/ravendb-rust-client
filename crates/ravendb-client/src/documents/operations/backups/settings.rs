//! Port of `Raven.Client/Documents/Operations/Backups/BackupSettings.cs`: where a backup (or
//! an OLAP ETL task) writes its files.
//!
//! C#'s abstract `BackupSettings` (and `AmazonSettings`) become fields repeated in every
//! destination struct: `disabled` and `get_backup_configuration_script` come first, as C#'s
//! `ToJson` writes them. Fields serialize in `ToJson`'s order, which is what the commands
//! send. Secrets (keys, tokens, passwords, credentials) never appear in `Debug` output.
//!
//! Not ported: `ToAuditJson` (server-side audit logs), `WasEnabled` and the `Equals(…)`
//! overloads, which the server uses to compare configurations.

use super::S3StorageClass;
use crate::util::macros::debug_with_secrets;
use serde::{Deserialize, Serialize};

/// Port of `GetBackupConfigurationScript`: a command the server runs to get a destination's
/// settings as JSON, instead of storing them in the configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GetBackupConfigurationScript {
    /// Port of `Exec`: the executable.
    #[serde(default)]
    pub exec: Option<String>,
    /// Port of `Arguments`.
    #[serde(default)]
    pub arguments: Option<String>,
    /// Port of `TimeoutInMs` (10 000 by default).
    #[serde(default = "default_script_timeout")]
    pub timeout_in_ms: i32,
}

fn default_script_timeout() -> i32 {
    10_000
}

impl Default for GetBackupConfigurationScript {
    fn default() -> Self {
        Self {
            exec: None,
            arguments: None,
            timeout_in_ms: default_script_timeout(),
        }
    }
}

impl GetBackupConfigurationScript {
    /// A script running `exec` with `arguments` (and the default 10-second timeout).
    pub fn new(exec: impl Into<String>, arguments: Option<String>) -> Self {
        Self {
            exec: Some(exec.into()),
            arguments,
            ..Self::default()
        }
    }
}

/// Port of `BackupSettings.HasSettings`: a script with a non-blank `exec`.
fn script_has_settings(script: &Option<GetBackupConfigurationScript>) -> bool {
    script
        .as_ref()
        .and_then(|s| s.exec.as_deref())
        .is_some_and(|exec| !exec.trim().is_empty())
}

fn not_blank(value: &Option<String>) -> bool {
    value.as_deref().is_some_and(|v| !v.trim().is_empty())
}

/// Port of `LocalSettings`: a folder on the server's file system.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct LocalSettings {
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `GetBackupConfigurationScript`.
    #[serde(default)]
    pub get_backup_configuration_script: Option<GetBackupConfigurationScript>,
    /// Port of `FolderPath`: the folder on the server. Backups in it are kept; without one,
    /// backups are written to the database's temporary folder and deleted once uploaded.
    #[serde(default)]
    pub folder_path: Option<String>,
    /// Port of `ShardNumber`.
    #[serde(default)]
    pub shard_number: Option<i32>,
}

impl LocalSettings {
    /// Settings writing to `folder_path` on the server.
    pub fn new(folder_path: impl Into<String>) -> Self {
        Self {
            folder_path: Some(folder_path.into()),
            ..Self::default()
        }
    }

    /// Port of `HasSettings`: a folder or a configuration script is set.
    pub fn has_settings(&self) -> bool {
        script_has_settings(&self.get_backup_configuration_script) || not_blank(&self.folder_path)
    }
}

/// Port of `S3Settings`: an Amazon S3 bucket, or an S3-compatible server.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct S3Settings {
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `GetBackupConfigurationScript`.
    #[serde(default)]
    pub get_backup_configuration_script: Option<GetBackupConfigurationScript>,
    /// Port of `AwsAccessKey`.
    #[serde(default)]
    pub aws_access_key: Option<String>,
    /// Port of `AwsSecretKey`.
    #[serde(default)]
    pub aws_secret_key: Option<String>,
    /// Port of `AwsRegionName`.
    #[serde(default)]
    pub aws_region_name: Option<String>,
    /// Port of `AwsSessionToken`.
    #[serde(default)]
    pub aws_session_token: Option<String>,
    /// Port of `RemoteFolderName`.
    #[serde(default)]
    pub remote_folder_name: Option<String>,
    /// Port of `BucketName`.
    #[serde(default)]
    pub bucket_name: Option<String>,
    /// Port of `CustomServerUrl`: the URL of an S3-compatible server.
    #[serde(default)]
    pub custom_server_url: Option<String>,
    /// Port of `ForcePathStyle`.
    #[serde(default)]
    pub force_path_style: bool,
    /// Port of `StorageClass` (written only when set, as C# does).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_class: Option<S3StorageClass>,
}

debug_with_secrets!(S3Settings {
    disabled,
    get_backup_configuration_script,
    aws_access_key,
    aws_region_name,
    remote_folder_name,
    bucket_name,
    custom_server_url,
    force_path_style,
    storage_class,
} secrets {
    aws_secret_key,
    aws_session_token,
});

impl S3Settings {
    /// Port of `HasSettings`: a bucket or a configuration script is set.
    pub fn has_settings(&self) -> bool {
        script_has_settings(&self.get_backup_configuration_script) || not_blank(&self.bucket_name)
    }
}

/// Port of `GlacierSettings`: an Amazon S3 Glacier vault.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GlacierSettings {
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `GetBackupConfigurationScript`.
    #[serde(default)]
    pub get_backup_configuration_script: Option<GetBackupConfigurationScript>,
    /// Port of `AwsAccessKey`.
    #[serde(default)]
    pub aws_access_key: Option<String>,
    /// Port of `AwsSecretKey`.
    #[serde(default)]
    pub aws_secret_key: Option<String>,
    /// Port of `AwsRegionName`.
    #[serde(default)]
    pub aws_region_name: Option<String>,
    /// Port of `AwsSessionToken`.
    #[serde(default)]
    pub aws_session_token: Option<String>,
    /// Port of `RemoteFolderName`.
    #[serde(default)]
    pub remote_folder_name: Option<String>,
    /// Port of `VaultName`.
    #[serde(default)]
    pub vault_name: Option<String>,
}

debug_with_secrets!(GlacierSettings {
    disabled,
    get_backup_configuration_script,
    aws_access_key,
    aws_region_name,
    remote_folder_name,
    vault_name,
} secrets {
    aws_secret_key,
    aws_session_token,
});

impl GlacierSettings {
    /// Port of `HasSettings`: a vault or a configuration script is set.
    pub fn has_settings(&self) -> bool {
        script_has_settings(&self.get_backup_configuration_script) || not_blank(&self.vault_name)
    }
}

/// Port of `AzureSettings`: an Azure Blob Storage container.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AzureSettings {
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `GetBackupConfigurationScript`.
    #[serde(default)]
    pub get_backup_configuration_script: Option<GetBackupConfigurationScript>,
    /// Port of `StorageContainer`.
    #[serde(default)]
    pub storage_container: Option<String>,
    /// Port of `RemoteFolderName`.
    #[serde(default)]
    pub remote_folder_name: Option<String>,
    /// Port of `AccountName`.
    #[serde(default)]
    pub account_name: Option<String>,
    /// Port of `AccountKey`.
    #[serde(default)]
    pub account_key: Option<String>,
    /// Port of `SasToken`.
    #[serde(default)]
    pub sas_token: Option<String>,
}

debug_with_secrets!(AzureSettings {
    disabled,
    get_backup_configuration_script,
    storage_container,
    remote_folder_name,
    account_name,
} secrets {
    account_key,
    sas_token,
});

impl AzureSettings {
    /// Port of `HasSettings`: a container or a configuration script is set.
    pub fn has_settings(&self) -> bool {
        script_has_settings(&self.get_backup_configuration_script)
            || not_blank(&self.storage_container)
    }
}

/// Port of `FtpSettings`: an FTP or FTPS server.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct FtpSettings {
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `GetBackupConfigurationScript`.
    #[serde(default)]
    pub get_backup_configuration_script: Option<GetBackupConfigurationScript>,
    /// Port of `Url`.
    #[serde(default)]
    pub url: Option<String>,
    /// Port of `UserName`.
    #[serde(default)]
    pub user_name: Option<String>,
    /// Port of `Password`.
    #[serde(default)]
    pub password: Option<String>,
    /// Port of `CertificateAsBase64`: the server's certificate, for FTPS.
    #[serde(default)]
    pub certificate_as_base64: Option<String>,
}

debug_with_secrets!(FtpSettings {
    disabled,
    get_backup_configuration_script,
    url,
    user_name,
    certificate_as_base64,
} secrets {
    password,
});

impl FtpSettings {
    /// Port of `HasSettings`: a URL or a configuration script is set.
    pub fn has_settings(&self) -> bool {
        script_has_settings(&self.get_backup_configuration_script) || not_blank(&self.url)
    }
}

/// Port of `GoogleCloudSettings`: a Google Cloud Storage bucket.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GoogleCloudSettings {
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `GetBackupConfigurationScript`.
    #[serde(default)]
    pub get_backup_configuration_script: Option<GetBackupConfigurationScript>,
    /// Port of `BucketName`: globally unique.
    #[serde(default)]
    pub bucket_name: Option<String>,
    /// Port of `RemoteFolderName`.
    #[serde(default)]
    pub remote_folder_name: Option<String>,
    /// Port of `GoogleCredentialsJson`: the service account's credentials.
    #[serde(default)]
    pub google_credentials_json: Option<String>,
}

debug_with_secrets!(GoogleCloudSettings {
    disabled,
    get_backup_configuration_script,
    bucket_name,
    remote_folder_name,
} secrets {
    google_credentials_json,
});

impl GoogleCloudSettings {
    /// Port of `HasSettings`: a bucket or a configuration script is set.
    pub fn has_settings(&self) -> bool {
        script_has_settings(&self.get_backup_configuration_script) || not_blank(&self.bucket_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_settings_follows_csharp() {
        assert!(!LocalSettings::default().has_settings());
        assert!(LocalSettings::new("/tmp/backups").has_settings());
        assert!(!LocalSettings::new("  ").has_settings());
        let mut s3 = S3Settings::default();
        assert!(!s3.has_settings());
        s3.get_backup_configuration_script = Some(GetBackupConfigurationScript::new("x", None));
        assert!(s3.has_settings());
        let mut azure = AzureSettings::default();
        azure.storage_container = Some("c".into());
        assert!(azure.has_settings());
        assert_eq!(
            GetBackupConfigurationScript::default().timeout_in_ms,
            10_000
        );
        let script: GetBackupConfigurationScript = serde_json::from_str(r#"{"Exec":"a"}"#).unwrap();
        assert_eq!(script.timeout_in_ms, 10_000);
    }

    #[test]
    fn secrets_do_not_show_in_debug_output() {
        let mut s3 = S3Settings::default();
        s3.aws_access_key = Some("AKIA".into());
        s3.aws_secret_key = Some("very-secret".into());
        s3.aws_session_token = Some("session-token".into());
        let mut azure = AzureSettings::default();
        azure.account_key = Some("account-key".into());
        azure.sas_token = Some("sas-token".into());
        let mut ftp = FtpSettings::default();
        ftp.password = Some("ftp-password".into());
        let mut google = GoogleCloudSettings::default();
        google.google_credentials_json = Some("{credentials}".into());
        let mut glacier = GlacierSettings::default();
        glacier.aws_secret_key = Some("glacier-secret".into());
        let debug = format!("{s3:?} {azure:?} {ftp:?} {google:?} {glacier:?}");
        assert!(debug.contains("AKIA"), "{debug}");
        for secret in [
            "very-secret",
            "session-token",
            "account-key",
            "sas-token",
            "ftp-password",
            "{credentials}",
            "glacier-secret",
        ] {
            assert!(!debug.contains(secret), "{debug}");
        }
    }
}
