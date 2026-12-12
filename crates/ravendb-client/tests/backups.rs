//! Periodic and one-time backups, backup status, and restore, against a live server. The
//! backups go to folders under `/tmp/backups` inside the server's container.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/BackupsTest.ts`
//! (canBackupDatabase, canBackupShardedDatabase, canSetupRetentionPolicy) and
//! `test/Ported/Issues/RavenDB_16367.ts` (canLockDatabase_Backup_Restore: a one-time backup
//! restored into a new database). Snapshot and encrypted backups need a license: without
//! one, those tests print a note and skip.

// Without `licensed-tests`, the imports and helpers only the licensed tests use are unused.
#![cfg_attr(not(feature = "licensed-tests"), allow(unused_imports, dead_code))]

use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::documents::operations::backups::sharding::GetShardedPeriodicBackupStatusOperation;
use ravendb_client::documents::operations::backups::{
    BackupConfiguration, BackupEncryptionSettings, BackupOperation, BackupResult, BackupType,
    DelayBackupOperation, EncryptionMode, GetPeriodicBackupStatusOperation,
    PeriodicBackupConfiguration, RestoreBackupConfiguration, RetentionPolicy, StartBackupOperation,
    StartBackupOperationResult, UpdatePeriodicBackupOperation, UpdatePeriodicBackupOperationResult,
};
use ravendb_client::documents::operations::{OperationHandle, OperationResult};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::{
    CreateDatabaseOperation, DatabaseRecordBuilder, DeleteDatabasesOperation,
    GetDatabaseRecordOperation, RestoreBackupOperation,
};
use serde_json::{Value, json};
use std::future::Future;
use std::time::{Duration, Instant};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

const TIMEOUT: Duration = Duration::from_secs(60);

/// A backup folder inside the server's container.
fn folder(name: &str) -> String {
    format!("/tmp/backups/{name}")
}

/// Port of the tests' `configureBackup`: a periodic backup task to a local folder, with a
/// full backup once a year (so it runs only when started).
fn yearly(backup_type: BackupType, folder_path: &str) -> PeriodicBackupConfiguration {
    let mut configuration = PeriodicBackupConfiguration::new(
        "myBackup",
        BackupConfiguration::local(backup_type, folder_path),
    );
    configuration.full_backup_frequency = Some("0 0 1 1 *".into());
    configuration
}

