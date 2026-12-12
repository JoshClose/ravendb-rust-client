//! The ongoing-task operations against a live server: `GetOngoingTaskInfoOperation` for each
//! task type, `ToggleOngoingTaskStateOperation`, `DeleteOngoingTaskOperation` and
//! `GetPullReplicationTasksInfoOperation`, and the database record's task fields.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/BackupsTest.ts` (the backup
//! task's info, by id and by name), `test/Ported/Server/Etl/Raven/EtlTest.ts`,
//! `Sql/SqlTest.ts`, `Olap/OlapTest.ts`, `ElasticSearch/ElasticSearchTest.ts` and
//! `Queue/KafkaTest.ts` (the ETL task's info and configuration),
//! `test/Ported/Subscriptions/SubscriptionsBasicTest.ts` (a subscription's info, disabled with
//! `ToggleOngoingTaskStateOperation`) and `test/Ported/Server/Replication/PullReplicationTest.ts`
//! (a hub's info). Subscriptions are created with a raw command, so these tests don't depend
//! on the subscriptions API.
//!
//! ETL and pull replication need a license; those tests skip (with a note) when the server
//! answers with a `LicenseLimitException`.

// Without `licensed-tests`, the imports and helpers only the licensed tests use are unused.
#![cfg_attr(not(feature = "licensed-tests"), allow(unused_imports, dead_code))]

use ravendb_client::documents::operations::backups::LocalSettings;
use ravendb_client::documents::operations::backups::{
    BackupConfiguration, BackupType, PeriodicBackupConfiguration, RetentionPolicy,
    UpdatePeriodicBackupOperation,
};
use ravendb_client::documents::operations::connection_strings::{
    ConnectionString, PutConnectionStringOperation,
};
use ravendb_client::documents::operations::etl::elastic_search::{
    ElasticSearchConnectionString, ElasticSearchEtlConfiguration, ElasticSearchIndex,
};
use ravendb_client::documents::operations::etl::olap::{
    OlapConnectionString, OlapEtlConfiguration,
};
use ravendb_client::documents::operations::etl::queue::{
    KafkaConnectionSettings, QueueBrokerType, QueueConnectionString, QueueEtlConfiguration,
};
use ravendb_client::documents::operations::etl::sql::{
    SqlConnectionString, SqlEtlConfiguration, SqlEtlTable,
};
use ravendb_client::documents::operations::etl::{
    AddEtlOperation, EtlConfiguration, RavenConnectionString, RavenEtlConfiguration, Transformation,
};
use ravendb_client::documents::operations::ongoing_tasks::{
    DeleteOngoingTaskOperation, GetOngoingTaskInfoOperation, GetPullReplicationTasksInfoOperation,
    OngoingTask, OngoingTaskState, OngoingTaskType, ToggleOngoingTaskStateOperation,
};
use ravendb_client::documents::operations::replication::PutPullReplicationAsHubOperation;
use ravendb_client::http::{RavenRequest, RequestBody, ServerNode};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::DatabaseRecord;
use ravendb_client::server_wide::operations::GetDatabaseRecordOperation;
use serde_json::json;
use std::time::Duration;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

const SCRIPT: &str = "var userData = { UserId: id(this), Name: this.Name }; loadToTest(userData)";

/// `Ok(None)` (after a note) when the server's license doesn't allow `feature`.
fn licensed<T>(
    result: ravendb_client::Result<T>,
    feature: &str,
) -> ravendb_client::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping a test: the server's license doesn't allow {feature}");
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

async fn info(
    store: &DocumentStore,
    task_id: i64,
    task_type: OngoingTaskType,
) -> ravendb_client::Result<Option<OngoingTask>> {
    store
        .maintenance()
        .send(GetOngoingTaskInfoOperation::new(task_id, task_type)?)
        .await
}

async fn record(store: &DocumentStore, database: &str) -> ravendb_client::Result<DatabaseRecord> {
    Ok(store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(database))
        .await?
        .expect("the test database exists")
        .record)
}

async fn put_connection_string<C: ConnectionString>(
    store: &DocumentStore,
    connection_string: C,
) -> ravendb_client::Result<()> {
    store
        .maintenance()
        .send(PutConnectionStringOperation::new(connection_string))
        .await?;
    Ok(())
}

