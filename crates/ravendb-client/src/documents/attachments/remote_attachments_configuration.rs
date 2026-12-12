//! Port of `Raven.Client/Documents/Attachments/RemoteAttachmentsConfiguration.cs`,
//! `RemoteAttachmentsDestinationConfiguration.cs`, `RemoteAttachmentsS3Settings.cs` and
//! `RemoteAttachmentsAzureSettings.cs`, with the `IsConfigured` checks of
//! `Raven.Client/Extensions/RemoteAttachmentExtensions.cs`.

use crate::documents::changes::eq_ignore_case;
use crate::documents::operations::backups::S3StorageClass;
use crate::exceptions::{Error, Result};
use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};

/// Port of `RemoteAttachmentsConfiguration`: where a database uploads attachment content
/// (`DatabaseRecord.remote_attachments`). Set it with
/// [`ConfigureRemoteAttachmentsOperation`](crate::documents::operations::attachments::remote::ConfigureRemoteAttachmentsOperation)
/// and read it with
/// [`GetRemoteAttachmentsConfigurationOperation`](crate::documents::operations::attachments::remote::GetRemoteAttachmentsConfigurationOperation).
///
/// C# keys [`destinations`](Self::destinations) ignoring case. The map here keeps the keys
/// as given; [`destination`](Self::destination) looks one up ignoring case, equality
/// ignores the case of the keys, and [`ConfigureRemoteAttachmentsOperation`] rejects keys
/// that differ only in case.
///
/// [`ConfigureRemoteAttachmentsOperation`]: crate::documents::operations::attachments::remote::ConfigureRemoteAttachmentsOperation
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RemoteAttachmentsConfiguration {
    /// Port of `Destinations`: the upload destinations by identifier, the name
    /// [`RemoteAttachmentParameters`](crate::documents::operations::attachments::RemoteAttachmentParameters)
    /// refer to.
    #[serde(default, deserialize_with = "null_as_default")]
    pub destinations: IndexMap<String, RemoteAttachmentsDestinationConfiguration>,
    /// Port of `CheckFrequencyInSec`: how often, in seconds, the server looks for
    /// attachments to upload. `None` leaves it to the server.
    #[serde(default)]
    pub check_frequency_in_sec: Option<i64>,
    /// Port of `MaxItemsToProcess`: how many attachments one round uploads at most.
    #[serde(default)]
    pub max_items_to_process: Option<i64>,
    /// Port of `ConcurrentUploads`: how many uploads run at once.
    #[serde(default)]
    pub concurrent_uploads: Option<i32>,
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
}

fn null_as_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

impl RemoteAttachmentsConfiguration {
    /// An empty, enabled configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds (or replaces) a destination.
    #[must_use]
    pub fn with_destination(
        mut self,
        identifier: impl Into<String>,
        destination: RemoteAttachmentsDestinationConfiguration,
    ) -> Self {
        self.destinations.insert(identifier.into(), destination);
        self
    }

    /// The destination named `identifier`, ignoring case as C# does.
    pub fn destination(
        &self,
        identifier: &str,
    ) -> Option<&RemoteAttachmentsDestinationConfiguration> {
        self.destinations.get(identifier).or_else(|| {
            self.destinations
                .iter()
                .find(|(key, _)| eq_ignore_case(key, identifier))
                .map(|(_, value)| value)
        })
    }

    /// Port of `HasDestination`: enabled, with at least one destination that can upload.
    pub fn has_destination(&self) -> bool {
        !self.disabled && self.destinations.values().any(|d| d.has_uploader())
    }

    /// Port of `AssertConfiguration`: the checks C# runs before sending the configuration.
    pub(crate) fn assert_configuration(&self, database_name: Option<&str>) -> Result<()> {
        let database = database_name
            .filter(|name| !name.is_empty())
            .map(|name| format!(" for database '{name}'"))
            .unwrap_or_default();
        if self.check_frequency_in_sec.is_some_and(|v| v <= 0) {
            return Err(Error::invalid_operation(format!(
                "Remote attachments check frequency{database} must be greater than 0."
            )));
        }
        if self.max_items_to_process.is_some_and(|v| v <= 0) {
            return Err(Error::invalid_operation(format!(
                "Max items to process{database} must be greater than 0."
            )));
        }
        if self.concurrent_uploads.is_some_and(|v| v <= 0) {
            return Err(Error::invalid_operation(format!(
                "Concurrent attachments uploads{database} must be greater than 0."
            )));
        }
        let mut seen: Vec<&str> = Vec::new();
        for (key, destination) in &self.destinations {
            if seen.iter().any(|k| eq_ignore_case(k, key)) {
                return Err(Error::invalid_operation(format!(
                    "Destination key '{key}' is duplicate. Duplicate keys are not allowed in remote attachments configuration{database}."
                )));
            }
            seen.push(key);
            destination.assert_configuration(&database)?;
        }
        Ok(())
    }
}

