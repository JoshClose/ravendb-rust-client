//! Integration tests of the public test-driver API (`TestDriver`, `configure_server`,
//! `TestServerOptions`): they need a RavenDB server, from `RAVENDB_TEST_URL` or Docker.
//!
//! The behavior follows C#'s `Raven.TestDriver/RavenTestDriver.cs` (read for behavior only;
//! the upstream tests are not copied).

use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::documents::indexes::IndexDefinition;
use ravendb_client::documents::operations::indexes::{PutIndexesOperation, StopIndexOperation};
use ravendb_client::documents::smuggler::DatabaseSmugglerExportOptions;
use ravendb_client::server_wide::operations::GetDatabaseRecordOperation;
use ravendb_client::{DocumentStore, RavenCommand};
use ravendb_test_driver::{
    DocumentStoreOptions, Error, TestDriver, TestServer, TestServerOptions, configure_server,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn std::error::Error>>;

async fn put(store: &DocumentStore, id: &str, collection: &str, mut body: Value) -> TestResult {
    body["@metadata"] = json!({ "@collection": collection });
    let mut command = PutDocumentCommand::new(id, None, &body)?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(())
}

async fn get(store: &DocumentStore, id: &str) -> Result<Option<Value>, Box<dyn std::error::Error>> {
    let mut command = GetDocumentsCommand::new(id);
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(command
        .into_result()
        .and_then(|r| r.results.into_iter().next())
        .filter(|d| !d.is_null()))
}

async fn wait_until_absent(server: &TestServer, name: &str) {
    let started = Instant::now();
    while server.database_exists(name).await.unwrap() {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "database {name} was not deleted"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Every hook runs, in C#'s order, and dropping the store deletes its database.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn document_store_runs_the_hooks_and_drop_deletes_the_database() -> TestResult {
    let driver = TestDriver::new()
        .database_prefix("driver_hooks")
        .pre_configure_database(|record| {
            record
                .settings
                .insert("Indexing.MapBatchSize".into(), "128".into());
        })
        .conventions(|c| c.max_number_of_requests_per_session(77))
        .pre_initialize(|builder| builder.identifier("driver-test"))
        .setup_database(|store| async move {
            let body = json!({ "Name": "seeded", "@metadata": { "@collection": "Users" } });
            let mut command = PutDocumentCommand::new("users/seed", None, &body)?;
            store
                .request_executor(None)?
                .execute(&mut command, None)
                .await?;
            Ok(())
        });

    let store = driver.document_store().await?;
    let name = store.database_name().to_owned();
    assert!(name.starts_with("driver_hooks_"), "{name}");
    assert_eq!(store.database(), Some(name.as_str()));
    assert_eq!(store.conventions().max_number_of_requests_per_session(), 77);
    assert!(store.conventions().disable_topology_cache());
    assert!(
        store.identifier().contains("driver-test"),
        "{}",
        store.identifier()
    );

    // PreConfigureDatabase changed the record the database was created from.
    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(&name))
        .await?
        .expect("the database exists");
    assert_eq!(
        record.record.settings.get("Indexing.MapBatchSize"),
        Some(&"128".to_owned())
    );
    // SetupDatabase ran against the new database.
    assert_eq!(get(&store, "users/seed").await?.unwrap()["Name"], "seeded");

    let server = TestServer::shared().await?;
    drop(store);
    wait_until_absent(&server, &name).await;
    Ok(())
}

/// `close` closes the store and deletes the database, reporting errors.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn close_deletes_the_database() -> TestResult {
    let store = TestDriver::new().document_store().await?;
    let name = store.database_name().to_owned();
    assert!(name.starts_with("test_"), "{name}");
    let server = TestServer::shared().await?;
    assert!(server.database_exists(&name).await?);
    store.close().await?;
    assert!(!server.database_exists(&name).await?);
    Ok(())
}

/// A failing setup hook fails `document_store` with `Error::Setup`, and the database it
/// created is deleted again.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_failing_setup_hook_deletes_the_database() -> TestResult {
    let prefix = format!("driver_setup_{}", std::process::id());
    let driver = TestDriver::new()
        .database_prefix(prefix.clone())
        .setup_database(|_store| async { Err("no seed data".into()) });
    let error = driver.document_store().await.unwrap_err();
    assert!(matches!(error, Error::Setup(_)), "{error:?}");
    assert!(error.to_string().contains("no seed data"), "{error}");

    let server = TestServer::shared().await?;
    let started = Instant::now();
    while server
        .database_names()
        .await?
        .iter()
        .any(|n| n.starts_with(&prefix))
    {
        assert!(started.elapsed() < Duration::from_secs(30), "not deleted");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

fn users_by_name() -> Result<IndexDefinition, ravendb_client::Error> {
    IndexDefinition::builder("Users/ByName")
        .map("from u in docs.Users select new { u.Name }")
        .build()
}

/// `wait_for_indexing` returns once the index caught up, and `DocumentStoreOptions` waits
/// after the setup hook.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn wait_for_indexing_waits_until_the_indexes_are_not_stale() -> TestResult {
    let driver = TestDriver::new().setup_database(|store| async move {
        store
            .maintenance()
            .send(PutIndexesOperation::new([users_by_name()?]))
            .await?;
        for i in 0..50 {
            let body =
                json!({ "Name": format!("user {i}"), "@metadata": { "@collection": "Users" } });
            let mut command = PutDocumentCommand::new(format!("users/{i}"), None, &body)?;
            store
                .request_executor(None)?
                .execute(&mut command, None)
                .await?;
        }
        Ok(())
    });
    let store = driver
        .document_store_with(
            DocumentStoreOptions::new().wait_for_indexing_timeout(Duration::from_secs(30)),
        )
        .await?;
    let statistics = store
        .maintenance()
        .send(ravendb_client::documents::operations::GetStatisticsOperation::new())
        .await?;
    assert_eq!(statistics.indexes.len(), 1);
    assert!(!statistics.indexes[0].is_stale);

    put(&store, "users/late", "Users", json!({ "Name": "late" })).await?;
    store.wait_for_indexing(None).await?;
    ravendb_test_driver::wait_for_indexing(&store, None, Some(Duration::from_secs(30))).await?;
    store.close().await?;
    Ok(())
}

