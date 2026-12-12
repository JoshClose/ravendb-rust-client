//! Connection strings of every type: put, get (all, or by name and type) and remove.
//!
//! Ported from the Node.js client's tests (MIT):
//! `test/Ported/Documents/Operations/ConnectionStringsTest.ts` ("canCreateGetAndDeleteConnectionStrings"
//! and "canStoreElasticSearchEncodedApiKey"). The other tests cover the types that file
//! doesn't (Azure Queue Storage, cloud OLAP destinations, authentication).
//!
//! Connection strings need no license.

use ravendb_client::documents::operations::backups::{FtpSettings, LocalSettings, S3Settings};
use ravendb_client::documents::operations::connection_strings::{
    ConnectionStringType, GetConnectionStringsOperation, GetConnectionStringsResult,
    PutConnectionStringOperation, RemoveConnectionStringOperation,
};
use ravendb_client::documents::operations::etl::RavenConnectionString;
use ravendb_client::documents::operations::etl::elastic_search::{
    ApiKeyAuthentication, Authentication, BasicAuthentication, ElasticSearchConnectionString,
};
use ravendb_client::documents::operations::etl::olap::OlapConnectionString;
use ravendb_client::documents::operations::etl::queue::{
    AzureQueueStorageConnectionSettings, EntraId, KafkaConnectionSettings, QueueBrokerType,
    QueueConnectionString, RabbitMqConnectionSettings,
};
use ravendb_client::documents::operations::etl::sql::SqlConnectionString;
use ravendb_client::prelude::*;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

async fn get(
    store: &DocumentStore,
    name: &str,
    connection_string_type: ConnectionStringType,
) -> ravendb_client::Result<GetConnectionStringsResult> {
    store
        .maintenance()
        .send(GetConnectionStringsOperation::by_name(
            name,
            connection_string_type,
        ))
        .await
}