impl PartialEq for RemoteAttachmentsConfiguration {
    /// C#'s `Equals`: the destinations are compared by key ignoring case, in any order.
    fn eq(&self, other: &Self) -> bool {
        self.check_frequency_in_sec == other.check_frequency_in_sec
            && self.max_items_to_process == other.max_items_to_process
            && self.concurrent_uploads == other.concurrent_uploads
            && self.disabled == other.disabled
            && self.destinations.len() == other.destinations.len()
            && self
                .destinations
                .iter()
                .all(|(key, value)| other.destination(key) == Some(value))
    }
}

/// Port of `RemoteAttachmentsDestinationConfiguration`: one upload destination, either S3 or
/// Azure.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RemoteAttachmentsDestinationConfiguration {
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `S3Settings`.
    #[serde(default)]
    pub s3_settings: Option<RemoteAttachmentsS3Settings>,
    /// Port of `AzureSettings`.
    #[serde(default)]
    pub azure_settings: Option<RemoteAttachmentsAzureSettings>,
}

impl RemoteAttachmentsDestinationConfiguration {
    /// An enabled destination uploading to S3.
    pub fn s3(settings: RemoteAttachmentsS3Settings) -> Self {
        Self {
            disabled: false,
            s3_settings: Some(settings),
            azure_settings: None,
        }
    }

    /// An enabled destination uploading to Azure.
    pub fn azure(settings: RemoteAttachmentsAzureSettings) -> Self {
        Self {
            disabled: false,
            s3_settings: None,
            azure_settings: Some(settings),
        }
    }

    /// Sets [`disabled`](Self::disabled).
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    fn s3_configured(&self) -> bool {
        self.s3_settings.as_ref().is_some_and(|s| s.is_configured())
    }

    fn azure_configured(&self) -> bool {
        self.azure_settings
            .as_ref()
            .is_some_and(|s| s.is_configured())
    }

    /// Port of `HasUploader`: enabled, with S3 or Azure settings.
    pub fn has_uploader(&self) -> bool {
        !self.disabled && (self.s3_configured() || self.azure_configured())
    }

    fn assert_configuration(&self, database: &str) -> Result<()> {
        match (self.s3_configured(), self.azure_configured()) {
            (false, false) => Err(Error::invalid_operation(format!(
                "Exactly one uploader for RemoteAttachmentsConfiguration{database} must be configured."
            ))),
            (true, true) => Err(Error::invalid_operation(format!(
                "Only one uploader for RemoteAttachmentsConfiguration{database} can be configured."
            ))),
            _ => Ok(()),
        }
    }
}

/// Port of `RemoteAttachmentsS3Settings`: an S3 bucket (or an S3-compatible server) to upload
/// to.
///
/// The keys are sent to the server as they are; keep the configuration out of logs.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RemoteAttachmentsS3Settings {
    /// Port of `AwsAccessKey`.
    #[serde(default)]
    pub aws_access_key: Option<String>,
    /// Port of `AwsSecretKey`.
    #[serde(default)]
    pub aws_secret_key: Option<String>,
    /// Port of `AwsSessionToken`.
    #[serde(default)]
    pub aws_session_token: Option<String>,
    /// Port of `AwsRegionName`.
    #[serde(default)]
    pub aws_region_name: Option<String>,
    /// Port of `RemoteFolderName`: the folder within the bucket.
    #[serde(default)]
    pub remote_folder_name: Option<String>,
    /// Port of `DisableChecksumValidation`.
    #[serde(default)]
    pub disable_checksum_validation: bool,
    /// Port of `BucketName`. A destination without one is not configured.
    #[serde(default)]
    pub bucket_name: Option<String>,
    /// Port of `CustomServerUrl`: the URL of an S3-compatible server.
    #[serde(default)]
    pub custom_server_url: Option<String>,
    /// Port of `ForcePathStyle`.
    #[serde(default)]
    pub force_path_style: bool,
    /// Port of `StorageClass`: the S3 storage class of the uploaded objects, S3's default
    /// (`Standard`) when `None`.
    #[serde(default)]
    pub storage_class: Option<S3StorageClass>,
}

