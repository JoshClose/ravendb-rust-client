//! Samples for `book/src/client-api/document-store.md`.

// ANCHOR: create_store
use ravendb_client::prelude::*;
use std::time::Duration;

/// Creates a store whose default database is `database`.
///
/// `initialize` checks the URLs but doesn't contact the server: the client connects on the
/// first request.
pub fn create_store(url: &str, database: &str) -> Result<DocumentStore> {
    let conventions = DocumentConventions::builder()
        .request_timeout(Duration::from_secs(30))
        .build()?;
    DocumentStore::builder()
        .urls([url])
        .database(database)
        .conventions(conventions)
        .initialize()
}
// ANCHOR_END: create_store

// ANCHOR: raw_commands
use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use serde_json::{Value, json};

/// Stores `users/1` and loads it back with raw commands.
pub async fn put_and_load(store: &DocumentStore) -> Result<Option<Value>> {
    let executor = store.request_executor(None)?;

    let user = json!({ "Name": "John", "@metadata": { "@collection": "Users" } });
    let mut put = PutDocumentCommand::new("users/1", None, &user)?;
    executor.execute(&mut put, None).await?;

    let mut get = GetDocumentsCommand::new("users/1");
    executor.execute(&mut get, None).await?;
    // `None` when the document doesn't exist.
    Ok(get
        .into_result()
        .and_then(|result| result.results.into_iter().next()))
}
// ANCHOR_END: raw_commands

// ANCHOR: server_operations
use ravendb_client::server_wide::operations::GetDatabaseNamesOperation;

/// Lists the first 100 databases on the server.
pub async fn database_names(store: &DocumentStore) -> Result<Vec<String>> {
    store
        .maintenance()
        .server()
        .send(GetDatabaseNamesOperation::new(0, 100))
        .await
}
// ANCHOR_END: server_operations

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creating_a_store_needs_no_server_or_runtime() {
        let store = create_store("http://localhost:8080", "Northwind").unwrap();
        assert_eq!(store.database(), Some("Northwind"));
        assert!(matches!(
            create_store("not a url", "Northwind"),
            Err(Error::InvalidOperation { .. })
        ));
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn stores_loads_and_lists() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = create_store(db.server_url(), db.name())?;

        let user = put_and_load(&store).await?.expect("users/1 exists");
        assert_eq!(user["Name"], "John");
        assert!(database_names(&store).await?.iter().any(|n| n == db.name()));

        store.close().await;
        db.delete().await?;
        Ok(())
    }
}
