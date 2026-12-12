//! The ETL configurations and operations against `tests/fixtures/ongoing_tasks/etl.json`,
//! captured from `RavenDB.Client` 7.2.11 (generator: `Etl.cs` and `Etl72.cs`).
//!
//! `{name}_serialized` is what `AddEtlOperation` and `UpdateEtlOperation` send (C#'s default
//! serializer); `{name}_to_json` is C#'s `ToJson()`, the form the server answers with (ongoing
//! task info, database record), which must read back to the same value.

use super::elastic_search::{ElasticSearchEtlConfiguration, ElasticSearchIndex};
use super::olap::{OlapEtlConfiguration, OlapEtlTable};
use super::queue::{EtlQueue, QueueBrokerType, QueueEtlConfiguration};
use super::snowflake::{SnowflakeEtlConfiguration, SnowflakeEtlTable};
use super::sql::{SqlEtlConfiguration, SqlEtlTable};
use super::*;
use crate::documents::operations::connection_strings::ConnectionString;
use crate::documents::operations::task_fixtures::{Fixtures, maintenance};
use crate::exceptions::Error;
use crate::http::RavenCommand;
use chrono::{TimeZone, Utc};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::fmt::Debug;

const FIXTURES: &str = include_str!("../../../../tests/fixtures/ongoing_tasks/etl.json");

/// The fixtures, with the `Content-Length` header C#'s `StringContent` reports removed from
/// the reset request: reqwest sets it from the body when it sends the request.
fn fixtures() -> Fixtures {
    let mut root: Value = serde_json::from_str(FIXTURES).unwrap();
    let headers = root["requests"]["reset"]["headers"]
        .as_object_mut()
        .unwrap();
    assert_eq!(headers.remove("Content-Length"), Some(Value::from("2")));
    Fixtures::new(&root.to_string())
}

fn some(value: &str) -> Option<String> {
    Some(value.to_owned())
}

fn raven() -> RavenEtlConfiguration {
    let mut etl = RavenEtlConfiguration::new(
        "raven-etl",
        "raven-cs",
        [Transformation::new(
            "users",
            "loadToUsers(this);",
            ["Users"],
        )],
    );
    etl.load_request_timeout_in_sec = Some(30);
    etl
}

fn raven_all_documents() -> RavenEtlConfiguration {
    let mut script = Transformation::for_all_documents("all", None);
    script.document_id_postfix = some("-etl");
    script.disabled = true;
    let mut etl = RavenEtlConfiguration::new("raven-all", "raven-cs", [script]);
    etl.mentor_node = some("A");
    etl.pin_to_mentor_node = true;
    etl.allow_etl_on_non_encrypted_channel = true;
    etl.disabled = true;
    etl
}

fn sql() -> SqlEtlConfiguration {
    let mut etl = SqlEtlConfiguration::new(
        "sql-etl",
        "sql-cs",
        [Transformation::new(
            "orders",
            "loadToOrders({ Id: id(this) });",
            ["Orders"],
        )],
    );
    etl.parameterize_deletes = false;
    etl.force_query_recompile = true;
    etl.quote_tables = false;
    etl.command_timeout = Some(10);
    let mut lines = SqlEtlTable::new("OrderLines", "OrderId");
    lines.insert_only_mode = true;
    etl.sql_tables = vec![SqlEtlTable::new("Orders", "Id"), lines];
    etl
}

fn olap() -> OlapEtlConfiguration {
    let mut etl = OlapEtlConfiguration::new(
        "olap-etl",
        "olap-cs",
        [Transformation::new(
            "orders",
            "loadToOrders(partitionBy(['year', 2024]), { Company: this.Company });",
            ["Orders"],
        )],
    );
    etl.run_frequency = some("* * * * *");
    etl.custom_partition_value = some("2024");
    etl.olap_tables = Some(vec![OlapEtlTable::new("Orders", "Id")]);
    etl
}

fn elastic() -> ElasticSearchEtlConfiguration {
    let mut etl = ElasticSearchEtlConfiguration::new(
        "elastic-etl",
        "elastic-cs",
        [Transformation::new(
            "orders",
            "loadToOrders({ Id: id(this) });",
            ["Orders"],
        )],
    );
    let mut index = ElasticSearchIndex::new("orders", "Id");
    index.insert_only_mode = true;
    etl.elastic_indexes = vec![index];
    etl
}

fn queue() -> QueueEtlConfiguration {
    let mut etl = QueueEtlConfiguration::new(
        "kafka-etl",
        "kafka-cs",
        [Transformation::new(
            "orders",
            "loadToOrders(this);",
            ["Orders"],
        )],
    );
    etl.broker_type = QueueBrokerType::Kafka;
    etl.skip_automatic_queue_declaration = true;
    etl.queues = vec![EtlQueue::new("orders", true)];
    etl
}

