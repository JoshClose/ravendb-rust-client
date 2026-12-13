//! The CDC sink types and operations against `tests/fixtures/ongoing_tasks/cdc_sink.json`,
//! captured from `RavenDB.Client` 7.2.11 (generator: `CdcSink.cs`); the inputs of each case are
//! repeated here.

use super::schema::{CdcSinkSourceSchema, GetCdcSinkSchemaOperation};
use super::test::{
    TestCdcSinkMappingOperation, TestCdcSinkOperation, TestCdcSinkRowSelector,
    VerifyCdcSinkOperation,
};
use super::*;
use crate::documents::operations::etl::sql::SqlConnectionString;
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

    check_schema_and_test_requests(&fixtures);
    check_schema_and_test_results(&fixtures);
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

fn postgres() -> SqlConnectionString {
    SqlConnectionString::new(
        "pg-inline",
        "Host=db;Port=5432;Username=cdc;Password=secret;Database=shop",
        "Npgsql",
    )
}

/// The requests of the schema and test operations, which are internal in C#: the generator
/// builds them through reflection.
fn check_schema_and_test_requests(fixtures: &Fixtures) {
    fixtures.check(
        "schema_connection",
        &maintenance(GetCdcSinkSchemaOperation::with_connection(postgres())),
    );
    fixtures.check(
        "schema_name",
        &maintenance(
            GetCdcSinkSchemaOperation::with_connection_string_name("pg-cs")
                .schemas(["public", "sales"]),
        ),
    );

    fixtures.check(
        "test_mapping_defaults",
        &maintenance(TestCdcSinkMappingOperation::new(orders(), "orders")),
    );
    fixtures.check(
        "test_mapping_by_key",
        &maintenance(
            TestCdcSinkMappingOperation::new(minimal(), "users")
                .connection(postgres())
                .source_table_schema("public")
                .by_primary_key(["7", "a b"])
                .operation(TestCdcSinkOperation::Delete),
        ),
    );
    fixtures.check(
        "test_mapping_first_rows",
        &maintenance(
            TestCdcSinkMappingOperation::new(orders(), "orders")
                .source_table_schema("public")
                .row_selector(TestCdcSinkRowSelector::First)
                .max_rows(25),
        ),
    );

    fixtures.check(
        "verify",
        &maintenance(VerifyCdcSinkOperation::new(orders())),
    );
    fixtures.check(
        "verify_connection",
        &maintenance(VerifyCdcSinkOperation::new(minimal()).connection(postgres())),
    );

    // The configuration inside those bodies is C#'s ToJson form.
    for (case, sink) in [("orders_to_json", orders()), ("minimal_to_json", minimal())] {
        fixtures.assert_json(case, &to_json::ConfigurationJson::from(&sink));
    }
}

