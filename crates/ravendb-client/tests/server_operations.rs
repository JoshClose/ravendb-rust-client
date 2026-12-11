//! Server operations through `store.maintenance().server()` against a live server.
//!
//! Follows the Node.js client's `test/ServerWide/` tests and test-driver setup (MIT), which
//! create and delete databases with these operations.

use ravendb_client::prelude::*;
use ravendb_client::server_wide::DatabaseRecord;
use ravendb_client::server_wide::operations::{
    CreateDatabaseOperation, DeleteDatabasesOperation, GetDatabaseNamesOperation,
};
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
