//! ETL tasks of every type: add, update, reset and delete.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/Server/Etl/Raven/EtlTest.ts`
//! (canAddEtl, canAddEtlWithScript, canUpdateEtl, canResetEtlTask), `Sql/SqlTest.ts`
//! (canAddEtl, canResetEtlTask), `Olap/OlapTest.ts` (canSetupOlap),
//! `ElasticSearch/ElasticSearchTest.ts` (canSetupElasticSearch), `Queue/KafkaTest.ts`
//! (canSetupKafka) and `Queue/RabbitMqTest.ts` (canSetupRabbitMq), and (7.2) Snowflake and
//! Amazon SQS tasks set up the same way. Sessions are replaced by
//! raw document commands, and reading the task back by deleting it (the ongoing task info of
//! ETL tasks belongs to another area).
//!
//! ETL is a licensed feature: without a license the server answers with a
//! `LicenseLimitException`, and the tests stop after a note.

use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::documents::operations::backups::LocalSettings;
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
    AmazonSqsConnectionSettings, AmazonSqsCredentials, AzureQueueStorageConnectionSettings,
    EtlQueue, KafkaConnectionSettings, QueueBrokerType, QueueConnectionString,
    QueueEtlConfiguration, RabbitMqConnectionSettings,
};
use ravendb_client::documents::operations::etl::snowflake::{
    SnowflakeConnectionString, SnowflakeEtlConfiguration, SnowflakeEtlTable,
};
use ravendb_client::documents::operations::etl::sql::{
    SqlConnectionString, SqlEtlConfiguration, SqlEtlTable,
};
use ravendb_client::documents::operations::etl::{
    AddEtlOperation, AddEtlOperationResult, EtlConfiguration, RavenConnectionString,
    RavenEtlConfiguration, ResetEtlOperation, Transformation, UpdateEtlOperation,
};
use ravendb_client::documents::operations::ongoing_tasks::{
    DeleteOngoingTaskOperation, OngoingTaskType,
};
use ravendb_client::prelude::*;
use serde_json::json;
use std::time::{Duration, Instant};

/// How long a Raven ETL task may take to deliver a document. The Node.js tests wait 10 s; the
/// tests here run in parallel on one server, and a reset restarts the ETL process.
const DELIVERY_TIMEOUT: Duration = Duration::from_secs(30);

/// How many times `can_reset_raven_etl_task` resets the task, sharing [`DELIVERY_TIMEOUT`].
const RESET_ATTEMPTS: u32 = 3;

const SCRIPT: &str = "var userData = { UserId: id(this), Name: this.Name }; loadToTest(userData)";

