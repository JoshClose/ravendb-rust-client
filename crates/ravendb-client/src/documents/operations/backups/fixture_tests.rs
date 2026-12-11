//! Checks the backup commands and DTOs against `tests/fixtures/ongoing_tasks/backups.json`,
//! captured from `RavenDB.Client` 6.2.24; the inputs of each case are repeated here.

use super::*;
use crate::documents::operations::task_fixtures::Fixtures;

const FIXTURES: &str = include_str!("../../../../tests/fixtures/ongoing_tasks/backups.json");

#[test]
fn settings_serialize_like_csharp() {
    let fixtures = Fixtures::new(FIXTURES);

    let mut local = LocalSettings::new("/tmp/backups");
    local.shard_number = Some(1);
    fixtures.assert_json("local_settings", &local);

    let mut s3 = S3Settings::default();
    s3.aws_access_key = Some("access".into());
    s3.aws_secret_key = Some("secret".into());
    s3.aws_region_name = Some("eu-west-1".into());
    s3.bucket_name = Some("bucket".into());
    s3.remote_folder_name = Some("folder".into());
    s3.force_path_style = true;
    s3.get_backup_configuration_script = Some(GetBackupConfigurationScript::new(
        "/bin/get-settings",
        Some("--s3".into()),
    ));
    fixtures.assert_json("s3_settings", &s3);
    s3.storage_class = Some(S3StorageClass::GlacierInstantRetrieval);
    fixtures.assert_json("s3_settings_storage_class", &s3);

    let mut glacier = GlacierSettings::default();
    glacier.vault_name = Some("vault".into());
    glacier.aws_session_token = Some("token".into());
    fixtures.assert_json("glacier_settings", &glacier);

    let mut azure = AzureSettings::default();
    azure.storage_container = Some("container".into());
    azure.account_name = Some("account".into());
    azure.sas_token = Some("sas".into());
    azure.disabled = true;
    fixtures.assert_json("azure_settings", &azure);

    let mut ftp = FtpSettings::default();
    ftp.url = Some("ftp://host/backups".into());
    ftp.user_name = Some("user".into());
    ftp.password = Some("password".into());
    fixtures.assert_json("ftp_settings", &ftp);

    let mut google = GoogleCloudSettings::default();
    google.bucket_name = Some("bucket".into());
    google.google_credentials_json = Some("{}".into());
    fixtures.assert_json("google_cloud_settings", &google);

    // Reading back what C# wrote gives the same values.
    let read: S3Settings =
        serde_json::from_str(fixtures.json("s3_settings_storage_class")).unwrap();
    assert_eq!(read, s3);
}
