//! The connection string types and operations against `tests/fixtures/ongoing_tasks/
//! connection_strings.json`, captured from `RavenDB.Client` 7.2.11 (generator:
//! `ConnectionStrings.cs` and `Etl72.cs`).
//!
//! `{name}_serialized` is what the operations send (C#'s default serializer); `{name}_to_json`
//! is C#'s `ToJson()`, the form the server answers with, which must read back to the same
//! value.

use super::*;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::backups::{
    AzureSettings, FtpSettings, GetBackupConfigurationScript, GlacierSettings, GoogleCloudSettings,
    LocalSettings, S3Settings, S3StorageClass,
};
use crate::documents::operations::etl::RavenConnectionString;
use crate::documents::operations::etl::elastic_search::{
    ApiKeyAuthentication, Authentication, BasicAuthentication, CertificateAuthentication,
    ElasticSearchConnectionString,
};
use crate::documents::operations::etl::olap::OlapConnectionString;
use crate::documents::operations::etl::queue::{
    AzureQueueStorageConnectionSettings, EntraId, KafkaConnectionSettings, QueueConnectionString,
    RabbitMqConnectionSettings,
};
use crate::documents::operations::etl::sql::SqlConnectionString;
use crate::documents::operations::task_fixtures::{Fixtures, maintenance};
use crate::exceptions::Error;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::fmt::Debug;

const FIXTURES: &str =
    include_str!("../../../../tests/fixtures/ongoing_tasks/connection_strings.json");

fn some(value: &str) -> Option<String> {
    Some(value.to_owned())
}

pub(crate) fn raven() -> RavenConnectionString {
    RavenConnectionString::new(
        "raven-cs",
        "Northwind",
        ["http://127.0.0.1:8080", "http://127.0.0.1:8081"],
    )
}

pub(crate) fn sql() -> SqlConnectionString {
    SqlConnectionString::new(
        "sql-cs",
        "Server=localhost;Database=Orders;User Id=sa;Password=secret",
        "Microsoft.Data.SqlClient",
    )
}

fn olap_local() -> OlapConnectionString {
    OlapConnectionString::local("olap-cs", LocalSettings::new("/tmp/olap"))
}

fn olap_s3() -> OlapConnectionString {
    let mut olap = OlapConnectionString::new("olap-s3");
    olap.s3_settings = Some(S3Settings {
        bucket_name: some("bucket"),
        aws_region_name: some("eu-west-1"),
        aws_access_key: some("access"),
        aws_secret_key: some("secret"),
        remote_folder_name: some("etl"),
        ..S3Settings::default()
    });
    olap.ftp_settings = Some(FtpSettings {
        url: some("ftp://host/olap"),
        user_name: some("user"),
        password: some("password"),
        ..FtpSettings::default()
    });
    olap
}

