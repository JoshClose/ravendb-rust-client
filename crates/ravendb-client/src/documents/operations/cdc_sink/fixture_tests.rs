//! The CDC sink types and operations against `tests/fixtures/ongoing_tasks/cdc_sink.json`,
//! captured from `RavenDB.Client` 7.2.11 (generator: `CdcSink.cs`); the inputs of each case are
//! repeated here.

use super::*;
use crate::documents::operations::task_fixtures::{Fixtures, maintenance};

const FIXTURES: &str = include_str!("../../../../tests/fixtures/ongoing_tasks/cdc_sink.json");

fn some(value: &str) -> Option<String> {
    Some(value.to_owned())
}

fn column(column: &str, name: &str, column_type: CdcColumnType) -> CdcColumnMapping {
    let mut mapping = CdcColumnMapping::new(column, name);
    mapping.column_type = column_type;
    mapping
}

fn orders() -> CdcSinkConfiguration {
    let mut table = CdcSinkTableConfig::new("Orders", "orders", ["id"]);
    table.source_table_schema = some("public");
    table.columns = vec![
        CdcColumnMapping::new("id", "Id"),
        column("data", "Data", CdcColumnType::Json),
    ];
    table.patch = some("this.Total = this.Lines.length;");
    table.on_delete = Some(CdcSinkOnDeleteConfig {
        patch: some("archive(this);"),
        ignore_deletes: false,
    });
    table.embedded_tables = vec![CdcSinkEmbeddedTableConfig {
        source_table_name: some("order_lines"),
        property_name: some("Lines"),
        join_columns: vec!["order_id".to_owned()],
        primary_key_columns: vec!["line_id".to_owned()],
        columns: vec![
            CdcColumnMapping::new("line_id", "LineId"),
            column("photo", "Photo", CdcColumnType::Attachment),
        ],
        relation_type: CdcSinkRelationType::Map,
        case_sensitive_keys: true,
        ..CdcSinkEmbeddedTableConfig::default()
    }];
    table.linked_tables = vec![CdcSinkLinkedTableConfig {
        source_table_name: some("customers"),
        property_name: some("Customer"),
        join_columns: vec!["customer_id".to_owned()],
        linked_collection_name: some("Customers"),
        ..CdcSinkLinkedTableConfig::default()
    }];
    let mut sink = CdcSinkConfiguration::new("orders-cdc", "pg-cs", [table]);
    sink.mentor_node = some("A");
    sink.skip_initial_load = true;
    sink.postgres = Some(CdcSinkPostgresSettings {
        publication_name: some("rvn_pub"),
        slot_name: some("rvn_slot"),
    });
    sink
}

fn minimal() -> CdcSinkConfiguration {
    let mut table = CdcSinkTableConfig::new("Users", "users", ["id"]);
    table.columns = vec![CdcColumnMapping::new("id", "Id")];
    let mut sink = CdcSinkConfiguration::new("minimal", "pg-cs", [table]);
    sink.disabled = true;
    sink
}

#[test]
fn cdc_sink_matches_csharp() {
    let fixtures = Fixtures::new(FIXTURES);

    for (name, value) in [("orders", orders()), ("minimal", minimal())] {
        let serialized_case = format!("{name}_serialized");
        fixtures.assert_json(&serialized_case, &value);
        for case in [serialized_case, format!("{name}_to_json")] {
            let read: CdcSinkConfiguration = serde_json::from_str(fixtures.json(&case)).unwrap();
            assert_eq!(read, value, "{case}: read back");
        }
        assert!(value.validate(true, None).unwrap().is_empty(), "{name}");
    }

    fixtures.check("add", &maintenance(AddCdcSinkOperation::new(orders())));
    fixtures.check(
        "update",
        &maintenance(UpdateCdcSinkOperation::new(42, minimal())),
    );

    fixtures.assert_all_checked();
}

#[test]
fn reads_results_and_state() {
    let result: CdcSinkOperationResult =
        serde_json::from_str(r#"{"RaftCommandIndex":12,"TaskId":7}"#).unwrap();
    assert_eq!((result.raft_command_index, result.task_id), (12, 7));

    let state: CdcSinkTaskState = serde_json::from_str(
        r#"{"LastLsn":"0/16B3748","ConfigurationName":"orders-cdc","Tables":{"public.orders":{"InitialLoadCompleted":false,"LastKeyValues":["42"],"KeyColumns":["id"]}}}"#,
    )
    .unwrap();
    assert_eq!(state.last_lsn.as_deref(), Some("0/16B3748"));
    let table = &state.tables["public.orders"];
    assert!(!table.initial_load_completed);
    assert_eq!(
        table.last_key_values.as_deref(),
        Some(&["42".to_owned()][..])
    );
    assert_eq!(
        CdcSinkTaskState::document_id("orders-cdc"),
        "@cdc-states/orders-cdc"
    );
    assert_eq!(
        CdcSinkProcessState::generate_item_name("db", "orders-cdc"),
        "values/db/cdcsink/orders-cdc"
    );
}