/// Adds the task; `Ok(None)` (after a note) when the license doesn't allow it.
async fn add_task(
    store: &DocumentStore,
    configuration: PeriodicBackupConfiguration,
    what: &str,
) -> ravendb_client::Result<Option<UpdatePeriodicBackupOperationResult>> {
    match store
        .maintenance()
        .send(UpdatePeriodicBackupOperation::new(configuration))
        .await
    {
        Ok(result) => Ok(Some(result)),
        Err(Error::LicenseLimit { message, .. }) => {
            eprintln!(
                "skipping {what}: the server's license doesn't allow it ({})",
                message.lines().next().unwrap_or_default()
            );
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

async fn put_user(store: &DocumentStore, id: &str, name: &str) -> ravendb_client::Result<()> {
    let mut command = PutDocumentCommand::new(
        id,
        None,
        &json!({ "Name": name, "@metadata": { "@collection": "Users" } }),
    )?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
}

async fn load(
    store: &DocumentStore,
    database: &str,
    id: &str,
) -> ravendb_client::Result<Option<Value>> {
    let mut command = GetDocumentsCommand::new(id);
    store
        .request_executor(Some(database))?
        .execute(&mut command, None)
        .await?;
    Ok(command
        .into_result()
        .and_then(|r| r.results.into_iter().next())
        .filter(|d| !d.is_null()))
}

/// The periodic backup tasks in the database record.
async fn backup_tasks(
    store: &DocumentStore,
    database: &str,
) -> std::result::Result<Vec<PeriodicBackupConfiguration>, Box<dyn std::error::Error>> {
    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(database))
        .await?
        .ok_or("no database record")?;
    Ok(record.periodic_backups.clone())
}

/// Sends a backup or restore start until the server accepts it. While it is still assigning
/// the task a responsible node (the Node.js test waits for that with
/// `GetOngoingTaskInfoOperation`), or while another test's backup runs (an unlicensed server
/// runs one backup at a time: `BackupDelayException`), the server refuses it.
async fn until_accepted<T, F, Fut>(mut start: F) -> ravendb_client::Result<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = ravendb_client::Result<T>>,
{
    let started = Instant::now();
    loop {
        match start().await {
            Err(Error::Server { message, .. }) if started.elapsed() < TIMEOUT => {
                eprintln!(
                    "retrying a backup start: {}",
                    message.lines().next().unwrap_or_default()
                );
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            other => return other,
        }
    }
}

/// Starts a full backup of the task.
async fn start_full_backup(
    store: &DocumentStore,
    task_id: i64,
) -> ravendb_client::Result<OperationHandle> {
    until_accepted(|| async move {
        store
            .maintenance()
            .start(StartBackupOperation::new(true, task_id))
            .await
    })
    .await
}

/// Port of `waitForBackupStatus` (not sharded).
async fn wait_for_backup_status(
    store: &DocumentStore,
    task_id: i64,
) -> std::result::Result<
    ravendb_client::documents::operations::backups::PeriodicBackupStatus,
    Box<dyn std::error::Error>,
> {
    let started = Instant::now();
    loop {
        let result = store
            .maintenance()
            .send(GetPeriodicBackupStatusOperation::new(task_id))
            .await?;
        if let Some(status) = result.status.filter(|s| s.last_full_backup.is_some()) {
            return Ok(status);
        }
        if started.elapsed() > TIMEOUT {
            return Err("Unable to get expected backup status".into());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn backup_result(result: Option<OperationResult>) -> std::result::Result<BackupResult, String> {
    let result = result.ok_or("the backup has no result")?;
    BackupResult::from_operation_result(&result)
        .ok_or_else(|| format!("not a backup result: {result:?}"))
}

/// Port of `BackupsTest.canBackupDatabase` for one backup type.
async fn backs_up(store: &DocumentStore, database: &str, backup_type: BackupType) -> TestResult {
    let what = format!("a {backup_type} backup");
    let backup_folder = folder(&format!("{database}-{backup_type}"));
    let mut configuration = yearly(backup_type.clone(), &backup_folder);
    // Task names are unique in a database.
    configuration.name = Some(format!("myBackup {backup_type}"));
    let Some(task) = add_task(store, configuration, &what).await? else {
        return Ok(());
    };
    assert!(task.task_id > 0);

    let operation = start_full_backup(store, task.task_id).await?;
    assert!(operation.id() > 0);
    let result = backup_result(operation.wait_for_completion_with_timeout(TIMEOUT).await?)?;
    assert!(
        result
            .local_backup
            .backup_directory
            .as_deref()
            .is_some_and(|d| d.contains(database)),
        "{result:?}"
    );
    assert!(!result.messages().is_empty());
    // A logical backup exports the documents; a snapshot copies the storage instead, and
    // reports it as `snapshot_backup`.
    if backup_type == BackupType::Backup {
        assert!(result.smuggler.documents.read_count >= 1, "{result:?}");
    }
    assert_eq!(
        result.snapshot_backup.processed,
        backup_type == BackupType::Snapshot,
        "{result:?}"
    );

    let status = wait_for_backup_status(store, task.task_id).await?;
    assert_eq!(status.task_id, task.task_id);
    assert_eq!(status.backup_type, backup_type);
    assert!(status.is_full);
    assert!(status.last_full_backup.is_some());
    assert!(
        status
            .local_backup
            .as_ref()
            .and_then(|l| l.last_full_backup)
            .is_some()
    );
    assert!(
        status
            .local_backup
            .as_ref()
            .and_then(|l| l.backup_directory.as_deref())
            .is_some_and(|d| d.starts_with(&backup_folder))
    );
    assert!(!status.is_encrypted);
    assert!(
        status
            .last_raft_index
            .as_ref()
            .and_then(|r| r.last_full_backup_etag)
            .is_some_and(|etag| etag > 0)
    );
    assert_eq!(status.last_operation_id, Some(operation.id()));
    assert!(status.end_time().is_some());

    // `send` returns the operation id and the responsible node instead of a handle.
    let task_id = task.task_id;
    let started = StartBackupOperationResult::from(
        until_accepted(|| async move {
            store
                .maintenance()
                .send(StartBackupOperation::new(false, task_id))
                .await
        })
        .await?,
    );
    assert!(started.operation_id > operation.id());
    assert!(started.responsible_node.is_some());
    OperationHandle::new(
        store.request_executor(None)?,
        started.operation_id,
        started.responsible_node,
    )
    .wait_for_completion_with_timeout(TIMEOUT)
    .await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_back_up_a_database() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1", "John").await?;

    backs_up(&store, db.name(), BackupType::Backup).await?;
    // The Node.js test takes a snapshot, which needs a license.
    backs_up(&store, db.name(), BackupType::Snapshot).await?;

    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_update_and_read_a_periodic_backup() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let mut configuration = yearly(BackupType::Backup, &folder(db.name()));
    configuration.incremental_backup_frequency = Some("0 * * * *".into());
    configuration.retention_policy = Some(RetentionPolicy::new(Duration::from_secs(25 * 3600)));
    configuration.max_read_ops_per_second = Some(1000);
    configuration.disabled = true;
    let added = store
        .maintenance()
        .send(UpdatePeriodicBackupOperation::new(configuration.clone()))
        .await?;
    assert!(added.task_id > 0);
    assert!(added.raft_command_index > 0);

    let tasks = backup_tasks(&store, db.name()).await?;
    assert_eq!(tasks.len(), 1);
    let read = &tasks[0];
    assert_eq!(read.task_id, added.task_id);
    assert_eq!(read.name.as_deref(), Some("myBackup"));
    assert!(read.disabled);
    assert_eq!(read.full_backup_frequency.as_deref(), Some("0 0 1 1 *"));
    assert_eq!(
        read.incremental_backup_frequency.as_deref(),
        Some("0 * * * *")
    );
    assert_eq!(read.backup_type, BackupType::Backup);
    assert_eq!(read.max_read_ops_per_second, Some(1000));
    assert_eq!(
        read.local_settings.as_ref().unwrap().folder_path.as_deref(),
        Some(folder(db.name()).as_str())
    );
    assert_eq!(read.retention_policy, configuration.retention_policy);
    assert!(read.created_at.is_some());
    assert!(read.s3_settings.is_none());

    // Updating the task by its id replaces it.
    let mut update = read.clone();
    update.name = Some("renamed".into());
    update.incremental_backup_frequency = None;
    let updated = store
        .maintenance()
        .send(UpdatePeriodicBackupOperation::new(update))
        .await?;
    assert_eq!(updated.task_id, added.task_id);
    let tasks = backup_tasks(&store, db.name()).await?;
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].name.as_deref(), Some("renamed"));
    assert_eq!(tasks[0].incremental_backup_frequency, None);

    // A task that never ran has no status.
    let status = store
        .maintenance()
        .send(GetPeriodicBackupStatusOperation::new(added.task_id))
        .await?;
    assert!(status.status.is_none());

    store.close().await;
    Ok(())
}

/// Port of `BackupsTest.canSetupRetentionPolicy` (snapshot and encryption need a license).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_set_up_a_retention_policy() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let mut configuration = yearly(BackupType::Snapshot, &folder(db.name()));
    configuration.local_settings = None;
    configuration.disabled = true;
    configuration.backup_encryption_settings = Some(BackupEncryptionSettings::with_key(
        "QV2jJkHCPGwjbOiXuZDCNmyyj/GE4OH8OZlkg5jQPRI=",
    ));
    configuration.retention_policy = Some(RetentionPolicy::new(Duration::from_secs(25 * 3600)));
    if add_task(&store, configuration, "an encrypted snapshot backup")
        .await?
        .is_none()
    {
        store.close().await;
        return Ok(());
    }

    let tasks = backup_tasks(&store, db.name()).await?;
    let task = tasks
        .iter()
        .find(|t| t.name.as_deref() == Some("myBackup"))
        .ok_or("no task named myBackup")?;
    assert_eq!(
        task.retention_policy
            .as_ref()
            .and_then(|r| r.minimum_backup_age_to_keep),
        Some(Duration::from_secs(25 * 3600))
    );
    assert_eq!(task.backup_type, BackupType::Snapshot);
    assert_eq!(
        task.backup_encryption_settings
            .as_ref()
            .map(|e| e.encryption_mode.clone()),
        Some(EncryptionMode::UseProvidedKey)
    );

    store.close().await;
    Ok(())
}

/// Port of `RavenDB_16367.canLockDatabase_Backup_Restore` without the lock modes: a one-time
/// backup, restored into a new database.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_back_up_once_and_restore() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1", "HR").await?;

    let backup_folder = folder(&format!("{}-one-time", db.name()));
    let backup = BackupOperation::new(BackupConfiguration::local(
        BackupType::Backup,
        &backup_folder,
    ))?;
    let store_ref = &store;
    let operation = until_accepted(|| {
        let backup = backup.clone();
        async move { store_ref.maintenance().start(backup).await }
    })
    .await?;
    let result = backup_result(operation.wait_for_completion_with_timeout(TIMEOUT).await?)?;
    let backup_directory = result
        .local_backup
        .backup_directory
        .clone()
        .ok_or("the backup reported no directory")?;
    assert!(
        result
            .local_backup
            .file_name
            .as_deref()
            .is_some_and(|f| f.ends_with(".ravendb-full-backup")),
        "{result:?}"
    );

    let restored = format!("{}_restored", db.name());
    let outcome = async {
        let restore = store
            .maintenance()
            .server()
            .start(RestoreBackupOperation::new(
                RestoreBackupConfiguration::new(
                    &restored,
                    format!("{backup_folder}/{backup_directory}"),
                ),
            ))
            .await?;
        let result = restore.wait_for_completion_with_timeout(TIMEOUT).await?;
        let Some(OperationResult::Restore(result)) = result else {
            return Err(format!("not a restore result: {result:?}").into());
        };
        // One full backup file, restored logically (not from a snapshot).
        assert_eq!(result.files.file_count, 1, "{result:?}");
        assert!(result.snapshot_restore.skipped, "{result:?}");
        assert!(result.smuggler.documents.read_count >= 1, "{result:?}");
        assert!(!result.smuggler.messages.is_empty());
        let user = load(&store, &restored, "users/1")
            .await?
            .ok_or("users/1 was not restored")?;
        assert_eq!(user["Name"], "HR");
        TestResult::Ok(())
    }
    .await;
    store
        .maintenance()
        .server()
        .send(DeleteDatabasesOperation::new(&restored, true))
        .await?;
    outcome?;

    store.close().await;
    Ok(())
}

/// Port of `BackupsTest.canBackupShardedDatabase`.
// Needs a license: an unlicensed server refuses periodic backups.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_back_up_a_sharded_database() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let sharded = format!("{}_sharded", db.name());
    let record = DatabaseRecordBuilder::sharded(&sharded, |s| {
        s.orchestrator(|o| o.add_node("A"))?
            .add_shard(1, |t| t.add_node("A"))?
            .add_shard(2, |t| t.add_node("A"))
    })?;
    match store
        .maintenance()
        .server()
        .send(CreateDatabaseOperation::new(record)?)
        .await
    {
        Ok(_) => {}
        Err(Error::LicenseLimit { message, .. }) => {
            eprintln!(
                "skipping the sharded backup test: the license doesn't allow sharding ({})",
                message.lines().next().unwrap_or_default()
            );
            store.close().await;
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    }

    let outcome = async {
        let maintenance = store.maintenance().for_database(&sharded);
        let task = maintenance
            .send(UpdatePeriodicBackupOperation::new(yearly(
                BackupType::Backup,
                &folder(&sharded),
            )))
            .await?;

        // The status of a sharded database has its own operation.
        let error = maintenance
            .send(GetPeriodicBackupStatusOperation::new(task.task_id))
            .await
            .unwrap_err();
        assert!(
            error.to_string().starts_with("Database is sharded"),
            "{error}"
        );
        let error = store
            .maintenance()
            .send(GetShardedPeriodicBackupStatusOperation::new(task.task_id))
            .await
            .unwrap_err();
        assert!(
            error.to_string().starts_with("Database is not sharded"),
            "{error}"
        );

        let maintenance_ref = &maintenance;
        let task_id = task.task_id;
        let operation = until_accepted(|| async move {
            maintenance_ref
                .start(StartBackupOperation::new(true, task_id))
                .await
        })
        .await?;
        assert!(operation.id() > 0);
        operation.wait_for_completion_with_timeout(TIMEOUT).await?;

        // Port of waitForBackupStatus (sharded).
        let started = Instant::now();
        loop {
            let result = maintenance
                .send(GetShardedPeriodicBackupStatusOperation::new(task.task_id))
                .await?;
            let statuses = result.statuses.unwrap_or_default();
            if !statuses.is_empty()
                && statuses
                    .values()
                    .all(|s| s.as_ref().is_some_and(|s| s.last_full_backup.is_some()))
            {
                assert_eq!(statuses.keys().copied().collect::<Vec<_>>(), [1, 2]);
                break;
            }
            if started.elapsed() > TIMEOUT {
                return Err("Unable to get expected backup status".into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        TestResult::Ok(())
    }
    .await;
    store
        .maintenance()
        .server()
        .send(DeleteDatabasesOperation::new(&sharded, true))
        .await?;
    outcome?;

    store.close().await;
    Ok(())
}

/// Delaying needs a backup that is running when the request arrives (the backups here take
/// milliseconds), so this checks the server got the request: it answers that no such backup
/// runs.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn delaying_a_backup_that_is_not_running_fails() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let error = store
        .maintenance()
        .send(DelayBackupOperation::new(
            987_654,
            Duration::from_secs(30 * 60),
        ))
        .await
        .unwrap_err();
    match &error {
        Error::Server {
            type_name, message, ..
        } => {
            assert_eq!(type_name, "System.InvalidOperationException");
            assert!(
                message.contains("Fail to delay backup task with task id '987654'"),
                "{message}"
            );
        }
        other => panic!("unexpected error: {other:?}"),
    }

    store.close().await;
    Ok(())
}