fn olap_all() -> OlapConnectionString {
    let mut script = GetBackupConfigurationScript::new("bash", some("get-path.sh"));
    script.timeout_in_ms = 5000;
    let mut olap = OlapConnectionString::local(
        "olap-all",
        LocalSettings {
            disabled: true,
            get_backup_configuration_script: Some(script),
            ..LocalSettings::new("/tmp/olap")
        },
    );
    olap.s3_settings = Some(S3Settings {
        bucket_name: some("bucket"),
        custom_server_url: some("http://minio:9000"),
        force_path_style: true,
        storage_class: Some(S3StorageClass::StandardInfrequentAccess),
        aws_access_key: some("access"),
        aws_secret_key: some("secret"),
        aws_session_token: some("token"),
        aws_region_name: some("eu-west-1"),
        remote_folder_name: some("etl"),
        ..S3Settings::default()
    });
    olap.azure_settings = Some(AzureSettings {
        storage_container: some("container"),
        remote_folder_name: some("etl"),
        account_name: some("account"),
        account_key: some("key"),
        sas_token: some("sas"),
        ..AzureSettings::default()
    });
    olap.glacier_settings = Some(GlacierSettings {
        vault_name: some("vault"),
        aws_access_key: some("access"),
        aws_secret_key: some("secret"),
        aws_session_token: some("token"),
        aws_region_name: some("us-east-1"),
        remote_folder_name: some("etl"),
        ..GlacierSettings::default()
    });
    olap.google_cloud_settings = Some(GoogleCloudSettings {
        bucket_name: some("bucket"),
        remote_folder_name: some("etl"),
        google_credentials_json: some(r#"{"type":"service_account"}"#),
        ..GoogleCloudSettings::default()
    });
    olap.ftp_settings = Some(FtpSettings {
        url: some("ftps://host/olap"),
        user_name: some("user"),
        password: some("password"),
        certificate_as_base64: some("MIIB"),
        ..FtpSettings::default()
    });
    olap
}

fn elastic() -> ElasticSearchConnectionString {
    ElasticSearchConnectionString::new("elastic-cs", ["http://localhost:9200"])
}

fn elastic_authentication() -> ElasticSearchConnectionString {
    let mut elastic = ElasticSearchConnectionString::new(
        "elastic-auth",
        ["https://localhost:9200", "https://localhost:9201"],
    );
    elastic.authentication = Some(Authentication {
        basic: Some(BasicAuthentication::new("elastic", "password")),
        api_key: Some(ApiKeyAuthentication {
            encoded_api_key: some("encoded"),
            ..ApiKeyAuthentication::new("id", "key")
        }),
        certificate: Some(CertificateAuthentication::new(["MIIB"])),
    });
    elastic
}

fn kafka() -> QueueConnectionString {
    let mut settings = KafkaConnectionSettings::new("localhost:9092");
    settings.connection_options = Some(
        [
            ("security.protocol", "SASL_SSL"),
            ("sasl.password", "secret"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect(),
    );
    QueueConnectionString::kafka("kafka-cs", settings)
}

fn kafka_ssl() -> QueueConnectionString {
    let mut settings = KafkaConnectionSettings::new("localhost:9093");
    settings.connection_options = Some([("security.protocol".to_owned(), "SSL".to_owned())].into());
    QueueConnectionString::kafka("kafka-ssl", settings)
}

fn kafka_no_options() -> QueueConnectionString {
    let mut settings = KafkaConnectionSettings::new("localhost:9092");
    settings.use_raven_certificate = true;
    QueueConnectionString::kafka("kafka-plain", settings)
}

fn rabbitmq() -> QueueConnectionString {
    QueueConnectionString::rabbit_mq(
        "rabbit-cs",
        RabbitMqConnectionSettings::new("amqp://guest:guest@localhost:5672/"),
    )
}

fn azure_queue_storage() -> QueueConnectionString {
    QueueConnectionString::azure_queue_storage(
        "azure-cs",
        AzureQueueStorageConnectionSettings::with_connection_string(
            "DefaultEndpointsProtocol=https;AccountName=acc;AccountKey=key;EndpointSuffix=core.windows.net",
        ),
    )
}

fn azure_queue_storage_entra_id() -> QueueConnectionString {
    QueueConnectionString::azure_queue_storage(
        "azure-entra",
        AzureQueueStorageConnectionSettings::with_entra_id(EntraId::new(
            "acc", "tenant", "client", "secret",
        )),
    )
}

fn azure_queue_storage_passwordless() -> QueueConnectionString {
    QueueConnectionString::azure_queue_storage(
        "azure-passwordless",
        AzureQueueStorageConnectionSettings::passwordless("acc"),
    )
}

/// `{name}_serialized` is exactly what `value` serializes to, and both forms read back to
/// `value`. `unordered` compares as JSON values (for maps with several entries, which a
/// `HashMap` writes in any order).
pub(super) fn check_dto<T>(fixtures: &Fixtures, name: &str, value: &T, unordered: bool)
where
    T: serde::Serialize + DeserializeOwned + PartialEq + Debug,
{
    let serialized_case = format!("{name}_serialized");
    if unordered {
        let expected: Value = serde_json::from_str(fixtures.json(&serialized_case)).unwrap();
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            expected,
            "{serialized_case}"
        );
    } else {
        fixtures.assert_json(&serialized_case, value);
    }
    let serialized: T = serde_json::from_str(fixtures.json(&serialized_case)).unwrap();
    assert_eq!(&serialized, value, "{serialized_case}: read back");
    let to_json_case = format!("{name}_to_json");
    let to_json: T = serde_json::from_str(fixtures.json(&to_json_case)).unwrap();
    assert_eq!(&to_json, value, "{to_json_case}: read back");
}

#[test]
fn connection_strings_match_csharp() {
    let fixtures = Fixtures::new(FIXTURES);

    check_dto(&fixtures, "raven", &raven(), false);
    check_dto(&fixtures, "sql", &sql(), false);
    check_dto(&fixtures, "olap_local", &olap_local(), false);
    check_dto(&fixtures, "olap_s3", &olap_s3(), false);
    check_dto(&fixtures, "olap_all", &olap_all(), false);
    check_dto(&fixtures, "elastic", &elastic(), false);
    check_dto(
        &fixtures,
        "elastic_authentication",
        &elastic_authentication(),
        false,
    );
    check_dto(&fixtures, "kafka", &kafka(), true);
    check_dto(&fixtures, "kafka_no_options", &kafka_no_options(), false);
    check_dto(&fixtures, "rabbitmq", &rabbitmq(), false);
    check_dto(
        &fixtures,
        "azure_queue_storage",
        &azure_queue_storage(),
        false,
    );
    check_dto(
        &fixtures,
        "azure_queue_storage_entra_id",
        &azure_queue_storage_entra_id(),
        false,
    );
    check_dto(
        &fixtures,
        "azure_queue_storage_passwordless",
        &azure_queue_storage_passwordless(),
        false,
    );

    fixtures.check(
        "put_raven",
        &maintenance(PutConnectionStringOperation::new(raven())),
    );
    fixtures.check(
        "put_sql",
        &maintenance(PutConnectionStringOperation::new(sql())),
    );
    fixtures.check(
        "put_olap",
        &maintenance(PutConnectionStringOperation::new(olap_s3())),
    );
    fixtures.check(
        "put_elastic",
        &maintenance(PutConnectionStringOperation::new(elastic_authentication())),
    );
    fixtures.check(
        "put_queue",
        &maintenance(PutConnectionStringOperation::new(kafka_ssl())),
    );

    fixtures.check(
        "get_all",
        &maintenance(GetConnectionStringsOperation::new()),
    );
    for (case, name, connection_string_type) in [
        ("get_raven", "raven cs/ü", ConnectionStringType::Raven),
        ("get_sql", "sql-cs", ConnectionStringType::Sql),
        ("get_olap", "olap-cs", ConnectionStringType::Olap),
        (
            "get_elastic",
            "elastic-cs",
            ConnectionStringType::ElasticSearch,
        ),
        ("get_queue", "kafka-cs", ConnectionStringType::Queue),
    ] {
        fixtures.check(
            case,
            &maintenance(GetConnectionStringsOperation::by_name(
                name,
                connection_string_type,
            )),
        );
    }

    let mut unicode = RavenConnectionString::default();
    unicode.name = some("raven cs/ü");
    fixtures.check(
        "remove_raven",
        &maintenance(RemoveConnectionStringOperation::new(unicode)),
    );
    fixtures.check(
        "remove_sql",
        &maintenance(RemoveConnectionStringOperation::new(sql())),
    );
    fixtures.check(
        "remove_olap",
        &maintenance(RemoveConnectionStringOperation::new(olap_local())),
    );
    fixtures.check(
        "remove_elastic",
        &maintenance(RemoveConnectionStringOperation::new(elastic())),
    );
    fixtures.check(
        "remove_queue",
        &maintenance(RemoveConnectionStringOperation::new(rabbitmq())),
    );

    // C#'s Uri.EscapeDataString(null) throws; the Rust port fails with the same message.
    let error = RemoveConnectionStringOperation::new(RavenConnectionString::default())
        .get_command(&Default::default())
        .unwrap_err();
    let expected = fixtures.error("remove_without_name");
    assert!(
        matches!(&error, Error::InvalidArgument { message } if expected.ends_with(message.as_str())),
        "{error:?} vs {expected}"
    );

    line_7_2::check(&fixtures);
    fixtures.assert_all_checked();
}

// The 7.2-only cases.
#[path = "fixture_tests_7_2.rs"]
mod line_7_2;

#[test]
fn computed_type_is_written_but_not_read() {
    // C# writes the computed `Type`; a wrong value in the input must not change it.
    let raven: RavenConnectionString =
        serde_json::from_str(r#"{"Name":"r","Type":"Sql","TopologyDiscoveryUrls":null}"#).unwrap();
    assert_eq!(raven.connection_string_type(), ConnectionStringType::Raven);
    assert!(
        serde_json::to_string(&raven)
            .unwrap()
            .contains(r#""Type":"Raven""#)
    );
    assert_eq!(
        olap_local().connection_string_type(),
        ConnectionStringType::Olap
    );
    assert_eq!(
        elastic().connection_string_type(),
        ConnectionStringType::ElasticSearch
    );
    assert_eq!(
        rabbitmq().connection_string_type(),
        ConnectionStringType::Queue
    );
    assert_eq!(sql().connection_string_type(), ConnectionStringType::Sql);
}

#[test]
fn secrets_do_not_show_in_debug_output() {
    let debug = format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        sql(),
        olap_all(),
        elastic_authentication(),
        kafka(),
        rabbitmq(),
        azure_queue_storage(),
        azure_queue_storage_entra_id(),
    );
    for secret in [
        "Password=secret",
        "\"secret\"",
        "\"password\"",
        "\"key\"",
        "\"encoded\"",
        "\"sas\"",
        "service_account",
        "guest:guest",
        "AccountKey",
    ] {
        assert!(!debug.contains(secret), "{secret} in {debug}");
    }
    // Elasticsearch client certificates are secrets (the FTP server certificate is not).
    assert!(!format!("{:?}", elastic_authentication()).contains("MIIB"));
    for visible in [
        "sql-cs",
        "Microsoft.Data.SqlClient",
        "sasl.password",
        "elastic",
        "acc",
    ] {
        assert!(debug.contains(visible), "{visible} not in {debug}");
    }
}

#[test]
fn validates_as_csharp() {
    fn errors<C: ConnectionString>(mut connection_string: C) -> Vec<String> {
        let mut errors = Vec::new();
        let valid = connection_string.validate(&mut errors).unwrap();
        assert_eq!(valid, errors.is_empty());
        errors
    }

    assert!(errors(raven()).is_empty());
    assert_eq!(
        errors(RavenConnectionString::default()),
        [
            "Database cannot be empty",
            "TopologyDiscoveryUrls cannot be empty"
        ]
    );
    let mut padded = RavenConnectionString::new("r", "db", [" http://a:8080 "]);
    padded.validate(&mut Vec::new()).unwrap();
    assert_eq!(padded.topology_discovery_urls.unwrap(), ["http://a:8080"]);

    assert!(errors(sql()).is_empty());
    assert_eq!(
        errors(SqlConnectionString::new("s", "", "System.Data.OleDb")),
        [
            "Factory 'System.Data.OleDb' is not implemented yet.",
            "ConnectionString cannot be empty"
        ]
    );
    assert_eq!(
        errors(SqlConnectionString::new("s", "x", "Sqlite")),
        ["Unsupported factory 'Sqlite'"]
    );

    assert!(errors(olap_all()).is_empty());
    let mut olap = OlapConnectionString::local("o", LocalSettings::default());
    olap.ftp_settings = Some(FtpSettings::default());
    olap.s3_settings = Some(S3Settings::default());
    assert_eq!(
        errors(olap),
        [
            "S3Settings has no valid setting. 'BucketName' and 'GetBackupConfigurationScript' are both null",
            "FtpSettings has no valid setting. 'Url' is null",
            "LocalSettings has no valid setting. 'FolderPath' and 'GetBackupConfigurationScript' are both null",
        ]
    );
    assert!(errors(OlapConnectionString::new("empty")).is_empty());

    assert!(errors(elastic()).is_empty());
    assert_eq!(
        errors(ElasticSearchConnectionString::new(
            "e",
            Vec::<String>::new()
        )),
        ["Nodes cannot be empty"]
    );

    assert!(errors(kafka()).is_empty());
    assert!(errors(rabbitmq()).is_empty());
    assert!(errors(azure_queue_storage()).is_empty());
    assert!(errors(azure_queue_storage_entra_id()).is_empty());
    assert!(errors(azure_queue_storage_passwordless()).is_empty());
    assert_eq!(
        errors(QueueConnectionString::kafka(
            "k",
            KafkaConnectionSettings::new(" ")
        )),
        ["KafkaConnectionSettings has no valid setting."]
    );
    let mut rabbit = rabbitmq();
    rabbit.rabbit_mq_connection_settings = None;
    assert_eq!(
        errors(rabbit),
        ["RabbitMqConnectionSettings has no valid setting."]
    );
    let mut azure = azure_queue_storage();
    azure.azure_queue_storage_connection_settings = None;
    assert_eq!(
        errors(azure),
        ["AzureQueueStorageConnectionSettings has no valid setting."]
    );
    let mut no_broker = QueueConnectionString::default();
    assert!(matches!(
        no_broker.validate(&mut Vec::new()),
        Err(Error::NotSupported { message }) if message == "'None' broker is not supported"
    ));
}

#[test]
fn reads_get_connection_strings_results() {
    // Captured from a RavenDB 6.2.24 server after putting one connection string of each type
    // (the Node.js client's ConnectionStringsTest scenario). The server stores the SQL factory
    // `MySql.Data.MySqlClient` as `MySqlConnector.MySqlConnectorFactory`, and an empty map for
    // Kafka options sent as null.
    let result: GetConnectionStringsResult = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/ongoing_tasks/responses/get_connection_strings.json"
    ))
    .unwrap();
    assert_eq!(
        result.raven_connection_strings["r1"].database.as_deref(),
        Some("db1")
    );
    assert_eq!(
        result.sql_connection_strings["s1"].factory_name.as_deref(),
        Some("MySqlConnector.MySqlConnectorFactory")
    );
    assert!(result.olap_connection_strings.contains_key("o1"));
    assert_eq!(
        result.elastic_search_connection_strings["e1"]
            .nodes
            .as_deref(),
        Some(&["http://127.0.0.1:8080".to_owned()][..])
    );
    assert_eq!(result.queue_connection_strings.len(), 2);
    assert_eq!(
        result.queue_connection_strings["k1"]
            .kafka_connection_settings
            .as_ref()
            .and_then(|k| k.bootstrap_servers.as_deref()),
        Some("localhost:9092")
    );

    let empty: GetConnectionStringsResult = serde_json::from_str(
        r#"{"RavenConnectionStrings":null,"SqlConnectionStrings":{},"OlapConnectionStrings":{},"ElasticSearchConnectionStrings":{},"QueueConnectionStrings":{}}"#,
    )
    .unwrap();
    assert_eq!(empty, GetConnectionStringsResult::default());
}

#[test]
fn null_responses_are_invalid() {
    use crate::http::RavenCommand;
    let mut put = maintenance(PutConnectionStringOperation::new(raven()));
    assert!(put.set_response(None, false).is_err());
    put.set_response(Some(br#"{"RaftCommandIndex":12}"#), false)
        .unwrap();
    assert_eq!(put.into_result().raft_command_index, 12);
    let mut remove = maintenance(RemoveConnectionStringOperation::new(raven()));
    assert!(remove.set_response(None, false).is_err());
    let mut get = maintenance(GetConnectionStringsOperation::new());
    assert!(get.set_response(None, false).is_err());
}