fn count(result: &GetConnectionStringsResult) -> usize {
    result.raven_connection_strings.len()
        + result.sql_connection_strings.len()
        + result.olap_connection_strings.len()
        + result.elastic_search_connection_strings.len()
        + result.queue_connection_strings.len()
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_get_and_delete_connection_strings() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let maintenance = store.maintenance();

    let raven = RavenConnectionString::new("r1", "db1", ["http://localhost:8080"]);
    let sql = SqlConnectionString::new("s1", "test", "MySql.Data.MySqlClient");
    let elastic = ElasticSearchConnectionString::new("e1", ["http://127.0.0.1:8080"]);
    let kafka = QueueConnectionString::kafka("k1", KafkaConnectionSettings::new("localhost:9092"));
    let rabbit =
        QueueConnectionString::rabbit_mq("r1", RabbitMqConnectionSettings::new("localhost:888"));
    let olap = OlapConnectionString::new("o1");

    let put = maintenance
        .send(PutConnectionStringOperation::new(raven.clone()))
        .await?;
    assert!(put.raft_command_index > 0);
    let put = maintenance
        .send(PutConnectionStringOperation::new(sql.clone()))
        .await?;
    assert!(put.raft_command_index > 0);
    let put = maintenance
        .send(PutConnectionStringOperation::new(elastic.clone()))
        .await?;
    assert!(put.raft_command_index > 0);
    let put = maintenance
        .send(PutConnectionStringOperation::new(kafka))
        .await?;
    assert!(put.raft_command_index > 0);
    let put = maintenance
        .send(PutConnectionStringOperation::new(rabbit))
        .await?;
    assert!(put.raft_command_index > 0);
    let put = maintenance
        .send(PutConnectionStringOperation::new(olap))
        .await?;
    assert!(put.raft_command_index > 0);

    let all = maintenance
        .send(GetConnectionStringsOperation::new())
        .await?;
    assert_eq!(all.raven_connection_strings.len(), 1);
    assert_eq!(all.sql_connection_strings.len(), 1);
    assert_eq!(all.elastic_search_connection_strings.len(), 1);
    assert_eq!(all.queue_connection_strings.len(), 2);
    assert_eq!(all.olap_connection_strings.len(), 1);
    assert_eq!(all.raven_connection_strings["r1"], raven);
    assert_eq!(all.elastic_search_connection_strings["e1"], elastic);
    assert_eq!(
        all.queue_connection_strings["k1"].broker_type,
        QueueBrokerType::Kafka
    );
    assert_eq!(
        all.queue_connection_strings["r1"].broker_type,
        QueueBrokerType::RabbitMq
    );

    let raven_only = get(&store, "r1", ConnectionStringType::Raven).await?;
    assert_eq!(count(&raven_only), 1);
    assert_eq!(
        raven_only.raven_connection_strings["r1"]
            .database
            .as_deref(),
        Some("db1")
    );

    let sql_only = get(&store, "s1", ConnectionStringType::Sql).await?;
    assert_eq!(count(&sql_only), 1);
    let stored_sql = &sql_only.sql_connection_strings["s1"];
    assert_eq!(stored_sql.connection_string.as_deref(), Some("test"));
    assert!(stored_sql.factory_name.is_some());

    let olap_only = get(&store, "o1", ConnectionStringType::Olap).await?;
    assert_eq!(count(&olap_only), 1);
    assert!(olap_only.olap_connection_strings.contains_key("o1"));

    let removed = maintenance
        .send(RemoveConnectionStringOperation::new(stored_sql.clone()))
        .await?;
    assert!(removed.raft_command_index > 0);
    let after_delete = get(&store, "s1", ConnectionStringType::Sql).await?;
    assert_eq!(count(&after_delete), 0);

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_store_elastic_search_encoded_api_key() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let mut connection_string =
        ElasticSearchConnectionString::new("es-encoded", ["http://127.0.0.1:9200"]);
    let mut authentication = Authentication::default();
    authentication.api_key = Some(ApiKeyAuthentication::encoded("aWQ6c2VjcmV0"));
    connection_string.authentication = Some(authentication);
    store
        .maintenance()
        .send(PutConnectionStringOperation::new(connection_string))
        .await?;

    let result = get(&store, "es-encoded", ConnectionStringType::ElasticSearch).await?;
    let api_key = result.elastic_search_connection_strings["es-encoded"]
        .authentication
        .as_ref()
        .and_then(|a| a.api_key.clone())
        .expect("an API key");
    assert_eq!(api_key.encoded_api_key.as_deref(), Some("aWQ6c2VjcmV0"));
    assert_eq!(api_key.api_key_id, None);
    assert_eq!(api_key.api_key, None);

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn round_trips_every_queue_broker_and_destination() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let maintenance = store.maintenance();

    let mut kafka_settings = KafkaConnectionSettings::new("localhost:9092,localhost:9093");
    kafka_settings.connection_options = Some(
        [
            ("security.protocol".to_owned(), "SASL_SSL".to_owned()),
            ("sasl.password".to_owned(), "secret".to_owned()),
        ]
        .into(),
    );
    let queues = [
        QueueConnectionString::kafka("kafka", kafka_settings),
        QueueConnectionString::rabbit_mq(
            "rabbit",
            RabbitMqConnectionSettings::new("amqp://guest:guest@localhost:5672/"),
        ),
        QueueConnectionString::azure_queue_storage(
            "azure",
            AzureQueueStorageConnectionSettings::with_connection_string(
                "DefaultEndpointsProtocol=https;AccountName=acc;AccountKey=a2V5;EndpointSuffix=core.windows.net",
            ),
        ),
        QueueConnectionString::azure_queue_storage(
            "azure-entra",
            AzureQueueStorageConnectionSettings::with_entra_id(EntraId::new(
                "acc", "tenant", "client", "secret",
            )),
        ),
        QueueConnectionString::azure_queue_storage(
            "azure-passwordless",
            AzureQueueStorageConnectionSettings::passwordless("acc"),
        ),
    ];
    for queue in &queues {
        maintenance
            .send(PutConnectionStringOperation::new(queue.clone()))
            .await?;
    }

    let mut s3 = OlapConnectionString::new("olap-cloud");
    let mut s3_settings = S3Settings::default();
    s3_settings.bucket_name = Some("bucket".into());
    s3_settings.aws_region_name = Some("eu-west-1".into());
    s3_settings.aws_access_key = Some("access".into());
    s3_settings.aws_secret_key = Some("secret".into());
    s3_settings.remote_folder_name = Some("etl".into());
    s3.s3_settings = Some(s3_settings);
    let mut ftp = FtpSettings::default();
    ftp.url = Some("ftp://127.0.0.1:21/olap".into());
    ftp.user_name = Some("user".into());
    ftp.password = Some("password".into());
    s3.ftp_settings = Some(ftp);
    let local = OlapConnectionString::local("olap-local", LocalSettings::new("/tmp/olap"));
    maintenance
        .send(PutConnectionStringOperation::new(s3.clone()))
        .await?;
    maintenance
        .send(PutConnectionStringOperation::new(local.clone()))
        .await?;

    let mut elastic = ElasticSearchConnectionString::new("elastic", ["https://localhost:9200"]);
    let mut authentication = Authentication::default();
    authentication.basic = Some(BasicAuthentication::new("elastic", "password"));
    authentication.api_key = Some(ApiKeyAuthentication::new("id", "key"));
    elastic.authentication = Some(authentication);
    maintenance
        .send(PutConnectionStringOperation::new(elastic.clone()))
        .await?;

    let all = maintenance
        .send(GetConnectionStringsOperation::new())
        .await?;
    for queue in &queues {
        let name = queue.name.as_deref().unwrap();
        assert_eq!(&all.queue_connection_strings[name], queue, "{name}");
    }
    assert_eq!(all.olap_connection_strings["olap-cloud"], s3);
    assert_eq!(all.olap_connection_strings["olap-local"], local);
    assert_eq!(all.elastic_search_connection_strings["elastic"], elastic);

    // Each type is removed by its own name and type.
    for queue in queues {
        maintenance
            .send(RemoveConnectionStringOperation::new(queue))
            .await?;
    }
    maintenance
        .send(RemoveConnectionStringOperation::new(s3))
        .await?;
    maintenance
        .send(RemoveConnectionStringOperation::new(local))
        .await?;
    maintenance
        .send(RemoveConnectionStringOperation::new(elastic))
        .await?;
    let raven = RavenConnectionString::new("raven", "db1", ["http://localhost:8080"]);
    maintenance
        .send(PutConnectionStringOperation::new(raven.clone()))
        .await?;
    maintenance
        .send(RemoveConnectionStringOperation::new(raven))
        .await?;
    let all = maintenance
        .send(GetConnectionStringsOperation::new())
        .await?;
    assert_eq!(count(&all), 0, "{all:?}");

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reads_a_missing_connection_string_as_empty() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let result = get(&store, "missing", ConnectionStringType::Raven).await?;
    assert_eq!(count(&result), 0);
    let all = store
        .maintenance()
        .send(GetConnectionStringsOperation::new())
        .await?;
    assert_eq!(count(&all), 0);
    store.close().await;
    db.delete().await?;
    Ok(())
}