/// `{name}_serialized` is exactly what `value` serializes to, and both forms read back to
/// `value`.
fn check_dto<T>(fixtures: &Fixtures, name: &str, value: &T)
where
    T: serde::Serialize + DeserializeOwned + PartialEq + Debug,
{
    let serialized_case = format!("{name}_serialized");
    fixtures.assert_json(&serialized_case, value);
    let serialized: T = serde_json::from_str(fixtures.json(&serialized_case)).unwrap();
    assert_eq!(&serialized, value, "{serialized_case}: read back");
    let to_json_case = format!("{name}_to_json");
    let to_json: T = serde_json::from_str(fixtures.json(&to_json_case)).unwrap();
    assert_eq!(&to_json, value, "{to_json_case}: read back");
}

#[test]
fn etl_matches_csharp() {
    let fixtures = fixtures();

    check_dto(&fixtures, "raven", &raven());
    check_dto(&fixtures, "raven_all_documents", &raven_all_documents());
    check_dto(&fixtures, "sql", &sql());
    check_dto(&fixtures, "olap", &olap());
    check_dto(&fixtures, "elastic", &elastic());
    check_dto(&fixtures, "queue", &queue());

    let script: Transformation =
        serde_json::from_str(fixtures.json("transformation_to_json")).unwrap();
    assert_eq!(
        script,
        Transformation::new("users", "loadToUsers(this);", ["Users"])
    );

    let mut state = EtlProcessState {
        configuration_name: some("raven-etl"),
        transformation_name: some("users"),
        change_vector: some("A:12-db-id"),
        node_tag: some("A"),
        skipped_time_series_docs: Some(["users/1".to_owned()].into()),
        last_batch_time: Some(Utc.with_ymd_and_hms(2024, 1, 2, 3, 4, 5).unwrap()),
        ..EtlProcessState::default()
    };
    state
        .last_processed_etag_per_db_id
        .insert("db-id".into(), 12);
    fixtures.assert_json("process_state_to_json", &state);
    assert_eq!(
        serde_json::from_str::<EtlProcessState>(fixtures.json("process_state_to_json")).unwrap(),
        state
    );
    assert_eq!(state.last_processed_etag("db-id", "A"), 12);
    assert_eq!(state.last_processed_etag("other", "A"), 0);
    fixtures.assert_json("process_state_default_to_json", &EtlProcessState::default());

    fixtures.check("add_raven", &maintenance(AddEtlOperation::new(raven())));
    fixtures.check(
        "add_raven_all_documents",
        &maintenance(AddEtlOperation::new(raven_all_documents())),
    );
    fixtures.check("add_sql", &maintenance(AddEtlOperation::new(sql())));
    fixtures.check("add_olap", &maintenance(AddEtlOperation::new(olap())));
    fixtures.check("add_elastic", &maintenance(AddEtlOperation::new(elastic())));
    fixtures.check("add_queue", &maintenance(AddEtlOperation::new(queue())));

    fixtures.check(
        "update_raven",
        &maintenance(UpdateEtlOperation::new(7, raven())),
    );
    fixtures.check(
        "update_sql",
        &maintenance(UpdateEtlOperation::new(7, sql())),
    );
    fixtures.check(
        "update_olap",
        &maintenance(UpdateEtlOperation::new(7, olap())),
    );
    fixtures.check(
        "update_elastic",
        &maintenance(UpdateEtlOperation::new(7, elastic())),
    );
    fixtures.check(
        "update_queue",
        &maintenance(UpdateEtlOperation::new(7, queue())),
    );

    fixtures.check(
        "reset",
        &maintenance(ResetEtlOperation::new("raven etl/ü", "users & orders")),
    );

    // 7.2: Snowflake ETL, and updates that reset scripts (generator: `Etl72.cs`).
    check_dto(&fixtures, "snowflake", &snowflake());
    fixtures.check(
        "add_snowflake",
        &maintenance(AddEtlOperation::new(snowflake())),
    );
    fixtures.check(
        "update_raven_reset",
        &maintenance(UpdateEtlOperation::new(7, raven()).reset_transformations(["users", "all"])),
    );
    fixtures.check(
        "update_raven_reset_none",
        &maintenance(
            UpdateEtlOperation::new(7, raven()).reset_transformations(Vec::<String>::new()),
        ),
    );

    fixtures.assert_all_checked();
}

fn snowflake() -> SnowflakeEtlConfiguration {
    let mut etl = SnowflakeEtlConfiguration::new(
        "snowflake-etl",
        "snowflake-cs",
        [Transformation::new(
            "orders",
            "loadToOrders({ Id: id(this) });",
            ["Orders"],
        )],
    );
    etl.command_timeout = Some(30);
    let mut lines = SnowflakeEtlTable::new("OrderLines", "OrderId");
    lines.insert_only_mode = true;
    etl.snowflake_tables = vec![SnowflakeEtlTable::new("Orders", "Id"), lines];
    etl
}

