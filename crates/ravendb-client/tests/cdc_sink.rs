//! CDC sinks against a live server (7.2): add, update, read back, toggle and delete. No
//! source database runs, so the sinks are only stored.
//!
//! Ported from the Node.js client's `test/Ported/Server/Documents/CdcSinkCrudTest.ts` (MIT):
//! canAddCdcSink, canUpdateCdcSink, canDeleteCdcSink, canGetCdcSinkTaskInfo,
//! canToggleCdcSinkState and canAddMultipleCdcSinks.
//!
//! CDC sinks need a license; the tests skip (with a note) when the server answers with a
//! `LicenseLimitException`, and the toggle test, which enables a sink, needs the
//! `licensed-tests` feature.

#![cfg_attr(not(feature = "licensed-tests"), allow(unused_imports, dead_code))]

use ravendb_client::documents::operations::cdc_sink::{
    AddCdcSinkOperation, CdcColumnMapping, CdcSinkConfiguration, CdcSinkTableConfig,
    UpdateCdcSinkOperation,
};
use ravendb_client::documents::operations::connection_strings::PutConnectionStringOperation;
use ravendb_client::documents::operations::etl::sql::SqlConnectionString;
use ravendb_client::documents::operations::ongoing_tasks::{
    DeleteOngoingTaskOperation, GetOngoingTaskInfoOperation, OngoingTask, OngoingTaskState,
    OngoingTaskType, ToggleOngoingTaskStateOperation,
};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::DatabaseRecord;
use ravendb_client::server_wide::operations::GetDatabaseRecordOperation;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

async fn read_record(
    store: &DocumentStore,
    database: &str,
) -> ravendb_client::Result<DatabaseRecord> {
    Ok(store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(database))
        .await?
        .expect("the test database exists")
        .record)
}

fn sink(name: &str) -> CdcSinkConfiguration {
    let mut table = CdcSinkTableConfig::new("Orders", "orders", ["order_id"]);
    table.source_table_schema = Some("public".to_owned());
    table.columns = vec![
        CdcColumnMapping::new("order_id", "OrderId"),
        CdcColumnMapping::new("customer_id", "CustomerId"),
    ];
    CdcSinkConfiguration::new(name, "test-sql", [table])
}

/// Puts the SQL connection string and adds `sinks`. `Ok(None)` (after a note) when the
/// server's license doesn't allow CDC sinks.
async fn add(
    store: &DocumentStore,
    sinks: impl IntoIterator<Item = CdcSinkConfiguration>,
) -> ravendb_client::Result<Option<Vec<i64>>> {
    let put = store
        .maintenance()
        .send(PutConnectionStringOperation::new(SqlConnectionString::new(
            "test-sql",
            "Server=localhost;Database=TestDb;User Id=sa;Password=pass;",
            "Microsoft.Data.SqlClient",
        )))
        .await?;
    assert!(put.raft_command_index > 0);
    let mut ids = Vec::new();
    for sink in sinks {
        assert!(sink.validate(true, None)?.is_empty());
        match store
            .maintenance()
            .send(AddCdcSinkOperation::new(sink))
            .await
        {
            Ok(result) => {
                assert!(result.task_id > 0);
                assert!(result.raft_command_index > 0);
                ids.push(result.task_id);
            }
            Err(Error::LicenseLimit { .. }) => {
                eprintln!("skipping a test: the server's license doesn't allow CDC sinks");
                return Ok(None);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(Some(ids))
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn add_update_and_delete_a_cdc_sink() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let Some(ids) = add(&store, [sink("test-cdc")]).await? else {
        return Ok(());
    };

    let record = read_record(&store, db.name()).await?;
    assert_eq!(record.cdc_sinks.len(), 1);
    assert_eq!(record.cdc_sinks[0].name.as_deref(), Some("test-cdc"));
    assert_eq!(
        record.cdc_sinks[0].connection_string_name.as_deref(),
        Some("test-sql")
    );
    assert_eq!(record.cdc_sinks[0].tables, sink("test-cdc").tables);

    let mut updated = sink("test-cdc");
    updated.task_id = ids[0];
    updated.tables[0].source_table_name = Some("updated_orders".to_owned());
    let result = store
        .maintenance()
        .send(UpdateCdcSinkOperation::new(ids[0], updated))
        .await?;
    assert!(result.raft_command_index > 0);
    let record = read_record(&store, db.name()).await?;
    assert_eq!(record.cdc_sinks.len(), 1);
    assert_eq!(
        record.cdc_sinks[0].tables[0].source_table_name.as_deref(),
        Some("updated_orders")
    );

    store
        .maintenance()
        .send(DeleteOngoingTaskOperation::new(
            result.task_id,
            OngoingTaskType::CdcSink,
        ))
        .await?;
    assert!(read_record(&store, db.name()).await?.cdc_sinks.is_empty());
    Ok(())
}

// Needs a license: an unlicensed server refuses to enable a CDC sink.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn cdc_sink_task_info_and_toggle() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let mut disabled = sink("test-cdc");
    disabled.disabled = true;
    let Some(ids) = add(&store, [disabled]).await? else {
        return Ok(());
    };

    let task = store
        .maintenance()
        .send(GetOngoingTaskInfoOperation::by_name(
            "test-cdc",
            OngoingTaskType::CdcSink,
        ))
        .await?;
    let Some(OngoingTask::CdcSink(task)) = task else {
        panic!("a CDC sink: {task:?}");
    };
    assert_eq!(task.task_id, ids[0]);
    assert!(task.error.is_none());
    assert_eq!(task.task_state, OngoingTaskState::Disabled);
    assert!(task.configuration.as_ref().unwrap().disabled);
    assert_eq!(task.connection_string_name.as_deref(), Some("test-sql"));
    assert!(
        store
            .maintenance()
            .send(GetOngoingTaskInfoOperation::by_name(
                "non-existing",
                OngoingTaskType::CdcSink,
            ))
            .await?
            .is_none()
    );

    for disable in [false, true, false] {
        store
            .maintenance()
            .send(ToggleOngoingTaskStateOperation::new(
                ids[0],
                OngoingTaskType::CdcSink,
                disable,
            ))
            .await?;
        assert_eq!(
            read_record(&store, db.name()).await?.cdc_sinks[0].disabled,
            disable
        );
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn add_several_cdc_sinks() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if add(&store, [sink("cdc-sink-1"), sink("cdc-sink-2")])
        .await?
        .is_none()
    {
        return Ok(());
    }
    let record = read_record(&store, db.name()).await?;
    let mut names: Vec<_> = record
        .cdc_sinks
        .iter()
        .filter_map(|s| s.name.as_deref())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["cdc-sink-1", "cdc-sink-2"]);
    Ok(())
}