/// Disables the task, checks the state the server reports, and enables it again.
async fn toggle(
    store: &DocumentStore,
    task_id: i64,
    task_type: OngoingTaskType,
) -> ravendb_client::Result<()> {
    for (disable, state) in [
        (true, OngoingTaskState::Disabled),
        (false, OngoingTaskState::Enabled),
    ] {
        let result = store
            .maintenance()
            .send(ToggleOngoingTaskStateOperation::new(
                task_id,
                task_type.clone(),
                disable,
            ))
            .await?
            .expect("a toggle result");
        assert!(result.raft_command_index > 0);
        let task = info(store, task_id, task_type.clone())
            .await?
            .expect("the task exists");
        assert_eq!(task.task_state(), &state, "{task_type} after toggling");
    }
    Ok(())
}

/// Deletes the task and checks that its info is gone.
async fn delete(
    store: &DocumentStore,
    task_id: i64,
    task_type: OngoingTaskType,
) -> ravendb_client::Result<()> {
    let result = store
        .maintenance()
        .send(DeleteOngoingTaskOperation::new(task_id, task_type.clone()))
        .await?;
    assert!(result.raft_command_index > 0);
    assert!(info(store, task_id, task_type).await?.is_none());
    Ok(())
}

// Needs a license: an unlicensed server refuses periodic backups.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn backup_task_info_toggle_and_delete() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let mut configuration = PeriodicBackupConfiguration::new(
        "myBackup",
        BackupConfiguration::local(BackupType::Backup, format!("/tmp/backups/{}", db.name())),
    );
    configuration.full_backup_frequency = Some("0 0 1 1 *".into());
    configuration.incremental_backup_frequency = Some("0 0 1 1 *".into());
    configuration.retention_policy = Some(RetentionPolicy::new(Duration::from_secs(90_000)));
    let task_id = store
        .maintenance()
        .send(UpdatePeriodicBackupOperation::new(configuration))
        .await?
        .task_id;

    let Some(OngoingTask::Backup(backup)) = info(&store, task_id, OngoingTaskType::Backup).await?
    else {
        panic!("expected a backup task");
    };
    assert_eq!(backup.task_id, task_id);
    assert_eq!(backup.task_type, OngoingTaskType::Backup);
    assert_eq!(backup.task_name.as_deref(), Some("myBackup"));
    assert_eq!(backup.task_state, OngoingTaskState::Enabled);
    assert_eq!(backup.backup_type, BackupType::Backup);
    assert_eq!(backup.backup_destinations, ["Local"]);
    assert_eq!(backup.full_backup_frequency.as_deref(), Some("0 0 1 1 *"));
    assert_eq!(
        backup
            .retention_policy
            .as_ref()
            .and_then(|r| r.minimum_backup_age_to_keep),
        Some(Duration::from_secs(90_000))
    );
    assert!(!backup.is_encrypted);
    assert!(!backup.has_cloud_backup);
    assert!(backup.responsible_node.is_some());

    // By name, as BackupsTest.ts reads it.
    let by_name = store
        .maintenance()
        .send(GetOngoingTaskInfoOperation::by_name(
            "myBackup",
            OngoingTaskType::Backup,
        ))
        .await?
        .expect("the task exists by name");
    assert_eq!(by_name.task_id(), task_id);
    assert_eq!(by_name.task_type(), OngoingTaskType::Backup);

    // The record holds the task, and serializing the record reads back the same.
    let record = record(&store, db.name()).await?;
    assert_eq!(record.periodic_backups.len(), 1);
    assert_eq!(record.periodic_backups[0].task_id, task_id);
    let json = serde_json::to_string(&record)?;
    assert_eq!(serde_json::from_str::<DatabaseRecord>(&json)?, record);

    toggle(&store, task_id, OngoingTaskType::Backup).await?;
    delete(&store, task_id, OngoingTaskType::Backup).await?;
    assert!(record_after_delete_is_empty(&store, db.name()).await?);

    store.close().await;
    db.delete().await?;
    Ok(())
}