impl std::fmt::Debug for RemoteAttachmentsS3Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let redacted = |value: &Option<String>| value.as_ref().map(|_| "<redacted>");
        f.debug_struct("RemoteAttachmentsS3Settings")
            .field("aws_access_key", &redacted(&self.aws_access_key))
            .field("aws_secret_key", &redacted(&self.aws_secret_key))
            .field("aws_session_token", &redacted(&self.aws_session_token))
            .field("aws_region_name", &self.aws_region_name)
            .field("remote_folder_name", &self.remote_folder_name)
            .field(
                "disable_checksum_validation",
                &self.disable_checksum_validation,
            )
            .field("bucket_name", &self.bucket_name)
            .field("custom_server_url", &self.custom_server_url)
            .field("force_path_style", &self.force_path_style)
            .field("storage_class", &self.storage_class)
            .finish()
    }
}

impl RemoteAttachmentsS3Settings {
    /// Settings for `bucket_name`; set the credentials and region with the other methods.
    pub fn new(bucket_name: impl Into<String>) -> Self {
        Self {
            bucket_name: Some(bucket_name.into()),
            ..Self::default()
        }
    }

    /// Sets the access and secret keys.
    #[must_use]
    pub fn credentials(
        mut self,
        access_key: impl Into<String>,
        secret_key: impl Into<String>,
    ) -> Self {
        self.aws_access_key = Some(access_key.into());
        self.aws_secret_key = Some(secret_key.into());
        self
    }

    /// Sets [`aws_region_name`](Self::aws_region_name).
    #[must_use]
    pub fn region(mut self, region: impl Into<String>) -> Self {
        self.aws_region_name = Some(region.into());
        self
    }

    /// Sets [`remote_folder_name`](Self::remote_folder_name).
    #[must_use]
    pub fn remote_folder_name(mut self, folder: impl Into<String>) -> Self {
        self.remote_folder_name = Some(folder.into());
        self
    }

    /// Port of `IsConfigured` (`HasSettings`): a bucket name is set.
    pub fn is_configured(&self) -> bool {
        self.bucket_name
            .as_deref()
            .is_some_and(|b| !b.trim().is_empty())
    }
}

/// Port of `RemoteAttachmentsAzureSettings`: an Azure Blob Storage container to upload to.
///
/// The account key and SAS token are sent to the server as they are; keep the
/// configuration out of logs.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RemoteAttachmentsAzureSettings {
    /// Port of `StorageContainer`. A destination without one is not configured.
    #[serde(default)]
    pub storage_container: Option<String>,
    /// Port of `RemoteFolderName`: the folder within the container.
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

impl std::fmt::Debug for RemoteAttachmentsAzureSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let redacted = |value: &Option<String>| value.as_ref().map(|_| "<redacted>");
        f.debug_struct("RemoteAttachmentsAzureSettings")
            .field("storage_container", &self.storage_container)
            .field("remote_folder_name", &self.remote_folder_name)
            .field("account_name", &self.account_name)
            .field("account_key", &redacted(&self.account_key))
            .field("sas_token", &redacted(&self.sas_token))
            .finish()
    }
}

impl RemoteAttachmentsAzureSettings {
    /// Settings for `storage_container`; set the account with [`account`](Self::account).
    pub fn new(storage_container: impl Into<String>) -> Self {
        Self {
            storage_container: Some(storage_container.into()),
            ..Self::default()
        }
    }

    /// Sets the account name and key.
    #[must_use]
    pub fn account(mut self, name: impl Into<String>, key: impl Into<String>) -> Self {
        self.account_name = Some(name.into());
        self.account_key = Some(key.into());
        self
    }

    /// Sets [`remote_folder_name`](Self::remote_folder_name).
    #[must_use]
    pub fn remote_folder_name(mut self, folder: impl Into<String>) -> Self {
        self.remote_folder_name = Some(folder.into());
        self
    }

