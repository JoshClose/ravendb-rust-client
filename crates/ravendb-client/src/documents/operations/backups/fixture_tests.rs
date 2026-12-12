//! Checks the backup commands and DTOs against `tests/fixtures/ongoing_tasks/backups.json`,
//! captured from `RavenDB.Client` 7.2.11; the inputs of each case are repeated here.

// Fields are set one by one, as callers outside the crate must (`#[non_exhaustive]`).
#![allow(clippy::field_reassign_with_default)]

use super::sharding::{
    GetShardedPeriodicBackupStatusOperation, ShardedRestoreSettings, SingleShardRestoreSetting,
};
use super::*;
use crate::documents::operations::task_fixtures::{Fixtures, maintenance, server};
use crate::server_wide::operations::RestoreBackupOperation;
use chrono::{Duration as ChronoDuration, TimeZone, Utc};
use std::time::Duration;

const FIXTURES: &str = include_str!("../../../../tests/fixtures/ongoing_tasks/backups.json");

fn s3_with_script() -> S3Settings {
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
    s3
}

fn local_with_shard() -> LocalSettings {
    let mut local = LocalSettings::new("/tmp/backups");
    local.shard_number = Some(1);
    local
}

fn glacier() -> GlacierSettings {
    let mut glacier = GlacierSettings::default();
    glacier.vault_name = Some("vault".into());
    glacier.aws_session_token = Some("token".into());
    glacier
}

fn azure() -> AzureSettings {
    let mut azure = AzureSettings::default();
    azure.storage_container = Some("container".into());
    azure.account_name = Some("account".into());
    azure.sas_token = Some("sas".into());
    azure.disabled = true;
    azure
}

fn ftp() -> FtpSettings {
    let mut ftp = FtpSettings::default();
    ftp.url = Some("ftp://host/backups".into());
    ftp.user_name = Some("user".into());
    ftp.password = Some("password".into());
    ftp
}

fn google() -> GoogleCloudSettings {
    let mut google = GoogleCloudSettings::default();
    google.bucket_name = Some("bucket".into());
    google.google_credentials_json = Some("{}".into());
    google
}

/// C#'s `Full()` in the generator.
fn full() -> PeriodicBackupConfiguration {
    let mut task = PeriodicBackupConfiguration::default();
    task.name = Some("nightly".into());
    task.task_id = 12;
    task.disabled = true;
    task.mentor_node = Some("A".into());
    task.pin_to_mentor_node = true;
    task.backup_type = BackupType::Snapshot;
    task.backup_upload_mode = BackupUploadMode::DirectUpload;
    let mut snapshot = SnapshotSettings::default();
    snapshot.compression_algorithm = Some(SnapshotBackupCompressionAlgorithm::Deflate);
    snapshot.compression_level = CompressionLevel::SmallestSize;
    snapshot.exclude_indexes = true;
    task.snapshot_settings = Some(snapshot);
    task.backup_encryption_settings = Some(BackupEncryptionSettings::with_key("a2V5"));
    task.max_read_ops_per_second = Some(100);
    task.full_backup_frequency = Some("0 2 * * *".into());
    task.incremental_backup_frequency = Some("*/10 * * * *".into());
    task.retention_policy = Some(RetentionPolicy::new(Duration::from_secs(
        3 * 86_400 + 4 * 3600,
    )));
    task.created_at = Some(
        Utc.with_ymd_and_hms(2026, 12, 11, 10, 15, 30).unwrap()
            + ChronoDuration::nanoseconds(1_234_567 * 100),
    );
    task.local_settings = Some(LocalSettings::new("/tmp/backups"));
    let mut s3 = S3Settings::default();
    s3.bucket_name = Some("bucket".into());
    s3.aws_region_name = Some("us-east-1".into());
    s3.storage_class = Some(S3StorageClass::Standard);
    task.s3_settings = Some(s3);
    let mut glacier = GlacierSettings::default();
    glacier.vault_name = Some("vault".into());
    task.glacier_settings = Some(glacier);
    let mut azure = AzureSettings::default();
    azure.storage_container = Some("container".into());
    task.azure_settings = Some(azure);
    let mut ftp = FtpSettings::default();
    ftp.url = Some("ftp://host".into());
    task.ftp_settings = Some(ftp);
    let mut google = GoogleCloudSettings::default();
    google.bucket_name = Some("gcs".into());
    task.google_cloud_settings = Some(google);
    task
}

/// Asserts that `T` reads the `json` case and writes back exactly the `expected` value.
fn reads_as<T>(fixtures: &Fixtures, case: &str, expected: &T)
where
    T: serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let read: T = serde_json::from_str(fixtures.json(case)).unwrap();
    assert_eq!(&read, expected, "{case}");
}