/// The results as C#'s `ToJson` writes them: read, compared field by field, written back.
fn check_schema_and_test_results(fixtures: &Fixtures) {
    let schema: CdcSinkSourceSchema =
        serde_json::from_str(fixtures.json("source_schema_to_json")).unwrap();
    assert!(schema.success());
    assert_eq!(schema.catalog_name.as_deref(), Some("shop"));
    assert!(schema.has_permission_to_setup);
    assert_eq!(schema.warnings, ["the slot exists already"]);
    assert!(schema.errors.is_empty());
    let [orders, log] = &schema.tables[..] else {
        panic!("two tables, got {:?}", schema.tables);
    };
    assert_eq!(orders.source_table_schema.as_deref(), Some("public"));
    assert_eq!(orders.source_table_name.as_deref(), Some("orders"));
    assert_eq!(orders.primary_key_columns, ["id"]);
    assert!(orders.is_cdc_enabled);
    assert_eq!(orders.unsupported_reason, None);
    assert_eq!(orders.warnings, ["REPLICA IDENTITY is DEFAULT"]);
    let columns: Vec<_> = orders
        .columns
        .iter()
        .map(|c| {
            (
                c.name.as_deref().unwrap(),
                c.native_type.as_deref().unwrap(),
                c.suggested_type.clone(),
                c.is_primary_key,
                c.is_cdc_capturable,
                c.unsupported_reason.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        columns,
        [
            ("id", "integer", CdcColumnType::Default, true, true, None),
            ("data", "jsonb", CdcColumnType::Json, false, true, None),
            (
                "photo",
                "bytea",
                CdcColumnType::Attachment,
                false,
                true,
                None
            ),
            (
                "shape",
                "geometry",
                CdcColumnType::Default,
                false,
                false,
                Some("no CDC mapping for this type")
            ),
        ]
    );
    let [key] = &orders.foreign_keys[..] else {
        panic!("one foreign key, got {:?}", orders.foreign_keys);
    };
    assert_eq!(key.columns, ["customer_id"]);
    assert_eq!(key.referenced_schema.as_deref(), Some("public"));
    assert_eq!(key.referenced_table.as_deref(), Some("customers"));
    assert_eq!(key.referenced_columns, ["id"]);
    assert_eq!(log.source_table_name.as_deref(), Some("log"));
    assert!(!log.is_cdc_enabled);
    assert_eq!(log.unsupported_reason.as_deref(), Some("not captured"));
    assert!(log.columns.is_empty() && log.foreign_keys.is_empty() && log.warnings.is_empty());
    fixtures.assert_json("source_schema_to_json", &schema);

    let failed: CdcSinkSourceSchema =
        serde_json::from_str(fixtures.json("source_schema_failed_to_json")).unwrap();
    assert!(!failed.success());
    assert_eq!(failed.errors, ["wal_level is not logical"]);
    assert!(!failed.has_permission_to_setup);
    assert!(failed.tables.is_empty());
    fixtures.assert_json("source_schema_failed_to_json", &failed);

    let mapping: test::TestCdcSinkMappingResult =
        serde_json::from_str(fixtures.json("mapping_result_to_json")).unwrap();
    assert_eq!(mapping.errors, ["row 3 could not be read"]);
    assert_eq!(mapping.warnings, ["embedded tables are not exercised"]);
    let [upserted, deleted] = &mapping.results[..] else {
        panic!("two rows, got {:?}", mapping.results);
    };
    assert_eq!(upserted.document_id.as_deref(), Some("Orders/1"));
    assert_eq!(upserted.document.as_deref(), Some(r#"{"Id":1}"#));
    assert_eq!(upserted.source_row.as_deref(), Some(r#"{"id":1}"#));
    assert!(!upserted.would_delete && !upserted.ignore_deletes);
    assert_eq!(
        upserted.debug_output.as_deref(),
        Some(&["saw 1".to_owned()][..])
    );
    assert_eq!(upserted.error, None);
    assert_eq!(deleted.document_id.as_deref(), Some("Orders/2"));
    assert_eq!((&deleted.document, &deleted.source_row), (&None, &None));
    assert!(deleted.would_delete && deleted.ignore_deletes);
    assert_eq!(deleted.debug_output, None);
    assert_eq!(deleted.error.as_deref(), Some("the patch threw"));
    fixtures.assert_json("mapping_result_to_json", &mapping);

    let passed: test::CdcTestResult =
        serde_json::from_str(fixtures.json("test_result_to_json")).unwrap();
    assert!(passed.success);
    assert_eq!(passed.error, None);
    assert_eq!(
        passed.completed_tables,
        ["public.orders", "public.order_lines"]
    );
    assert_eq!(passed.warnings, ["REPLICA IDENTITY FULL is not set"]);
    fixtures.assert_json("test_result_to_json", &passed);

    let failed: test::CdcTestResult =
        serde_json::from_str(fixtures.json("test_result_failed_to_json")).unwrap();
    assert!(!failed.success);
    assert_eq!(failed.error.as_deref(), Some("the source is unreachable"));
    assert!(failed.completed_tables.is_empty() && failed.warnings.is_empty());
    fixtures.assert_json("test_result_failed_to_json", &failed);
}

/// A command reads the server's answer, and a missing body is an error as in C#.
#[test]
fn schema_and_test_commands_read_their_responses() {
    use crate::http::RavenCommand;

    let mut schema = maintenance(GetCdcSinkSchemaOperation::with_connection_string_name("pg"));
    assert!(schema.set_response(None, false).is_err());
    schema
        .set_response(
            Some(br#"{"CatalogName":"shop","Tables":null,"Errors":null,"Success":true,"New":1}"#),
            false,
        )
        .unwrap();
    let schema = schema.into_result();
    assert_eq!(schema.catalog_name.as_deref(), Some("shop"));
    assert!(schema.tables.is_empty() && schema.success());

    let mut mapping = maintenance(TestCdcSinkMappingOperation::new(minimal(), "users"));
    assert!(mapping.set_response(None, false).is_err());
    mapping
        .set_response(Some(br#"{"Results":[{"DocumentId":"Users/1"}]}"#), false)
        .unwrap();
    assert_eq!(
        mapping.into_result().results[0].document_id.as_deref(),
        Some("Users/1")
    );

    let mut verify = maintenance(VerifyCdcSinkOperation::new(minimal()));
    assert!(verify.set_response(None, false).is_err());
    verify
        .set_response(
            Some(br#"{"Success":true,"CompletedTables":["public.users"]}"#),
            false,
        )
        .unwrap();
    let verify = verify.into_result();
    assert!(verify.success);
    assert_eq!(verify.completed_tables, ["public.users"]);
}

/// A command's `Debug` leaves out its body, which can hold a connection string.
#[test]
fn commands_do_not_print_connection_strings() {
    let printed = [
        format!(
            "{:?}",
            maintenance(GetCdcSinkSchemaOperation::with_connection(postgres()))
        ),
        format!(
            "{:?}",
            maintenance(
                TestCdcSinkMappingOperation::new(minimal(), "users").connection(postgres())
            )
        ),
        format!(
            "{:?}",
            maintenance(VerifyCdcSinkOperation::new(minimal()).connection(postgres()))
        ),
        format!(
            "{:?}",
            GetCdcSinkSchemaOperation::with_connection(postgres())
        ),
    ];
    for text in printed {
        assert!(!text.contains("secret"), "{text}");
    }
}
