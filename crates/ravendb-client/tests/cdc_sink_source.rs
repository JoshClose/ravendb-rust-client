//! CDC sinks against a live server and a real source database (7.2): reading the source's
//! schema, previewing a mapping, a dry run, and a sink that copies rows and their changes.
//!
//! The source is a PostgreSQL container that the tests start with the `docker` command
//! (`tests/support/postgres.rs`); the RavenDB server reaches it through the host. Reading
//! the schema, the preview and the dry run work on a server without a license; adding a
//! sink doesn't, so `a_sink_copies_rows_and_their_changes` needs the `licensed-tests`
//! feature.
//!
//! The Node.js and Java clients have no tests of these operations, and the Python client's
//! run without a source database (`ravendb/tests/operations_tests/test_cdc_sink.py`, MIT:
//! its server tests check only that the server answers a request it can't serve with a
//! structured result, which `the_server_reports_what_it_cannot_read` and
//! `a_preview_reports_what_it_cannot_run` cover). The rest is written for this client.

#![cfg_attr(not(feature = "licensed-tests"), allow(unused_imports, dead_code))]

#[path = "support/postgres.rs"]
mod postgres;

use postgres::{Postgres, SourceDatabase};
use ravendb_client::documents::commands::GetDocumentsCommand;
use ravendb_client::documents::operations::cdc_sink::schema::{
    CdcSinkSourceTable, GetCdcSinkSchemaOperation,
};
use ravendb_client::documents::operations::cdc_sink::test::{
    TestCdcSinkMappingOperation, TestCdcSinkOperation, VerifyCdcSinkOperation,
};
use ravendb_client::documents::operations::cdc_sink::{
    AddCdcSinkOperation, CdcColumnMapping, CdcColumnType, CdcSinkConfiguration,
    CdcSinkEmbeddedTableConfig, CdcSinkOnDeleteConfig, CdcSinkTableConfig,
};
use ravendb_client::documents::operations::connection_strings::PutConnectionStringOperation;
use ravendb_client::prelude::*;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// How long a running sink may take to copy a change.
const COPY_TIMEOUT: Duration = Duration::from_secs(60);

/// The name of the saved connection string.
const CONNECTION: &str = "shop";

/// The source database of every test: a small shop.
const SHOP: &str = "
    create schema sales;
    create table customers (id serial primary key, name text not null);
    create table orders (
        id serial primary key,
        customer_id int not null references customers (id),
        total numeric(10, 2) not null,
        data jsonb,
        photo bytea
    );
    create table order_lines (
        order_id int not null references orders (id),
        line_no int not null,
        product text not null,
        primary key (order_id, line_no)
    );
    create table notes (body text);
    create table sales.regions (code text primary key, name text);
    insert into customers (name) values ('Ada'), ('Grace');
    insert into orders (customer_id, total, data)
        values (1, 12.50, '{\"gift\": true}'), (2, 99.99, null);
    insert into order_lines values (1, 1, 'pen'), (1, 2, 'ink'), (2, 1, 'book');
";

/// A test database on the RavenDB server, and a source database with the shop in it.
struct Setup {
    // Dropped in this order: the RavenDB database first, then the source.
    store: DocumentStore,
    _database: ravendb_test_driver::TestDatabase,
    source: SourceDatabase,
}

impl Setup {
    async fn new() -> std::result::Result<Self, Box<dyn std::error::Error>> {
        let source = Postgres::start()?.database(SHOP)?;
        let database = ravendb_test_driver::database().await?;
        let store = database.store()?;
        Ok(Self {
            store,
            _database: database,
            source,
        })
    }

    /// Saves the source's connection string in the database as [`CONNECTION`].
    async fn save_connection(&self) -> ravendb_client::Result<()> {
        self.store
            .maintenance()
            .send(PutConnectionStringOperation::new(
                self.source.connection_string(CONNECTION),
            ))
            .await?;
        Ok(())
    }

    async fn document(&self, id: &str) -> ravendb_client::Result<Option<Value>> {
        let executor = self.store.request_executor(None)?;
        let mut command = GetDocumentsCommand::new(id);
        executor.execute(&mut command, None).await?;
        Ok(command
            .into_result()
            .and_then(|result| result.results.into_iter().find(|d| !d.is_null())))
    }

