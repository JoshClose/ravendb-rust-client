//! Port of `Raven.Client/Documents/Operations/ETL/OLAP/OlapConnectionString.cs`.
//!
//! Not ported: the internal `GetDestination`, `IsEqual` and `ToAuditJson` (server-side).

use crate::documents::operations::backups::{
    AzureSettings, FtpSettings, GlacierSettings, GoogleCloudSettings, LocalSettings, S3Settings,
};
use crate::documents::operations::connection_strings::{
    ConnectionString, ConnectionStringType, UsedBy,
};
use crate::exceptions::Result;
use serde::{Deserialize, Serialize};

/// Port of `OlapConnectionString`: where OLAP ETL writes its files, a local folder or cloud
/// storage (the backup destination types). The settings types hide their credentials in
/// `Debug`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct OlapConnectionString {
    /// C#'s computed `Type`, written but never read.
    #[serde(rename = "Type", skip_deserializing)]
    connection_string_type: ConnectionStringType,
    /// Port of `LocalSettings`: a folder on the server.
    #[serde(serialize_with = "reflection_order::local")]
    pub local_settings: Option<LocalSettings>,
    /// Port of `S3Settings`: an Amazon S3 (or S3-compatible) bucket.
    #[serde(serialize_with = "reflection_order::s3")]
    pub s3_settings: Option<S3Settings>,
    /// Port of `AzureSettings`: an Azure Blob Storage container.
    #[serde(serialize_with = "reflection_order::azure")]
    pub azure_settings: Option<AzureSettings>,
    /// Port of `GlacierSettings`: an Amazon Glacier vault.
    #[serde(serialize_with = "reflection_order::glacier")]
    pub glacier_settings: Option<GlacierSettings>,
    /// Port of `GoogleCloudSettings`: a Google Cloud Storage bucket.
    #[serde(serialize_with = "reflection_order::google_cloud")]
    pub google_cloud_settings: Option<GoogleCloudSettings>,
    /// Port of `FtpSettings`: an FTP or FTPS server.
    #[serde(serialize_with = "reflection_order::ftp")]
    pub ftp_settings: Option<FtpSettings>,
    /// Port of `Name`.
    pub name: Option<String>,
    /// C#'s internal `UsedBy`, always written empty.
    #[serde(skip_deserializing)]
    used_by: UsedBy,
}

impl Default for OlapConnectionString {
    fn default() -> Self {
        Self {
            connection_string_type: ConnectionStringType::Olap,
            local_settings: None,
            s3_settings: None,
            azure_settings: None,
            glacier_settings: None,
            google_cloud_settings: None,
            ftp_settings: None,
            name: None,
            used_by: UsedBy,
        }
    }
}

impl OlapConnectionString {
    /// A connection string named `name` with no destination yet; set one of the settings.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::default()
        }
    }

    /// A connection string named `name` writing to `settings`, a folder on the server.
    pub fn local(name: impl Into<String>, settings: LocalSettings) -> Self {
        Self {
            local_settings: Some(settings),
            ..Self::new(name)
        }
    }
}

impl ConnectionString for OlapConnectionString {
    fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    fn connection_string_type(&self) -> ConnectionStringType {
        ConnectionStringType::Olap
    }