/// Adds the ETL task. `Ok(None)` (after a note) when the server's license doesn't include
/// this kind of ETL.
async fn add<C: EtlConfiguration>(
    store: &DocumentStore,
    configuration: C,
) -> ravendb_client::Result<Option<AddEtlOperationResult>> {
    let etl_type = configuration.etl_type();
    match store
        .maintenance()
        .send(AddEtlOperation::new(configuration))
        .await
    {
        Ok(result) => Ok(Some(result)),
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping an ETL test: the server's license has no {etl_type} ETL");
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

async fn put_connection_string<C: ConnectionString>(
    store: &DocumentStore,
    connection_string: C,
) -> ravendb_client::Result<()> {
    let result = store
        .maintenance()
        .send(PutConnectionStringOperation::new(connection_string))
        .await?;
    assert!(result.raft_command_index > 0);
    Ok(())
}

async fn put_user(store: &DocumentStore, id: &str, name: &str) -> ravendb_client::Result<()> {
    let executor = store.request_executor(None)?;
    let document = json!({ "Name": name, "@metadata": { "@collection": "Users" } });
    let mut command = PutDocumentCommand::new(id, None, &document)?;
    executor.execute(&mut command, None).await
}

async fn exists(store: &DocumentStore, id: &str) -> ravendb_client::Result<bool> {
    let executor = store.request_executor(None)?;
    let mut command = GetDocumentsCommand::new(id);
    executor.execute(&mut command, None).await?;
    Ok(command
        .into_result()
        .is_some_and(|result| result.results.iter().any(|d| !d.is_null())))
}

/// Port of the Node.js tests' `waitForDocumentToReplicate`: whether `id` shows up in `store`
/// within `timeout`.
async fn wait_for_document(
    store: &DocumentStore,
    id: &str,
    timeout: Duration,
) -> ravendb_client::Result<bool> {
    let start = Instant::now();
    loop {
        if exists(store, id).await? {
            return Ok(true);
        }
        if start.elapsed() > timeout {
            return Ok(false);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn delete_document(store: &DocumentStore, id: &str) -> ravendb_client::Result<()> {
    let executor = store.request_executor(None)?;
    let mut command = ravendb_client::documents::commands::DeleteDocumentCommand::new(id, None);
    executor.execute(&mut command, None).await
}

/// Deletes the task, which must exist.
async fn delete_task(
    store: &DocumentStore,
    task_id: i64,
    task_type: OngoingTaskType,
) -> ravendb_client::Result<()> {
    let result = store
        .maintenance()
        .send(DeleteOngoingTaskOperation::new(task_id, task_type))
        .await?;
    assert_eq!(result.task_id, task_id);
    Ok(())
}

/// A source database with `users/1`, a destination database, and the connection string
/// `toDst` from the source to the destination (the Node.js tests' setup).
struct RavenEtlSetup {
    src_db: ravendb_test_driver::TestDatabase,
    dst_db: ravendb_test_driver::TestDatabase,
    src: DocumentStore,
    dst: DocumentStore,
}

impl RavenEtlSetup {
    async fn new() -> TestResult<Self> {
        let src_db = ravendb_test_driver::database().await?;
        let dst_db = ravendb_test_driver::database().await?;
        let src = src_db.store()?;
        let dst = dst_db.store()?;
        put_user(&src, "users/1", "Marcin").await?;
        put_connection_string(
            &src,
            RavenConnectionString::new("toDst", dst_db.name(), [dst_db.server_url()]),
        )
        .await?;
        Ok(Self {
            src_db,
            dst_db,
            src,
            dst,
        })
    }

    async fn close(self) -> TestResult {
        self.src.close().await;
        self.dst.close().await;
        self.src_db.delete().await?;
        self.dst_db.delete().await?;
        Ok(())
    }
}

type TestResult<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn raven_etl(script: Transformation) -> RavenEtlConfiguration {
    RavenEtlConfiguration::new("etlToDst", "toDst", [script])
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_add_raven_etl() -> TestResult {
    let setup = RavenEtlSetup::new().await?;
    let etl = raven_etl(Transformation::for_all_documents("Script #1", None));
    let Some(result) = add(&setup.src, etl).await? else {
        return setup.close().await;
    };
    assert!(result.raft_command_index > 0);
    assert!(result.task_id > 0);
    assert!(wait_for_document(&setup.dst, "users/1", DELIVERY_TIMEOUT).await?);

    delete_task(&setup.src, result.task_id, OngoingTaskType::RavenEtl).await?;
    setup.close().await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_add_raven_etl_with_script() -> TestResult {
    let setup = RavenEtlSetup::new().await?;
    let etl = raven_etl(Transformation::new(
        "Script #1",
        "loadToUsers(this);",
        ["Users"],
    ));
    let Some(result) = add(&setup.src, etl).await? else {
        return setup.close().await;
    };
    assert!(result.raft_command_index > 0);
    assert!(result.task_id > 0);
    assert!(wait_for_document(&setup.dst, "users/1", DELIVERY_TIMEOUT).await?);
    setup.close().await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_update_raven_etl() -> TestResult {
    let setup = RavenEtlSetup::new().await?;
    let mut etl = raven_etl(Transformation::new(
        "Script #1",
        "loadToUsers(this);",
        ["Users"],
    ));
    let Some(result) = add(&setup.src, etl.clone()).await? else {
        return setup.close().await;
    };
    assert!(wait_for_document(&setup.dst, "users/1", DELIVERY_TIMEOUT).await?);

    // Now the task takes cars only.
    etl.transforms[0].collections = vec!["Cars".into()];
    etl.transforms[0].script = Some("loadToCars(this);".into());
    let update = setup
        .src
        .maintenance()
        .send(UpdateEtlOperation::new(result.task_id, etl))
        .await?;
    assert!(update.raft_command_index > 0);
    assert!(update.task_id > result.task_id);

    // This document must not be sent.
    put_user(&setup.src, "users/2", "John").await?;
    assert!(!wait_for_document(&setup.dst, "users/2", Duration::from_secs(4)).await?);

    delete_task(&setup.src, update.task_id, OngoingTaskType::RavenEtl).await?;
    setup.close().await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_reset_raven_etl_task() -> TestResult {
    let setup = RavenEtlSetup::new().await?;
    let etl = raven_etl(Transformation::for_all_documents("Script Q&A", None));
    let Some(result) = add(&setup.src, etl).await? else {
        return setup.close().await;
    };
    assert!(result.task_id > 0);
    assert!(wait_for_document(&setup.dst, "users/1", DELIVERY_TIMEOUT).await?);

    // Unlike the Node.js test, which never saves its delete, the copy is really gone: only a
    // reset brings it back.
    delete_document(&setup.dst, "users/1").await?;
    assert!(!exists(&setup.dst, "users/1").await?);

    // The task saves how far it got after the destination has the document, so a reset that
    // reaches the server before that save can be undone by it, and users/1 is never sent
    // again (seen once in CI). C#'s reset tests wait for the batch to finish through
    // server-side hooks a client doesn't have; this test resets again when users/1 doesn't
    // come back, by which time the save is done.
    let mut sent_again = false;
    for _ in 0..RESET_ATTEMPTS {
        setup
            .src
            .maintenance()
            .send(ResetEtlOperation::new("etlToDst", "Script Q&A"))
            .await?;
        if wait_for_document(&setup.dst, "users/1", DELIVERY_TIMEOUT / RESET_ATTEMPTS).await? {
            sent_again = true;
            break;
        }
    }
    assert!(sent_again, "the reset task didn't send users/1 again");
    setup.close().await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_add_update_and_reset_sql_etl() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1", "Marcin").await?;
    put_connection_string(
        &store,
        SqlConnectionString::new(
            "toDst",
            "hostname=localhost;user=root;password=",
            "MySql.Data.MySqlClient",
        ),
    )
    .await?;

    let script =
        Transformation::for_all_documents("Script Q&A", Some("loadToOrders(this);".into()));
    let mut etl = SqlEtlConfiguration::new("etlToDst", "toDst", [script]);
    etl.sql_tables = vec![SqlEtlTable::new("Users", "Id")];
    let Some(result) = add(&store, etl.clone()).await? else {
        store.close().await;
        return Ok(db.delete().await?);
    };
    assert!(result.raft_command_index > 0);
    assert!(result.task_id > 0);

    etl.command_timeout = Some(30);
    let update = store
        .maintenance()
        .send(UpdateEtlOperation::new(result.task_id, etl))
        .await?;
    assert!(update.task_id > result.task_id);

    // There is no SQL server: only the reset itself is checked.
    store
        .maintenance()
        .send(ResetEtlOperation::new("etlToDst", "Script Q&A"))
        .await?;

    delete_task(&store, update.task_id, OngoingTaskType::SqlEtl).await?;
    store.close().await;
    db.delete().await?;
    Ok(())
}

/// Puts the connection string, adds the task, updates it and deletes it.
async fn setup_add_update_delete<C, S>(
    connection_string: S,
    etl: C,
    task_type: OngoingTaskType,
    update: impl FnOnce(&mut C),
) -> TestResult
where
    C: EtlConfiguration,
    S: ConnectionString,
{
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_connection_string(&store, connection_string).await?;
    let mut etl = etl;
    if let Some(result) = add(&store, etl.clone()).await? {
        assert!(result.raft_command_index > 0);
        assert!(result.task_id > 0);
        update(&mut etl);
        let updated = store
            .maintenance()
            .send(UpdateEtlOperation::new(result.task_id, etl))
            .await?;
        assert!(updated.task_id > result.task_id);
        delete_task(&store, updated.task_id, task_type).await?;
    }
    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_setup_olap_etl() -> TestResult {
    let mut etl = OlapEtlConfiguration::new(
        "olap",
        "o1",
        [Transformation::new("Script #1", SCRIPT, ["Orders"])],
    );
    etl.run_frequency = Some("0 * * * *".into());
    setup_add_update_delete(
        OlapConnectionString::local("o1", LocalSettings::new("/tmp/olap")),
        etl,
        OngoingTaskType::OlapEtl,
        |etl| etl.custom_partition_value = Some("2024".into()),
    )
    .await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_setup_elastic_search_etl() -> TestResult {
    let mut etl = ElasticSearchEtlConfiguration::new(
        "elastic",
        "e1",
        [Transformation::new("Script #1", SCRIPT, ["Orders"])],
    );
    etl.elastic_indexes = vec![ElasticSearchIndex::new("test", "UserId")];
    setup_add_update_delete(
        ElasticSearchConnectionString::new("e1", ["https://127.0.0.1:8080"]),
        etl,
        OngoingTaskType::ElasticSearchEtl,
        |etl| etl.elastic_indexes[0].insert_only_mode = true,
    )
    .await
}

fn queue_etl(connection_string_name: &str, broker_type: QueueBrokerType) -> QueueEtlConfiguration {
    let mut etl = QueueEtlConfiguration::new(
        "queue",
        connection_string_name,
        [Transformation::new("Script #1", SCRIPT, ["Orders"])],
    );
    etl.broker_type = broker_type;
    etl
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_setup_kafka_etl() -> TestResult {
    setup_add_update_delete(
        QueueConnectionString::kafka("k1", KafkaConnectionSettings::new("localhost:9092")),
        queue_etl("k1", QueueBrokerType::Kafka),
        OngoingTaskType::QueueEtl,
        |etl| etl.queues = vec![EtlQueue::new("test", true)],
    )
    .await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_setup_rabbit_mq_etl() -> TestResult {
    setup_add_update_delete(
        QueueConnectionString::rabbit_mq(
            "r1",
            RabbitMqConnectionSettings::new("amqp://guest:guest@localhost:5672/"),
        ),
        queue_etl("r1", QueueBrokerType::RabbitMq),
        OngoingTaskType::QueueEtl,
        |etl| etl.skip_automatic_queue_declaration = true,
    )
    .await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_setup_azure_queue_storage_etl() -> TestResult {
    setup_add_update_delete(
        QueueConnectionString::azure_queue_storage(
            "a1",
            AzureQueueStorageConnectionSettings::with_connection_string(
                "DefaultEndpointsProtocol=https;AccountName=acc;AccountKey=a2V5;EndpointSuffix=core.windows.net",
            ),
        ),
        queue_etl("a1", QueueBrokerType::AzureQueueStorage),
        OngoingTaskType::QueueEtl,
        |etl| etl.queues = vec![EtlQueue::new("test", false)],
    )
    .await
}

// 7.2: Snowflake ETL and the Amazon SQS queue broker. No Snowflake account or broker runs;
// the tasks are only stored. The Snowflake configuration follows the Java client's
// `SnowflakeEtlTest` (MIT). A 7.2.11 server has no Azure Service Bus ETL (it fails to start
// the process with "Unknown broker type"); that broker is a queue sink source there.

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_setup_snowflake_etl() -> TestResult {
    let mut etl = SnowflakeEtlConfiguration::new(
        "snowflake",
        "s1",
        [Transformation::new(
            "Script #1",
            "loadToOrders(this)",
            ["Orders"],
        )],
    );
    etl.command_timeout = Some(30);
    etl.snowflake_tables = vec![SnowflakeEtlTable::new("Orders", "Id")];
    setup_add_update_delete(
        SnowflakeConnectionString::new("s1", "account=acc;user=usr;password=pwd;db=Orders"),
        etl,
        OngoingTaskType::SnowflakeEtl,
        |etl| etl.snowflake_tables[0].insert_only_mode = true,
    )
    .await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_setup_amazon_sqs_etl() -> TestResult {
    setup_add_update_delete(
        QueueConnectionString::amazon_sqs(
            "sqs1",
            AmazonSqsConnectionSettings::with_basic(AmazonSqsCredentials::new(
                "access",
                "secret",
                "us-east-1",
            )),
        ),
        queue_etl("sqs1", QueueBrokerType::AmazonSqs),
        OngoingTaskType::QueueEtl,
        |etl| etl.queues = vec![EtlQueue::new("test", false)],
    )
    .await
}
