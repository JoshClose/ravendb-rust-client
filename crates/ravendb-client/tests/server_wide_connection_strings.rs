//! Server-wide connection strings (RavenDB 7.2): put, read, remove, and how the server copies
//! them into database records.
//!
//! Ported from the Java client's
//! `test/serverwide/connectionStrings/ServerWideConnectionStringsTest.java` (MIT). A
//! server-wide connection string reaches every database on the server, so these tests live
//! in their own test binary (cargo runs binaries one at a time) and each removes what it adds.

use ravendb_client::DocumentStore;
use ravendb_client::documents::operations::connection_strings::{
    ConnectionStringType, GetConnectionStringsOperation,
};
use ravendb_client::documents::operations::etl::RavenConnectionString;
use ravendb_client::exceptions::Error;
use ravendb_client::server_wide::operations::connection_strings::{
    AnyConnectionString, GetServerWideConnectionStringsOperation,
    PutServerWideConnectionStringOperation, RemoveServerWideConnectionStringOperation,
    ServerWideConnectionString,
};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

fn raven_server_wide(
    name: &str,
    database: &str,
    url: &str,
    excluded: Option<&str>,
) -> ServerWideConnectionString {
    let server_wide =
        ServerWideConnectionString::new(RavenConnectionString::new(name, database, [url]));
    match excluded {
        Some(database) => server_wide.excluding([database]),
        None => server_wide,
    }
}

/// Puts `connection_string`, or returns `false` when the server's license has no server-wide
/// connection strings (a license older than 7.2.5 rejects the request).
async fn put_or_skip(
    store: &DocumentStore,
    connection_string: ServerWideConnectionString,
) -> Result<bool, Error> {
    match store
        .maintenance()
        .server()
        .send(PutServerWideConnectionStringOperation::new(
            connection_string,
        )?)
        .await
    {
        Ok(result) => {
            assert!(result.raft_command_index > 0);
            Ok(true)
        }
        Err(e)
            if matches!(e, Error::LicenseLimit { .. })
                || e.to_string().contains("ServerWideConnectionStrings") =>
        {
            eprintln!("skipping: the server's license has no server-wide connection strings ({e})");
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

async fn remove(store: &DocumentStore, name: &str) -> Result<(), Error> {
    let mut connection_string = RavenConnectionString::default();
    connection_string.name = Some(name.to_owned());
    store
        .maintenance()
        .server()
        .send(RemoveServerWideConnectionStringOperation::new(
            &connection_string,
        )?)
        .await?;
    Ok(())
}

async fn database_raven_connection_strings(store: &DocumentStore) -> Result<Vec<String>, Error> {
    let result = store
        .maintenance()
        .send(GetConnectionStringsOperation::new())
        .await?;
    Ok(result.raven_connection_strings.into_keys().collect())
}

// Java canCreateGetAndDeleteServerWideConnectionString.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_get_and_delete_a_server_wide_connection_string() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let server = store.maintenance().server();

    let added = raven_server_wide("swcs/crud", "someDatabase", db.server_url(), None);
    if !put_or_skip(&store, added).await? {
        return Ok(());
    }
    let result = async {
        let read = server
            .send(GetServerWideConnectionStringsOperation::by_name(
                "swcs/crud",
                ConnectionStringType::Raven,
            )?)
            .await?;
        assert_eq!(read.results.len(), 1);
        let fetched = &read.results[0];
        assert_eq!(fetched.name(), Some("swcs/crud"));
        assert_eq!(
            fetched.connection_string_type(),
            ConnectionStringType::Raven
        );
        let Some(AnyConnectionString::Raven(raven)) = &fetched.connection_string else {
            panic!("a RavenDB connection string: {fetched:?}");
        };
        assert_eq!(raven.database.as_deref(), Some("someDatabase"));
        Ok::<(), Error>(())
    }
    .await;
    remove(&store, "swcs/crud").await?;
    result?;

    let all = server
        .send(GetServerWideConnectionStringsOperation::new())
        .await?;
    assert!(all.results.iter().all(|c| c.name() != Some("swcs/crud")));

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Java serverWideConnectionStringIsPropagatedToDatabases.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_server_wide_connection_string_reaches_the_databases() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let added = raven_server_wide("swcs/propagated", "someDatabase", db.server_url(), None);
    if !put_or_skip(&store, added).await? {
        return Ok(());
    }
    let names = database_raven_connection_strings(&store).await;
    remove(&store, "swcs/propagated").await?;
    let names = names?;
    assert!(
        names.iter().any(|n| n.contains("swcs/propagated")),
        "the database record should have the connection string: {names:?}"
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Java excludedDatabasesAreRespected.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn excluded_databases_dont_get_the_connection_string() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let added = raven_server_wide(
        "swcs/excluded",
        "someDatabase",
        db.server_url(),
        Some(db.name()),
    );
    if !put_or_skip(&store, added).await? {
        return Ok(());
    }
    let names = database_raven_connection_strings(&store).await;
    remove(&store, "swcs/excluded").await?;
    let names = names?;
    assert!(
        names.iter().all(|n| !n.contains("swcs/excluded")),
        "an excluded database should not have the connection string: {names:?}"
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}
