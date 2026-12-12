//! Server operations through `store.maintenance().server()` against a live server.
//!
//! Follows the Node.js client's `test/ServerWide/` tests and test-driver setup (MIT), which
//! create and delete databases with these operations; `test/ServerWide/
//! GetDatabaseRecordTest.ts`, `test/Ported/Documents/Commands/CanGetBuildNumberTest.ts` and
//! `test/Ported/CompactTest.ts` are ported below.

use ravendb_client::documents::commands::PutDocumentCommand;
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::{
    CompactDatabaseOperation, CreateDatabaseCommand, CreateDatabaseOperation,
    DatabaseRecordBuilder, DeleteDatabasesOperation, GetBuildNumberOperation,
    GetDatabaseNamesOperation, GetDatabaseRecordOperation,
};
use ravendb_client::server_wide::{CompactSettings, DatabaseLockMode, DatabaseRecord};
use std::time::{Duration, Instant};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_list_and_delete_databases() -> TestResult {
    let server = ravendb_test_driver::TestServer::shared().await?;
    let store = server.store()?;
    let name = format!("rust_client_{}", uuid::Uuid::new_v4().simple());

    let result = store
        .maintenance()
        .server()
        .send(CreateDatabaseOperation::new(DatabaseRecord::new(&name))?)
        .await?;
    assert_eq!(result.name.as_deref(), Some(name.as_str()));
    assert!(result.raft_command_index > 0);

    let names = store
        .maintenance()
        .server()
        .send(GetDatabaseNamesOperation::new(0, i32::MAX))
        .await?;
    assert!(names.contains(&name));

    // Creating it again fails: the server answers 409 with a ConcurrencyException.
    let error = store
        .maintenance()
        .server()
        .send(CreateDatabaseOperation::new(DatabaseRecord::new(&name))?)
        .await
        .unwrap_err();
    assert!(matches!(&error, Error::Concurrency { .. }), "{error:?}");

    let result = store
        .maintenance()
        .server()
        .send(DeleteDatabasesOperation::new(&name, true))
        .await?;
    assert!(result.raft_command_index > 0);

    let started = Instant::now();
    loop {
        let names = store
            .maintenance()
            .server()
            .send(GetDatabaseNamesOperation::new(0, i32::MAX))
            .await?;
        if !names.contains(&name) {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "database not deleted"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn operations_go_to_the_requested_database() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    // A database-level executor for a missing database reports it.
    let error = store
        .request_executor(Some("no_such_database"))?
        .execute(
            &mut ravendb_client::documents::commands::GetDocumentsCommand::new("users/1"),
            None,
        )
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::DatabaseDoesNotExist { .. }),
        "{error:?}"
    );

    // Executors are shared per database, case-insensitively.
    let a = store.request_executor(None)?;
    let b = store.request_executor(Some(&db.name().to_uppercase()))?;
    assert!(std::sync::Arc::ptr_eq(&a, &b));

    store.close().await;
    db.delete().await?;
    Ok(())
}