/// An index that stays stale makes `wait_for_indexing` fail with C#'s timeout message.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn wait_for_indexing_times_out_on_a_stale_index() -> TestResult {
    let store = TestDriver::new().document_store().await?;
    store
        .maintenance()
        .send(PutIndexesOperation::new([users_by_name()?]))
        .await?;
    store.wait_for_indexing(None).await?;
    store
        .maintenance()
        .send(StopIndexOperation::new("Users/ByName"))
        .await?;
    put(&store, "users/1", "Users", json!({ "Name": "stale" })).await?;

    let error = store
        .wait_for_indexing(Some(Duration::from_millis(1500)))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Timeout(_)), "{error:?}");
    assert!(
        error
            .to_string()
            .contains("The indexes stayed stale for more than 1.5s."),
        "{error}"
    );
    store.close().await?;
    Ok(())
}

/// `import_dump` imports the dump into every database the driver creates (C#'s
/// `DatabaseDumpFilePath`), before the setup hook runs.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn import_dump_fills_every_new_database() -> TestResult {
    let dir = std::env::temp_dir().join(format!("ravendb-driver-dump-{}", uuid_like()));
    std::fs::create_dir_all(&dir)?;
    let dump = dir.join("users.ravendbdump");

    let source = TestDriver::new().document_store().await?;
    put(
        &source,
        "users/1",
        "Users",
        json!({ "Name": "from the dump" }),
    )
    .await?;
    source
        .smuggler()
        .export(&DatabaseSmugglerExportOptions::new(), &dump)
        .await?
        .wait_for_completion()
        .await?;
    source.close().await?;

    let driver = TestDriver::new()
        .import_dump(&dump)
        .setup_database(|store| async move {
            // The dump is imported before the setup hook runs.
            let mut command = GetDocumentsCommand::new("users/1");
            store
                .request_executor(None)?
                .execute(&mut command, None)
                .await?;
            assert!(command.into_result().is_some(), "imported before setup");
            Ok(())
        });
    for _ in 0..2 {
        let store = driver.document_store().await?;
        assert_eq!(
            get(&store, "users/1").await?.unwrap()["Name"],
            "from the dump"
        );
        store.close().await?;
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

/// Like C#'s `ConfigureServer`, configuring the shared server after it started fails.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn configure_server_fails_once_the_shared_server_started() -> TestResult {
    TestServer::shared().await?;
    let error = configure_server(TestServerOptions::default()).unwrap_err();
    assert!(matches!(error, Error::Config(_)), "{error:?}");
    Ok(())
}

/// Many databases created at once all succeed: the driver throttles creation and retries the
/// `408` a fresh server answers when overloaded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a RavenDB server"]
async fn concurrent_database_creation_succeeds() -> TestResult {
    let creations = (0..12).map(|_| tokio::spawn(ravendb_test_driver::database()));
    let mut databases = Vec::new();
    for creation in creations {
        databases.push(creation.await??);
    }
    let server = TestServer::shared().await?;
    let names = server.database_names().await?;
    for db in &databases {
        assert!(names.contains(&db.name().to_owned()), "{}", db.name());
    }
    for db in databases {
        db.delete().await?;
    }
    Ok(())
}

/// Server settings reach a container the driver starts, as `RAVEN_…` environment variables.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn settings_reach_a_dedicated_container() -> TestResult {
    let server = TestServer::start_with(
        TestServerOptions::default()
            .url(None)
            .without_license()
            .setting("Indexing.MapBatchSize", "128"),
    )
    .await?;
    let container = server
        .container_name()
        .expect("the driver started a container");
    let output = std::process::Command::new("docker")
        .args(["inspect", "--format", "{{json .Config.Env}}", container])
        .output()?;
    let env: Vec<String> = serde_json::from_slice(&output.stdout)?;
    assert!(
        env.iter().any(|e| e == "RAVEN_Indexing_MapBatchSize=128"),
        "{env:?}"
    );
    assert!(
        !env.iter().any(|e| e.starts_with("RAVEN_License=")),
        "no license"
    );
    // The server works with the setting.
    let db = server.create_database().await?;
    db.delete().await?;
    Ok(())
}

fn uuid_like() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )
}