    fn validate_impl(&mut self, errors: &mut Vec<String>) -> Result<()> {
        let mut no_settings = |has_settings: Option<bool>, message: &str| {
            if has_settings == Some(false) {
                errors.push(message.to_owned());
            }
        };
        no_settings(
            self.s3_settings.as_ref().map(S3Settings::has_settings),
            "S3Settings has no valid setting. 'BucketName' and 'GetBackupConfigurationScript' are both null",
        );
        no_settings(
            self.azure_settings
                .as_ref()
                .map(AzureSettings::has_settings),
            "AzureSettings has no valid setting. 'StorageContainer' and 'GetBackupConfigurationScript' are both null",
        );
        no_settings(
            self.glacier_settings
                .as_ref()
                .map(GlacierSettings::has_settings),
            "GlacierSettings has no valid setting. 'VaultName' and 'GetBackupConfigurationScript' are both null",
        );
        no_settings(
            self.google_cloud_settings
                .as_ref()
                .map(GoogleCloudSettings::has_settings),
            "GoogleCloudSettings has no valid setting. 'BucketName' and 'GetBackupConfigurationScript' are both null",
        );
        no_settings(
            self.ftp_settings.as_ref().map(FtpSettings::has_settings),
            "FtpSettings has no valid setting. 'Url' is null",
        );
        no_settings(
            self.local_settings
                .as_ref()
                .map(LocalSettings::has_settings),
            "LocalSettings has no valid setting. 'FolderPath' and 'GetBackupConfigurationScript' are both null",
        );
        Ok(())
    }
}

/// The backup settings as C#'s default serializer writes them inside a connection string:
/// the derived class's properties first, `Disabled` and `GetBackupConfigurationScript` last
/// (their own `Serialize` follows `ToJson()`, which starts with those two).
mod reflection_order {
    use crate::documents::operations::backups::{
        AzureSettings, FtpSettings, GetBackupConfigurationScript, GlacierSettings,
        GoogleCloudSettings, LocalSettings, S3Settings, S3StorageClass,
    };
    use serde::{Serialize, Serializer};

    type Script<'a> = &'a Option<GetBackupConfigurationScript>;
    type Text<'a> = &'a Option<String>;

    macro_rules! reflection_order {
        ($fn_name:ident, $settings:ty, $view:ident { $($field:ident: $fty:ty),* $(,)? }) => {
            #[derive(Serialize)]
            #[serde(rename_all = "PascalCase")]
            struct $view<'a> {
                $($field: $fty,)*
                disabled: bool,
                get_backup_configuration_script: Script<'a>,
            }

            pub(super) fn $fn_name<S: Serializer>(
                settings: &Option<$settings>,
                serializer: S,
            ) -> Result<S::Ok, S::Error> {
                settings
                    .as_ref()
                    .map(|s| $view {
                        $($field: &s.$field,)*
                        disabled: s.disabled,
                        get_backup_configuration_script: &s.get_backup_configuration_script,
                    })
                    .serialize(serializer)
            }
        };
    }

    reflection_order!(local, LocalSettings, Local {
        folder_path: Text<'a>,
        shard_number: &'a Option<i32>,
    });
    reflection_order!(s3, S3Settings, S3 {
        bucket_name: Text<'a>,
        custom_server_url: Text<'a>,
        force_path_style: &'a bool,
        storage_class: &'a Option<S3StorageClass>,
        disable_checksum_validation: &'a bool,
        aws_access_key: Text<'a>,
        aws_secret_key: Text<'a>,
        aws_session_token: Text<'a>,
        aws_region_name: Text<'a>,
        remote_folder_name: Text<'a>,
    });
    reflection_order!(azure, AzureSettings, Azure {
        storage_container: Text<'a>,
        remote_folder_name: Text<'a>,
        account_name: Text<'a>,
        account_key: Text<'a>,
        sas_token: Text<'a>,
    });
    reflection_order!(glacier, GlacierSettings, Glacier {
        vault_name: Text<'a>,
        aws_access_key: Text<'a>,
        aws_secret_key: Text<'a>,
        aws_session_token: Text<'a>,
        aws_region_name: Text<'a>,
        remote_folder_name: Text<'a>,
    });
    reflection_order!(google_cloud, GoogleCloudSettings, GoogleCloud {
        bucket_name: Text<'a>,
        remote_folder_name: Text<'a>,
        google_credentials_json: Text<'a>,
    });
    reflection_order!(ftp, FtpSettings, Ftp {
        url: Text<'a>,
        user_name: Text<'a>,
        password: Text<'a>,
        certificate_as_base64: Text<'a>,
    });
}