fn settings_serialize_like_csharp(fixtures: &Fixtures) {
    // What the commands send: C#'s default serializer.
    fixtures.assert_json("local_settings_serialized", &local_with_shard());
    let mut s3 = s3_with_script();
    s3.storage_class = Some(S3StorageClass::GlacierInstantRetrieval);
    fixtures.assert_json("s3_settings_serialized", &s3);
    let mut bucket_only = S3Settings::default();
    bucket_only.bucket_name = Some("bucket".into());
    fixtures.assert_json("s3_settings_no_storage_class_serialized", &bucket_only);
    fixtures.assert_json("glacier_settings_serialized", &glacier());
    fixtures.assert_json("azure_settings_serialized", &azure());
    fixtures.assert_json("ftp_settings_serialized", &ftp());
    fixtures.assert_json("google_cloud_settings_serialized", &google());

    // What the server writes (C#'s ToJson) reads to the same values.
    reads_as(fixtures, "local_settings", &local_with_shard());
    reads_as(fixtures, "s3_settings", &s3_with_script());
    reads_as(fixtures, "s3_settings_storage_class", &s3);
    reads_as(fixtures, "glacier_settings", &glacier());
    reads_as(fixtures, "azure_settings", &azure());
    reads_as(fixtures, "ftp_settings", &ftp());
    reads_as(fixtures, "google_cloud_settings", &google());
}

fn configurations_serialize_like_csharp(fixtures: &Fixtures) {
    fixtures.assert_json("periodic_backup_full_serialized", &full());
    fixtures.assert_json(
        "periodic_backup_default_serialized",
        &PeriodicBackupConfiguration::default(),
    );
    fixtures.assert_json(
        "backup_configuration_serialized",
        &BackupConfiguration::local(BackupType::Backup, "/tmp/b"),
    );
    fixtures.assert_json("snapshot_settings_default", &SnapshotSettings::default());
    fixtures.assert_json(
        "retention_policy",
        &RetentionPolicy::new(Duration::from_secs(90 * 60)),
    );
    fixtures.assert_json(
        "backup_encryption_settings_default",
        &BackupEncryptionSettings::default(),
    );
    // The server's form (ToJson) reads to the same values.
    reads_as(fixtures, "periodic_backup_full", &full());
    reads_as(
        fixtures,
        "periodic_backup_default",
        &PeriodicBackupConfiguration::default(),
    );
    reads_as(
        fixtures,
        "restore_local_to_json",
        &RestoreBackupConfiguration::new("restored", "/tmp/b"),
    );
}