async fn record_after_delete_is_empty(
    store: &DocumentStore,
    database: &str,
) -> ravendb_client::Result<bool> {
    let record = record(store, database).await?;
    Ok(record.periodic_backups.is_empty()
        && record.raven_etls.is_empty()
        && record.sql_etls.is_empty()
        && record.olap_etls.is_empty()
        && record.elastic_search_etls.is_empty()
        && record.queue_etls.is_empty()
        && record.hub_pull_replications.is_empty())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn missing_tasks_have_no_info() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    assert!(
        info(&store, 12_345, OngoingTaskType::Backup)
            .await?
            .is_none()
    );
    assert!(
        store
            .maintenance()
            .send(GetOngoingTaskInfoOperation::by_name(
                "nothing here",
                OngoingTaskType::RavenEtl,
            ))
            .await?
            .is_none()
    );
    store.close().await;
    db.delete().await?;
    Ok(())
}

/// Adds the ETL task and returns its id; `None` when the license doesn't allow it.
async fn add_etl<C: EtlConfiguration>(
    store: &DocumentStore,
    configuration: C,
) -> ravendb_client::Result<Option<i64>> {
    let etl_type = configuration.etl_type();
    let result = store
        .maintenance()
        .send(AddEtlOperation::new(configuration))
        .await;
    Ok(licensed(result, &format!("{etl_type} ETL"))?.map(|r| r.task_id))
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn etl_task_info_of_every_type() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let destination = ravendb_test_driver::database().await?;
    let store = db.store()?;

    put_connection_string(
        &store,
        RavenConnectionString::new("raven", destination.name(), [destination.server_url()]),
    )
    .await?;
    put_connection_string(
        &store,
        SqlConnectionString::new(
            "sql",
            "hostname=localhost;user=root;password=",
            "MySql.Data.MySqlClient",
        ),
    )
    .await?;
    put_connection_string(
        &store,
        OlapConnectionString::local("olap", LocalSettings::new("/tmp/olap")),
    )
    .await?;
    put_connection_string(
        &store,
        ElasticSearchConnectionString::new("elastic", ["https://127.0.0.1:8080"]),
    )
    .await?;
    put_connection_string(
        &store,
        QueueConnectionString::kafka("kafka", KafkaConnectionSettings::new("localhost:9092")),
    )
    .await?;

    let script = || Transformation::new("Script #1", SCRIPT, ["Users"]);
    // Port of EtlTest.ts canAddEtl: a Raven ETL task's info.
    let Some(raven) = add_etl(
        &store,
        RavenEtlConfiguration::new("etlToDst", "raven", [script()]),
    )
    .await?
    else {
        store.close().await;
        return Ok(());
    };
    let mut sql = SqlEtlConfiguration::new("sqlEtl", "sql", [script()]);
    sql.sql_tables = vec![SqlEtlTable::new("Users", "Id")];
    let sql = add_etl(&store, sql)
        .await?
        .expect("SQL ETL is licensed with Raven ETL");
    let mut olap = OlapEtlConfiguration::new("olapEtl", "olap", [script()]);
    olap.run_frequency = Some("0 * * * *".into());
    let olap = add_etl(&store, olap).await?.expect("OLAP ETL is licensed");
    let mut elastic = ElasticSearchEtlConfiguration::new("elasticEtl", "elastic", [script()]);
    elastic.elastic_indexes = vec![ElasticSearchIndex::new("test", "UserId")];
    let elastic = add_etl(&store, elastic)
        .await?
        .expect("Elasticsearch ETL is licensed");
    let mut kafka = QueueEtlConfiguration::new("kafkaEtl", "kafka", [script()]);
    kafka.broker_type = QueueBrokerType::Kafka;
    let kafka = add_etl(&store, kafka)
        .await?
        .expect("queue ETL is licensed");

    match info(&store, raven, OngoingTaskType::RavenEtl).await? {
        Some(OngoingTask::RavenEtl(task)) => {
            assert_eq!(task.task_id, raven);
            assert_eq!(task.task_type, OngoingTaskType::RavenEtl);
            assert_eq!(task.task_name.as_deref(), Some("etlToDst"));
            assert_eq!(task.task_state, OngoingTaskState::Enabled);
            assert!(task.responsible_node.is_some());
            assert_eq!(task.connection_string_name.as_deref(), Some("raven"));
            assert_eq!(
                task.destination_database.as_deref(),
                Some(destination.name())
            );
            let configuration = task.configuration.expect("a configuration");
            assert_eq!(configuration.transforms.len(), 1);
            assert_eq!(
                configuration.transforms[0].name.as_deref(),
                Some("Script #1")
            );
        }
        other => panic!("expected a Raven ETL task, got {other:?}"),
    }
    // Port of SqlTest.ts canGetTaskInfo.
    match info(&store, sql, OngoingTaskType::SqlEtl).await? {
        Some(OngoingTask::SqlEtl(task)) => {
            assert_eq!(task.task_name.as_deref(), Some("sqlEtl"));
            assert_eq!(task.connection_string_name.as_deref(), Some("sql"));
            let configuration = task.configuration.expect("a configuration");
            assert_eq!(configuration.transforms.len(), 1);
            assert_eq!(configuration.sql_tables.len(), 1);
        }
        other => panic!("expected a SQL ETL task, got {other:?}"),
    }
    // Port of OlapTest.ts canSetupOlap.
    match info(&store, olap, OngoingTaskType::OlapEtl).await? {
        Some(OngoingTask::OlapEtl(task)) => {
            assert_eq!(task.task_type, OngoingTaskType::OlapEtl);
            let configuration = task.configuration.expect("a configuration");
            assert_eq!(configuration.transforms.len(), 1);
            assert_eq!(configuration.run_frequency.as_deref(), Some("0 * * * *"));
        }
        other => panic!("expected an OLAP ETL task, got {other:?}"),
    }
    // Port of ElasticSearchTest.ts canSetupElasticSearch.
    match info(&store, elastic, OngoingTaskType::ElasticSearchEtl).await? {
        Some(OngoingTask::ElasticSearchEtl(task)) => {
            assert_eq!(task.connection_string_name.as_deref(), Some("elastic"));
            let configuration = task.configuration.expect("a configuration");
            assert_eq!(configuration.transforms.len(), 1);
            assert_eq!(configuration.elastic_indexes.len(), 1);
        }
        other => panic!("expected an Elasticsearch ETL task, got {other:?}"),
    }
    // Port of KafkaTest.ts canSetupKafka.
    match info(&store, kafka, OngoingTaskType::QueueEtl).await? {
        Some(OngoingTask::QueueEtl(task)) => {
            assert_eq!(task.task_type, OngoingTaskType::QueueEtl);
            assert_eq!(task.broker_type, QueueBrokerType::Kafka);
            let configuration = task.configuration.expect("a configuration");
            assert_eq!(configuration.broker_type, QueueBrokerType::Kafka);
            assert_eq!(configuration.transforms.len(), 1);
        }
        other => panic!("expected a queue ETL task, got {other:?}"),
    }

    // The record holds every task and connection string, typed, and reads back what it writes.
    let stored = record(&store, db.name()).await?;
    assert_eq!(stored.raven_etls.len(), 1);
    assert_eq!(stored.sql_etls.len(), 1);
    assert_eq!(stored.olap_etls.len(), 1);
    assert_eq!(stored.elastic_search_etls.len(), 1);
    assert_eq!(stored.queue_etls.len(), 1);
    assert!(stored.raven_connection_strings.contains_key("raven"));
    assert!(stored.sql_connection_strings.contains_key("sql"));
    assert!(stored.olap_connection_strings.contains_key("olap"));
    assert!(
        stored
            .elastic_search_connection_strings
            .contains_key("elastic")
    );
    assert!(stored.queue_connection_strings.contains_key("kafka"));
    let json = serde_json::to_string(&stored)?;
    assert_eq!(serde_json::from_str::<DatabaseRecord>(&json)?, stored);
    // Secrets stay out of Debug output, even nested in the record.
    assert!(!format!("{stored:?}").contains("user=root"));

    for (task_id, task_type) in [
        (raven, OngoingTaskType::RavenEtl),
        (sql, OngoingTaskType::SqlEtl),
        (olap, OngoingTaskType::OlapEtl),
        (elastic, OngoingTaskType::ElasticSearchEtl),
        (kafka, OngoingTaskType::QueueEtl),
    ] {
        toggle(&store, task_id, task_type.clone()).await?;
        delete(&store, task_id, task_type).await?;
    }
    assert!(record_after_delete_is_empty(&store, db.name()).await?);

    store.close().await;
    db.delete().await?;
    destination.delete().await?;
    Ok(())
}