    /// Waits until the document `id` satisfies `wanted` (`None` when it doesn't exist).
    async fn wait_for(
        &self,
        id: &str,
        what: &str,
        wanted: impl Fn(Option<&Value>) -> bool,
    ) -> ravendb_client::Result<Option<Value>> {
        let start = Instant::now();
        loop {
            let document = self.document(id).await?;
            if wanted(document.as_ref()) {
                return Ok(document);
            }
            assert!(
                start.elapsed() < COPY_TIMEOUT,
                "{id}: {what} didn't happen within {COPY_TIMEOUT:?}; the document is {document:?}"
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
}

fn on_delete(patch: Option<&str>, ignore_deletes: bool) -> CdcSinkOnDeleteConfig {
    let mut on_delete = CdcSinkOnDeleteConfig::default();
    on_delete.patch = patch.map(str::to_owned);
    on_delete.ignore_deletes = ignore_deletes;
    on_delete
}

fn column(column: &str, name: &str, column_type: CdcColumnType) -> CdcColumnMapping {
    let mut mapping = CdcColumnMapping::new(column, name);
    mapping.column_type = column_type;
    mapping
}

/// `orders` into the `Orders` collection, with the order's lines embedded, read through
/// the saved connection string.
fn orders_sink(name: &str) -> CdcSinkConfiguration {
    let mut orders = CdcSinkTableConfig::new("Orders", "orders", ["id"]);
    orders.source_table_schema = Some("public".to_owned());
    orders.columns = vec![
        CdcColumnMapping::new("id", "Id"),
        CdcColumnMapping::new("total", "Total"),
        column("data", "Data", CdcColumnType::Json),
    ];
    orders.patch = Some("this.Big = this.Total > 50; output('saw ' + this.Id);".to_owned());
    orders.on_delete = Some(on_delete(Some("output('bye ' + this.Id);"), false));
    let mut lines = CdcSinkEmbeddedTableConfig::default();
    lines.source_table_schema = Some("public".to_owned());
    lines.source_table_name = Some("order_lines".to_owned());
    lines.property_name = Some("Lines".to_owned());
    lines.join_columns = vec!["order_id".to_owned()];
    lines.primary_key_columns = vec!["line_no".to_owned()];
    lines.columns = vec![
        CdcColumnMapping::new("line_no", "LineNo"),
        CdcColumnMapping::new("product", "Product"),
    ];
    // The lines' join column isn't in their own key, so PostgreSQL's delete events can't
    // be routed to an order without REPLICA IDENTITY FULL.
    lines.on_delete = Some(on_delete(None, true));
    orders.embedded_tables = vec![lines];
    CdcSinkConfiguration::new(name, CONNECTION, [orders])
}

fn table<'a>(tables: &'a [CdcSinkSourceTable], name: &str) -> &'a CdcSinkSourceTable {
    tables
        .iter()
        .find(|t| t.source_table_name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("a table named {name} in {tables:?}"))
}

fn names(tables: &[CdcSinkSourceTable]) -> Vec<&str> {
    let mut names: Vec<_> = tables
        .iter()
        .map(|t| t.source_table_name.as_deref().unwrap_or_default())
        .collect();
    names.sort_unstable();
    names
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reads_the_schema_of_the_source() -> TestResult {
    let setup = Setup::new().await?;

    // Through a connection that isn't saved: the `public` schema.
    let schema = setup
        .store
        .maintenance()
        .send(GetCdcSinkSchemaOperation::with_connection(
            setup.source.connection_string("not-saved"),
        ))
        .await?;
    assert!(schema.success(), "{:?}", schema.errors);
    assert!(schema.errors.is_empty() && schema.warnings.is_empty());
    assert_eq!(schema.catalog_name.as_deref(), Some(setup.source.name()));
    assert!(schema.has_permission_to_setup);
    assert_eq!(
        names(&schema.tables),
        ["customers", "notes", "order_lines", "orders"]
    );

    let orders = table(&schema.tables, "orders");
    assert_eq!(orders.source_table_schema.as_deref(), Some("public"));
    assert_eq!(orders.primary_key_columns, ["id"]);
    assert!(orders.is_cdc_enabled);
    assert_eq!(orders.unsupported_reason, None);
    assert!(orders.warnings.is_empty(), "{:?}", orders.warnings);
    let mut columns: Vec<_> = orders
        .columns
        .iter()
        .map(|c| {
            assert!(c.is_cdc_capturable, "{c:?}");
            assert_eq!(c.unsupported_reason, None);
            (
                c.name.as_deref().unwrap(),
                c.native_type.as_deref().unwrap(),
                c.suggested_type.clone(),
                c.is_primary_key,
            )
        })
        .collect();
    columns.sort_unstable_by_key(|c| c.0);
    assert_eq!(
        columns,
        [
            ("customer_id", "integer", CdcColumnType::Default, false),
            ("data", "jsonb", CdcColumnType::Json, false),
            ("id", "integer", CdcColumnType::Default, true),
            ("photo", "bytea", CdcColumnType::Attachment, false),
            ("total", "numeric", CdcColumnType::Default, false),
        ]
    );
    let [customer] = &orders.foreign_keys[..] else {
        panic!("one foreign key: {:?}", orders.foreign_keys);
    };
    assert_eq!(customer.columns, ["customer_id"]);
    assert_eq!(customer.referenced_schema.as_deref(), Some("public"));
    assert_eq!(customer.referenced_table.as_deref(), Some("customers"));
    assert_eq!(customer.referenced_columns, ["id"]);

    // A composite key comes in the key's order.
    let lines = table(&schema.tables, "order_lines");
    assert_eq!(lines.primary_key_columns, ["order_id", "line_no"]);
    assert_eq!(
        lines.foreign_keys[0].referenced_table.as_deref(),
        Some("orders")
    );

    // A table without a key is usable, with a warning about its deletes.
    let notes = table(&schema.tables, "notes");
    assert!(notes.primary_key_columns.is_empty());
    assert_eq!(notes.unsupported_reason, None);
    let [warning] = &notes.warnings[..] else {
        panic!("one warning: {:?}", notes.warnings);
    };
    assert!(warning.contains("REPLICA IDENTITY"), "{warning}");

    // Through the saved connection string, and another schema.
    setup.save_connection().await?;
    let sales = setup
        .store
        .maintenance()
        .send(GetCdcSinkSchemaOperation::with_connection_string_name(CONNECTION).schemas(["sales"]))
        .await?;
    assert!(sales.success(), "{:?}", sales.errors);
    assert_eq!(names(&sales.tables), ["regions"]);
    assert_eq!(
        sales.tables[0].source_table_schema.as_deref(),
        Some("sales")
    );
    assert_eq!(sales.tables[0].primary_key_columns, ["code"]);

    let both = setup
        .store
        .maintenance()
        .send(
            GetCdcSinkSchemaOperation::with_connection_string_name(CONNECTION)
                .schemas(["public", "sales"]),
        )
        .await?;
    assert_eq!(both.tables.len(), 5);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn the_server_reports_what_it_cannot_read() -> TestResult {
    let setup = Setup::new().await?;
    let maintenance = setup.store.maintenance();

    // A connection string that isn't saved: a result with an error, not an error response.
    let missing = maintenance
        .send(GetCdcSinkSchemaOperation::with_connection_string_name(
            "no-such-connection",
        ))
        .await?;
    assert!(!missing.success());
    assert!(missing.tables.is_empty());
    assert!(
        missing.errors[0].contains("no-such-connection"),
        "{:?}",
        missing.errors
    );

    // A schema name that isn't a plain identifier.
    let invalid = maintenance
        .send(
            GetCdcSinkSchemaOperation::with_connection(setup.source.connection_string("inline"))
                .schemas(["not-a-name"]),
        )
        .await?;
    assert!(!invalid.success());
    assert!(
        invalid.errors[0].contains("not-a-name"),
        "{:?}",
        invalid.errors
    );

    // A source nobody answers at.
    let unreachable = maintenance
        .send(GetCdcSinkSchemaOperation::with_connection(
            setup.source.unreachable_connection_string("inline"),
        ))
        .await?;
    assert!(!unreachable.success());
    assert!(unreachable.tables.is_empty());
    assert!(!unreachable.errors.is_empty());

    // A schema nobody has: no tables, and no error.
    let empty = maintenance
        .send(
            GetCdcSinkSchemaOperation::with_connection(setup.source.connection_string("inline"))
                .schemas(["nothing_here"]),
        )
        .await?;
    assert!(empty.success());
    assert!(empty.tables.is_empty());
    Ok(())
}

fn parsed(text: &Option<String>) -> Value {
    serde_json::from_str(text.as_deref().expect("JSON text")).expect("valid JSON")
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn previews_a_mapping() -> TestResult {
    let setup = Setup::new().await?;
    let maintenance = setup.store.maintenance();
    let inline = || setup.source.connection_string("not-saved");

    // The first rows, as upserts: mapped, then patched.
    let preview = maintenance
        .send(
            TestCdcSinkMappingOperation::new(orders_sink("preview"), "orders")
                .connection(inline())
                .source_table_schema("public")
                .max_rows(5),
        )
        .await?;
    assert!(preview.errors.is_empty(), "{:?}", preview.errors);
    // Embedded tables are not part of a preview, and the server says so.
    assert_eq!(preview.warnings.len(), 1, "{:?}", preview.warnings);
    let [first, second] = &preview.results[..] else {
        panic!("two rows: {:?}", preview.results);
    };
    assert_eq!(first.document_id.as_deref(), Some("Orders/1"));
    assert_eq!(first.error, None);
    assert!(!first.would_delete && !first.ignore_deletes);
    assert_eq!(
        first.debug_output.as_deref(),
        Some(&["saw 1".to_owned()][..])
    );
    let document = parsed(&first.document);
    assert_eq!(document["Id"], 1);
    assert_eq!(document["Total"], 12.5);
    assert_eq!(document["Data"], json!({ "gift": true }));
    assert_eq!(document["Big"], false);
    assert_eq!(document["@metadata"]["@collection"], "Orders");
    assert_eq!(document.get("Lines"), None);
    let row = parsed(&first.source_row);
    assert_eq!(row["id"], 1);
    assert_eq!(row["customer_id"], 1);
    assert_eq!(second.document_id.as_deref(), Some("Orders/2"));
    assert_eq!(parsed(&second.document)["Big"], true);

    // One row by its key, as a delete: the delete patch runs, and the document would go.
    setup.save_connection().await?;
    let delete = maintenance
        .send(
            TestCdcSinkMappingOperation::new(orders_sink("preview"), "orders")
                .source_table_schema("public")
                .by_primary_key(["2"])
                .operation(TestCdcSinkOperation::Delete),
        )
        .await?;
    assert!(delete.errors.is_empty(), "{:?}", delete.errors);
    let [row] = &delete.results[..] else {
        panic!("one row: {:?}", delete.results);
    };
    assert_eq!(row.document_id.as_deref(), Some("Orders/2"));
    assert!(row.would_delete);
    assert!(!row.ignore_deletes);
    assert_eq!(row.debug_output.as_deref(), Some(&["bye 2".to_owned()][..]));
    assert_eq!(row.error, None);

    // A table that keeps the documents of deleted rows.
    let mut keeps = orders_sink("preview");
    keeps.tables[0].on_delete = Some(on_delete(None, true));
    let kept = maintenance
        .send(
            TestCdcSinkMappingOperation::new(keeps, "orders")
                .source_table_schema("public")
                .by_primary_key(["2"])
                .operation(TestCdcSinkOperation::Delete),
        )
        .await?;
    assert!(kept.errors.is_empty(), "{:?}", kept.errors);
    assert!(kept.results[0].ignore_deletes);
    assert!(!kept.results[0].would_delete);

    // A patch that throws fails its row, not the preview.
    let mut throws = orders_sink("preview");
    throws.tables[0].patch = Some("if (this.Id == 2) throw 'no second order';".to_owned());
    let thrown = maintenance
        .send(
            TestCdcSinkMappingOperation::new(throws, "orders")
                .source_table_schema("public")
                .max_rows(2),
        )
        .await?;
    assert!(thrown.errors.is_empty(), "{:?}", thrown.errors);
    assert_eq!(thrown.results.len(), 2);
    assert_eq!(thrown.results[0].error, None);
    let error = thrown.results[1].error.as_deref().expect("the row's error");
    assert!(error.contains("no second order"), "{error}");
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_preview_reports_what_it_cannot_run() -> TestResult {
    let setup = Setup::new().await?;
    let maintenance = setup.store.maintenance();
    let inline = || setup.source.connection_string("not-saved");

    // No row with that key.
    let missing_row = maintenance
        .send(
            TestCdcSinkMappingOperation::new(orders_sink("preview"), "orders")
                .connection(inline())
                .source_table_schema("public")
                .by_primary_key(["999"]),
        )
        .await?;
    assert!(missing_row.results.is_empty());
    assert_eq!(missing_row.errors.len(), 1, "{:?}", missing_row.errors);

    // A table the configuration doesn't have.
    let missing_table = maintenance
        .send(
            TestCdcSinkMappingOperation::new(orders_sink("preview"), "customers")
                .connection(inline())
                .source_table_schema("public"),
        )
        .await?;
    assert!(missing_table.results.is_empty());
    assert!(
        missing_table.errors[0].contains("public.customers"),
        "{:?}",
        missing_table.errors
    );

    // No inline connection, and the configuration's connection string isn't saved.
    let no_connection = maintenance
        .send(
            TestCdcSinkMappingOperation::new(orders_sink("preview"), "orders")
                .source_table_schema("public"),
        )
        .await?;
    assert!(no_connection.results.is_empty());
    assert!(
        no_connection.errors[0].contains(CONNECTION),
        "{:?}",
        no_connection.errors
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn runs_a_sink_dry() -> TestResult {
    let setup = Setup::new().await?;
    let maintenance = setup.store.maintenance();

    let check = maintenance
        .send(
            VerifyCdcSinkOperation::new(orders_sink("dry-run"))
                .connection(setup.source.connection_string("not-saved")),
        )
        .await?;
    assert!(check.success, "{:?}", check.error);
    assert_eq!(check.error, None);
    assert_eq!(
        check.completed_tables,
        ["public.orders", "public.order_lines"]
    );

    // RavenDB 7.2.11 runs a dry run only through a connection given with the request: it
    // doesn't look the configuration's saved connection string up, and says so oddly.
    setup.save_connection().await?;
    let saved = maintenance
        .send(VerifyCdcSinkOperation::new(orders_sink("dry-run")))
        .await?;
    assert!(!saved.success);
    assert!(saved.completed_tables.is_empty());
    let error = saved.error.as_deref().expect("the reason");
    assert!(
        error.contains("CDC is not supported for provider ''"),
        "{error}"
    );

    // Nothing is left behind: no task or document here, no publication or slot there.
    let record = maintenance
        .server()
        .send(
            ravendb_client::server_wide::operations::GetDatabaseRecordOperation::new(
                setup.store.database().expect("a default database"),
            ),
        )
        .await?
        .expect("the test database exists")
        .record;
    assert!(record.cdc_sinks.is_empty());
    assert_eq!(setup.document("Orders/1").await?, None);
    assert_eq!(
        setup.source.execute(
            "select (select count(*) from pg_publication)
                  + (select count(*) from pg_replication_slots where database = current_database())"
        )?,
        "0"
    );

    // A table the source doesn't have fails the dry run, in the result.
    let mut wrong = orders_sink("dry-run");
    wrong.tables[0].source_table_name = Some("no_such_table".to_owned());
    wrong.tables[0].embedded_tables.clear();
    let failed = maintenance
        .send(
            VerifyCdcSinkOperation::new(wrong)
                .connection(setup.source.connection_string("not-saved")),
        )
        .await?;
    assert!(!failed.success);
    let error = failed.error.as_deref().expect("the reason");
    assert!(error.contains("no_such_table"), "{error}");
    Ok(())
}

/// The whole way: a sink added with this client copies the rows that are there, and then
/// inserts, updates and deletes. Needs a license: an unlicensed server refuses a CDC sink.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_sink_copies_rows_and_their_changes() -> TestResult {
    let setup = Setup::new().await?;
    setup.save_connection().await?;
    let sink = orders_sink("orders-cdc");
    assert!(sink.validate(true, None)?.is_empty());
    let added = setup
        .store
        .maintenance()
        .send(AddCdcSinkOperation::new(sink))
        .await?;
    assert!(added.task_id > 0);

    // The rows that were there, with their lines embedded and the patch applied.
    let has_lines = |n: usize| {
        move |d: Option<&Value>| {
            d.and_then(|d| d["Lines"].as_array())
                .is_some_and(|lines| lines.len() == n)
        }
    };
    let first = setup
        .wait_for("Orders/1", "the initial load", has_lines(2))
        .await?
        .expect("the document");
    assert_eq!(first["Id"], 1);
    assert_eq!(first["Total"], 12.5);
    assert_eq!(first["Data"], json!({ "gift": true }));
    assert_eq!(first["Big"], false);
    assert_eq!(first["@metadata"]["@collection"], "Orders");
    let mut products: Vec<_> = first["Lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line["Product"].as_str().unwrap().to_owned())
        .collect();
    products.sort_unstable();
    assert_eq!(products, ["ink", "pen"]);
    setup
        .wait_for("Orders/2", "the initial load", has_lines(1))
        .await?;

    // An insert.
    setup.source.execute(
        "insert into orders (customer_id, total) values (1, 250);
         insert into order_lines values (3, 1, 'desk');",
    )?;
    let third = setup
        .wait_for("Orders/3", "the insert", has_lines(1))
        .await?
        .expect("the document");
    assert_eq!(third["Total"], 250.0);
    assert_eq!(third["Big"], true);
    assert_eq!(third["Lines"][0]["Product"], "desk");

    // An update.
    setup
        .source
        .execute("update orders set total = 20 where id = 3")?;
    setup
        .wait_for("Orders/3", "the update", |d| {
            d.is_some_and(|d| d["Total"] == 20.0 && d["Big"] == false)
        })
        .await?;

    // A delete.
    setup.source.execute(
        "delete from order_lines where order_id = 3;
         delete from orders where id = 3;",
    )?;
    setup
        .wait_for("Orders/3", "the delete", |d| d.is_none())
        .await?;
    assert!(setup.document("Orders/1").await?.is_some());
    Ok(())
}