async fn wait_until_deleted(store: &DocumentStore, name: &str) -> TestResult {
    let started = Instant::now();
    loop {
        let names = store
            .maintenance()
            .server()
            .send(GetDatabaseNamesOperation::new(0, i32::MAX))
            .await?;
        if !names.iter().any(|n| n == name) {
            return Ok(());
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "database not deleted"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Writes a record over an existing one (C#'s `UpdateDatabaseOperation`, Phase 5), through
/// the public `CreateDatabaseCommand` with an etag.
struct UpdateRecord(DatabaseRecord, i64);

impl ServerOperation for UpdateRecord {
    type Command = CreateDatabaseCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> ravendb_client::Result<Self::Command> {
        CreateDatabaseCommand::new(self.0.clone(), 1, Some(self.1))
    }
}

// Node GetDatabaseRecordTest, plus a database created with the record builder.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_read_database_records() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(db.name()))
        .await?
        .expect("the test database exists");
    assert_eq!(record.database_name, db.name());
    assert!(record.etag > 0);
    let topology = record.topology.as_ref().expect("a topology");
    assert_eq!(topology.count(), 1);
    assert!(record.validate_topology_nodes());

    let missing = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new("no_such_database"))
        .await?;
    assert!(missing.is_none());

    let name = format!("rust_client_{}", uuid::Uuid::new_v4().simple());
    let result = store
        .maintenance()
        .server()
        .send(CreateDatabaseOperation::new(
            DatabaseRecordBuilder::regular(&name)?
                .with_lock_mode(DatabaseLockMode::PreventDeletesError)
                .disabled()
                .with_settings([("Indexing.MapBatchSize", "128")]),
        )?)
        .await?;
    assert_eq!(result.topology.map(|t| t.count()), Some(1));
    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(&name))
        .await?
        .expect("the new database exists");
    assert_eq!(record.lock_mode, DatabaseLockMode::PreventDeletesError);
    // Documents compression needs a license, so it is checked by the unit tests only.
    assert!(record.disabled);
    assert_eq!(record.settings["Indexing.MapBatchSize"], "128");

    // The lock mode prevents the deletion.
    let error = store
        .maintenance()
        .server()
        .send(DeleteDatabasesOperation::new(&name, true))
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("PreventDeletesError") || error.to_string().contains("lock"),
        "{error:?}"
    );

    // Unlock it by writing the record back with its etag, then delete it from its node.
    let mut unlocked = record.record.clone();
    unlocked.lock_mode = DatabaseLockMode::Unlock;
    store
        .maintenance()
        .server()
        .send(UpdateRecord(unlocked, record.etag))
        .await?;
    let node_tag = record.topology.as_ref().unwrap().members[0].clone();
    store
        .maintenance()
        .server()
        .send(
            DeleteDatabasesOperation::new(&name, true)
                .from_node(node_tag)
                .time_to_wait_for_confirmation(Duration::from_secs(10)),
        )
        .await?;
    wait_until_deleted(&store, &name).await?;

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node CanGetBuildNumberTest.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_build_number() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let build = store
        .maintenance()
        .server()
        .send(GetBuildNumberOperation::new())
        .await?;
    let product_version = build.product_version.expect("a product version");
    assert!(
        build
            .full_version
            .is_some_and(|v| v.starts_with(&product_version))
    );
    assert!(build.build_version > 0);

    // The same through the executor of the node holding the test database; tags are
    // case-insensitive.
    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(db.name()))
        .await?
        .expect("the test database exists");
    let tag = record.topology.as_ref().unwrap().members[0].clone();
    let on_node = store
        .maintenance()
        .server()
        .for_node(&tag.to_lowercase())
        .await?;
    assert_eq!(on_node.node_tag(), Some(tag.as_str()));
    let build = on_node.send(GetBuildNumberOperation::new()).await?;
    assert!(build.product_version.is_some());

    let error = store
        .maintenance()
        .server()
        .for_node("Z")
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("Could not find node 'Z'"),
        "{error:?}"
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node CompactTest "can compact database"; the Docker server stores data on disk, so the
// compaction completes instead of failing as on the in-memory test servers.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_compact_database() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let mut put =
        PutDocumentCommand::new("users/1", None, &serde_json::json!({ "lastName": "user1" }))?;
    store
        .request_executor(None)?
        .execute(&mut put, None)
        .await?;

    let operation = store
        .maintenance()
        .server()
        .start(CompactDatabaseOperation::new(
            CompactSettings::new(db.name()).documents(true),
        ))
        .await?;
    assert!(operation.node_tag().is_some());
    let result = operation
        .wait_for_completion_with_timeout(Duration::from_secs(60))
        .await?
        .expect("a compaction result");
    assert!(
        result.message().is_some_and(|m| !m.is_empty())
            || matches!(
                result,
                ravendb_client::documents::operations::OperationResult::Other(_)
            ),
        "{result:?}"
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}