fn requests_match_csharp(fixtures: &Fixtures) {
    fixtures.check(
        "update_periodic_backup",
        &maintenance(UpdatePeriodicBackupOperation::new(full())),
    );
    let mut local = PeriodicBackupConfiguration::new(
        "local",
        BackupConfiguration::local(BackupType::Backup, "/tmp/backups/db"),
    );
    local.full_backup_frequency = Some("0 2 * * *".into());
    fixtures.check(
        "update_periodic_backup_local",
        &maintenance(UpdatePeriodicBackupOperation::new(local)),
    );
    // C#'s null checks have no Rust counterpart: the types rule null out.
    assert!(
        fixtures
            .error("update_periodic_backup_null")
            .starts_with("ArgumentNullException")
    );

    fixtures.check(
        "start_backup_full",
        &maintenance(StartBackupOperation::new(true, 12)),
    );
    fixtures.check(
        "start_backup_incremental",
        &maintenance(StartBackupOperation::new(false, 13)),
    );

    fixtures.check(
        "backup_operation",
        &maintenance(
            BackupOperation::new(BackupConfiguration::local(
                BackupType::Backup,
                "/tmp/backups/one-time",
            ))
            .unwrap(),
        ),
    );
    fixtures.check(
        "backup_operation_full",
        &maintenance(BackupOperation::from_periodic(full()).unwrap()),
    );
    let mut disabled = BackupConfiguration::local(BackupType::Backup, "/x");
    disabled.local_settings.as_mut().unwrap().disabled = true;
    let error = BackupOperation::new(disabled.clone()).unwrap_err();
    assert!(matches!(error, crate::Error::InvalidOperation { .. }));
    assert_eq!(
        format!("InvalidOperationException: {error}"),
        fixtures.error("backup_operation_no_destination")
    );
    let mut periodic = PeriodicBackupConfiguration::default();
    periodic.configuration = disabled;
    assert!(BackupOperation::from_periodic(periodic).is_err());
    assert!(
        fixtures
            .error("backup_operation_null")
            .starts_with("ArgumentNullException")
    );

    fixtures.check(
        "delay_backup",
        &maintenance(DelayBackupOperation::new(5, Duration::from_secs(30 * 60))),
    );
    fixtures.check(
        "delay_backup_days",
        &maintenance(DelayBackupOperation::new(
            6,
            Duration::from_millis(86_400_000 + 1500),
        )),
    );

    fixtures.check(
        "get_periodic_backup_status",
        &maintenance(GetPeriodicBackupStatusOperation::new(12)),
    );
    fixtures.check(
        "get_sharded_periodic_backup_status",
        &maintenance(GetShardedPeriodicBackupStatusOperation::new(12)),
    );

    fixtures.check(
        "restore_local",
        &server(RestoreBackupOperation::new(
            RestoreBackupConfiguration::new("restored", "/tmp/backups/db"),
        )),
    );
    let mut restore = RestoreBackupConfiguration::new("restored", "/tmp/backups/db");
    restore.last_file_name_to_restore = Some("2026-12-11-10-15-30.ravendb-full-backup".into());
    restore.data_directory = Some("/data/restored".into());
    restore.encryption_key = Some("a2V5".into());
    restore.disable_ongoing_tasks = true;
    restore.skip_indexes = true;
    restore.max_read_ops_per_second = Some(50);
    let mut encryption = BackupEncryptionSettings::with_database_key();
    encryption.key = Some("a2V5".into());
    restore.backup_encryption_settings = Some(encryption);
    let mut shard0 = SingleShardRestoreSetting::new(0, "A", "shard0");
    shard0.last_file_name_to_restore = Some("f0".into());
    restore.shard_restore_settings = Some(ShardedRestoreSettings::new([
        shard0,
        SingleShardRestoreSetting::new(1, "B", "shard1"),
    ]));
    fixtures.check(
        "restore_local_full",
        &server(RestoreBackupOperation::on_node(restore, "B")),
    );
    let mut s3 = S3Settings::default();
    s3.bucket_name = Some("bucket".into());
    s3.aws_access_key = Some("a".into());
    s3.aws_secret_key = Some("s".into());
    s3.aws_region_name = Some("eu-west-1".into());
    s3.remote_folder_name = Some("db".into());
    fixtures.check(
        "restore_s3",
        &server(RestoreBackupOperation::new(
            RestoreFromS3Configuration::new("restored", s3),
        )),
    );
    let mut azure = AzureSettings::default();
    azure.storage_container = Some("container".into());
    azure.account_name = Some("acc".into());
    azure.account_key = Some("key".into());
    fixtures.check(
        "restore_azure",
        &server(RestoreBackupOperation::new(
            RestoreFromAzureConfiguration::new("restored", azure),
        )),
    );
    fixtures.check(
        "restore_google_cloud",
        &server(RestoreBackupOperation::new(
            RestoreFromGoogleCloudConfiguration::new("restored", google()),
        )),
    );
    assert!(
        fixtures
            .error("restore_null")
            .starts_with("ArgumentNullException")
    );
}

fn statuses_read_like_csharp_writes_them(fixtures: &Fixtures) {
    let status: PeriodicBackupStatus =
        serde_json::from_str(fixtures.json("periodic_backup_status")).unwrap();
    let at = Utc.with_ymd_and_hms(2026, 12, 11, 10, 15, 30).unwrap();
    assert_eq!(status.task_id, 12);
    assert_eq!(status.backup_type, BackupType::Backup);
    assert!(status.is_full);
    assert_eq!(status.node_tag.as_deref(), Some("A"));
    assert_eq!(status.last_full_backup, Some(at));
    let local = status.local_backup.as_ref().unwrap();
    assert_eq!(local.backup_directory.as_deref(), Some("/tmp/backups"));
    assert_eq!(local.full_backup_duration_in_ms, Some(12));
    let s3 = status.upload_to_s3.as_ref().unwrap();
    assert!(s3.skipped);
    assert_eq!(s3.upload_progress.upload_state, UploadState::PendingUpload);
    assert_eq!(s3.upload_progress.upload_type, UploadType::Regular);
    assert!(status.upload_to_azure.is_none());
    assert_eq!(status.last_raft_index.as_ref().unwrap().last_etag, Some(7));
    assert_eq!(status.version, 3);
    let error = status.error.as_ref().unwrap();
    assert_eq!(error.exception.as_deref(), Some("boom"));
    assert_eq!(error.at, Some(at + ChronoDuration::seconds(1)));
    assert_eq!(status.last_operation_id, Some(9));
    assert_eq!(
        status.end_time(),
        Some(at + ChronoDuration::milliseconds(100))
    );

    let progress: UploadProgress = serde_json::from_str(fixtures.json("upload_progress")).unwrap();
    assert_eq!(progress, UploadProgress::default());
}

#[test]
fn backups_match_csharp() {
    let fixtures = Fixtures::new(FIXTURES);
    settings_serialize_like_csharp(&fixtures);
    configurations_serialize_like_csharp(&fixtures);
    requests_match_csharp(&fixtures);
    statuses_read_like_csharp_writes_them(&fixtures);
    fixtures.assert_all_checked();
}