#[test]
fn computed_and_internal_properties_are_written_but_not_read() {
    let read: SqlEtlConfiguration = serde_json::from_str(
        r#"{"EtlType":"Raven","TestMode":true,"Name":"s","Transforms":null,"SqlTables":null}"#,
    )
    .unwrap();
    assert_eq!(read.etl_type(), EtlType::Sql);
    assert!(read.transforms.is_empty() && read.sql_tables.is_empty());
    // C#'s defaults for a missing property.
    assert!(read.parameterize_deletes && read.quote_tables);
    let json = serde_json::to_string(&read).unwrap();
    assert!(
        json.contains(r#""EtlType":"Sql""#) && json.contains(r#""TestMode":false"#),
        "{json}"
    );

    assert_eq!(raven().etl_type(), EtlType::Raven);
    assert_eq!(olap().etl_type(), EtlType::Olap);
    assert_eq!(elastic().etl_type(), EtlType::ElasticSearch);
    assert_eq!(queue().etl_type(), EtlType::Queue);
    assert_eq!(raven().default_task_name(), "RavenDB ETL to raven-cs");
    assert_eq!(sql().default_task_name(), "SQL ETL to sql-cs");
    assert_eq!(olap().default_task_name(), "OLAP ETL to olap-cs");
    assert_eq!(
        elastic().default_task_name(),
        "ElasticSearch ETL to elastic-cs"
    );
    assert_eq!(queue().default_task_name(), "Queue ETL to kafka-cs");
}

#[test]
fn validates_as_csharp() {
    use super::queue::{KafkaConnectionSettings, QueueConnectionString};

    assert_eq!(
        raven().validate(true, None, None).unwrap(),
        Vec::<String>::new()
    );
    let mut connection = RavenConnectionString::new("raven-cs", "db", [" http://a:8080 "]);
    assert!(
        raven()
            .validate(true, Some(&mut connection), None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        connection.topology_discovery_urls.as_ref().unwrap()[0],
        "http://a:8080"
    );

    let mut unnamed = raven();
    unnamed.name = None;
    unnamed.connection_string_name = some("");
    unnamed.transforms.push(Transformation::new(
        "USERS",
        "loadToUsers(this);",
        ["Users"],
    ));
    let mut bad_connection = RavenConnectionString::default();
    assert_eq!(
        unnamed
            .validate(true, Some(&mut bad_connection), Some(&raven()))
            .unwrap(),
        [
            "Changing Name of ETL is not supported.",
            "Name of ETL configuration cannot be empty",
            "ConnectionStringName cannot be empty",
            "Database cannot be empty",
            "TopologyDiscoveryUrls cannot be empty",
            "Script name 'USERS' name is already defined. The script names need to be unique",
        ]
    );
    assert!(unnamed.validate(false, None, None).unwrap().len() == 2);

    let mut no_scripts = raven();
    no_scripts.transforms.clear();
    assert!(matches!(
        no_scripts.validate(true, None, None),
        Err(Error::InvalidOperation { message }) if message == "'Transforms' list cannot be empty."
    ));

    let mut no_tables = sql();
    no_tables.sql_tables.clear();
    assert_eq!(
        no_tables.validate(true, None, None).unwrap(),
        ["SqlTables cannot be empty"]
    );

    assert!(olap().validate(true, None, None).unwrap().is_empty());
    assert!(elastic().validate(true, None, None).unwrap().is_empty());

    let mut rabbit = QueueConnectionString::default();
    rabbit.broker_type = QueueBrokerType::RabbitMq;
    rabbit.name = some("kafka-cs");
    assert_eq!(
        queue().validate(true, Some(&mut rabbit), None).unwrap(),
        [
            "RabbitMqConnectionSettings has no valid setting.",
            "Broker type must be the same in the ETL configuration and in Connection string."
        ]
    );
    let mut kafka =
        QueueConnectionString::kafka("kafka-cs", KafkaConnectionSettings::new("k:9092"));
    assert!(kafka.validate(&mut Vec::new()).unwrap());
    assert!(
        queue()
            .validate(true, Some(&mut kafka), None)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn reads_operation_results() {
    // Captured from a RavenDB 6.2.24 server (PUT /admin/etl, then PUT /admin/etl?id=7): the
    // update gives the task a new id.
    let mut add = maintenance(AddEtlOperation::new(raven()));
    assert!(add.set_response(None, false).is_err());
    add.set_response(Some(br#"{"RaftCommandIndex":7,"TaskId":7}"#), false)
        .unwrap();
    let result = add.into_result();
    assert_eq!((result.raft_command_index, result.task_id), (7, 7));

    let mut update = maintenance(UpdateEtlOperation::new(7, raven()));
    assert!(update.set_response(None, false).is_err());
    update
        .set_response(Some(br#"{"RaftCommandIndex":8,"TaskId":8}"#), false)
        .unwrap();
    let result = update.into_result();
    assert_eq!((result.raft_command_index, result.task_id), (8, 8));
}

#[test]
fn process_state_item_names() {
    assert_eq!(
        EtlProcessState::generate_item_name("Orders", "Raven-ETL", "Users"),
        "values/Orders/etl/raven-etl/users"
    );
}