    /// Port of `IsConfigured` (`HasSettings`): a container is set.
    pub fn is_configured(&self) -> bool {
        self.storage_container
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s3(bucket: &str) -> RemoteAttachmentsS3Settings {
        RemoteAttachmentsS3Settings::new(bucket)
            .credentials("access", "secret")
            .region("us-east-1")
    }

    #[test]
    fn reads_what_the_server_returns() {
        let configuration: RemoteAttachmentsConfiguration = serde_json::from_str(
            r#"{"Destinations":{"S3-Users":{"Disabled":false,"S3Settings":{"AwsAccessKey":"a","AwsSecretKey":"s","AwsSessionToken":null,"AwsRegionName":"us-east-1","RemoteFolderName":null,"DisableChecksumValidation":false,"BucketName":"bucket","CustomServerUrl":null,"ForcePathStyle":false,"StorageClass":"Glacier"},"AzureSettings":null}},"CheckFrequencyInSec":300,"MaxItemsToProcess":null,"ConcurrentUploads":5,"Disabled":false,"New":1}"#,
        )
        .unwrap();
        let destination = configuration.destination("s3-users").unwrap();
        let settings = destination.s3_settings.as_ref().unwrap();
        assert_eq!(settings.bucket_name.as_deref(), Some("bucket"));
        assert_eq!(settings.storage_class, Some(S3StorageClass::Glacier));
        assert!(destination.has_uploader());
        assert!(configuration.has_destination());
        assert_eq!(configuration.check_frequency_in_sec, Some(300));
        assert_eq!(configuration.concurrent_uploads, Some(5));

        let empty: RemoteAttachmentsConfiguration =
            serde_json::from_str(r#"{"Destinations":null,"Disabled":true}"#).unwrap();
        assert!(empty.destinations.is_empty());
        assert!(!empty.has_destination());
    }

    #[test]
    fn compares_like_csharp() {
        let a = RemoteAttachmentsConfiguration::new()
            .with_destination("S3", RemoteAttachmentsDestinationConfiguration::s3(s3("b")))
            .with_destination(
                "Azure",
                RemoteAttachmentsDestinationConfiguration::azure(
                    RemoteAttachmentsAzureSettings::new("c").account("n", "k"),
                ),
            );
        // Keys are compared ignoring case, in any order.
        let b = RemoteAttachmentsConfiguration::new()
            .with_destination(
                "AZURE",
                RemoteAttachmentsDestinationConfiguration::azure(
                    RemoteAttachmentsAzureSettings::new("c").account("n", "k"),
                ),
            )
            .with_destination("s3", RemoteAttachmentsDestinationConfiguration::s3(s3("b")));
        assert_eq!(a, b);
        let mut c = b.clone();
        c.concurrent_uploads = Some(2);
        assert_ne!(a, c);
        let d = RemoteAttachmentsConfiguration::new().with_destination(
            "S3",
            RemoteAttachmentsDestinationConfiguration::s3(s3("other")),
        );
        assert_ne!(a, d);
        assert_ne!(
            RemoteAttachmentsDestinationConfiguration::s3(s3("b")),
            RemoteAttachmentsDestinationConfiguration::s3(s3("b")).disabled(true)
        );
    }

    #[test]
    fn checks_what_csharp_checks() {
        let check = |configuration: RemoteAttachmentsConfiguration| {
            configuration
                .assert_configuration(None)
                .map_err(|e| e.to_string())
        };
        assert!(check(RemoteAttachmentsConfiguration::new()).is_ok());
        let mut duplicate = RemoteAttachmentsConfiguration::new()
            .with_destination("s3", RemoteAttachmentsDestinationConfiguration::s3(s3("b")));
        duplicate.destinations.insert(
            "S3".to_owned(),
            RemoteAttachmentsDestinationConfiguration::s3(s3("b")),
        );
        assert_eq!(
            check(duplicate).unwrap_err(),
            "Destination key 'S3' is duplicate. Duplicate keys are not allowed in remote attachments configuration."
        );
        let database_error = RemoteAttachmentsConfiguration {
            concurrent_uploads: Some(0),
            ..Default::default()
        }
        .assert_configuration(Some("db"))
        .unwrap_err();
        assert_eq!(
            database_error.to_string(),
            "Concurrent attachments uploads for database 'db' must be greater than 0."
        );
        // A disabled destination is still checked, as in C#.
        let disabled = RemoteAttachmentsConfiguration::new().with_destination(
            "x",
            RemoteAttachmentsDestinationConfiguration::default().disabled(true),
        );
        assert!(check(disabled).is_err());
    }

    #[test]
    fn keeps_secrets_out_of_debug_output() {
        let settings = RemoteAttachmentsS3Settings::new("bucket").credentials("key-1", "key-2");
        let debug = format!("{settings:?}");
        assert!(
            !debug.contains("key-1") && !debug.contains("key-2"),
            "{debug}"
        );
        assert!(debug.contains("bucket"));
        let azure = RemoteAttachmentsAzureSettings::new("c").account("name", "key-value");
        let debug = format!("{azure:?}");
        assert!(!debug.contains("key-value"), "{debug}");
    }
}