/// `PUT /databases/{db}/subscriptions` with C#'s `SubscriptionCreationOptions` (a raw stand-in
/// for `store.subscriptions().create`).
struct CreateSubscription {
    name: String,
}

impl RavenCommand for CreateSubscription {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> ravendb_client::Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/subscriptions",
            node.url, node.database
        ))
        .with_body(RequestBody::json(&json!({
            "Name": self.name,
            "Query": "from Users",
            "ChangeVector": null,
            "MentorNode": null,
        }))?))
    }

    fn set_response(&mut self, _: Option<&[u8]>, _: bool) -> ravendb_client::Result<()> {
        Ok(())
    }

    fn into_result(self) {}
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn subscription_task_info_and_toggle() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let mut create = CreateSubscription {
        name: "users".into(),
    };
    store
        .request_executor(None)?
        .execute(&mut create, None)
        .await?;

    // Port of SubscriptionsBasicTest.ts: the subscription's info, then disabled.
    let task = store
        .maintenance()
        .send(GetOngoingTaskInfoOperation::by_name(
            "users",
            OngoingTaskType::Subscription,
        ))
        .await?;
    let Some(OngoingTask::Subscription(subscription)) = task else {
        panic!("expected a subscription, got {task:?}");
    };
    assert_eq!(subscription.task_type, OngoingTaskType::Subscription);
    assert_eq!(subscription.task_state, OngoingTaskState::Enabled);
    assert_eq!(subscription.subscription_name.as_deref(), Some("users"));
    assert_eq!(subscription.query.as_deref(), Some("from Users"));
    assert!(subscription.responsible_node.is_some());
    assert!(!subscription.disabled);
    let id = subscription.subscription_id;
    assert_eq!(subscription.task_id, id);

    store
        .maintenance()
        .send(ToggleOngoingTaskStateOperation::new(
            id,
            OngoingTaskType::Subscription,
            true,
        ))
        .await?;
    let Some(OngoingTask::Subscription(subscription)) =
        info(&store, id, OngoingTaskType::Subscription).await?
    else {
        panic!("expected a subscription");
    };
    assert!(subscription.disabled);
    assert_eq!(subscription.task_state, OngoingTaskState::Disabled);

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn hub_task_info_toggle_and_delete() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let Some(hub) = licensed(
        store
            .maintenance()
            .send(PutPullReplicationAsHubOperation::new("hub")?)
            .await,
        "pull replication",
    )?
    else {
        store.close().await;
        return Ok(());
    };

    // Hubs are read with GetPullReplicationTasksInfoOperation; reading one by id with
    // GetOngoingTaskInfoOperation is refused before anything is sent.
    assert!(
        GetOngoingTaskInfoOperation::new(hub.task_id, OngoingTaskType::PullReplicationAsHub)
            .is_err()
    );
    let hub_info = store
        .maintenance()
        .send(GetPullReplicationTasksInfoOperation::new(hub.task_id))
        .await?
        .expect("the hub exists");
    let definition = hub_info.definition.expect("a definition");
    assert_eq!(definition.name.as_deref(), Some("hub"));
    assert_eq!(definition.task_id, hub.task_id);
    assert!(!definition.disabled);
    assert!(hub_info.ongoing_tasks.is_empty());

    // Toggle the hub and read its state from the definition.
    for disable in [true, false] {
        store
            .maintenance()
            .send(ToggleOngoingTaskStateOperation::new(
                hub.task_id,
                OngoingTaskType::PullReplicationAsHub,
                disable,
            ))
            .await?;
        let definition = store
            .maintenance()
            .send(GetPullReplicationTasksInfoOperation::new(hub.task_id))
            .await?
            .and_then(|info| info.definition)
            .expect("the hub exists");
        assert_eq!(definition.disabled, disable);
    }

    store
        .maintenance()
        .send(DeleteOngoingTaskOperation::new(
            hub.task_id,
            OngoingTaskType::PullReplicationAsHub,
        ))
        .await?;
    assert!(record_after_delete_is_empty(&store, db.name()).await?);

    store.close().await;
    db.delete().await?;
    Ok(())
}
