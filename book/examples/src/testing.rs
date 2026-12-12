//! Samples for `book/src/testing.md`.

#[cfg(test)]
mod tests {
    // ANCHOR: test_with_database
    use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
    use ravendb_client::prelude::*;
    use serde_json::json;

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn stores_and_loads_a_document() -> Result<(), Box<dyn std::error::Error>> {
        // A new, empty database on the test server.
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        let executor = store.request_executor(None)?;

        let user = json!({ "Name": "John", "@metadata": { "@collection": "Users" } });
        let mut put = PutDocumentCommand::new("users/1", None, &user)?;
        executor.execute(&mut put, None).await?;

        let mut get = GetDocumentsCommand::new("users/1");
        executor.execute(&mut get, None).await?;
        let loaded = get.into_result().expect("users/1 exists");
        assert_eq!(loaded.results[0]["Name"], "John");

        store.close().await;
        db.delete().await?;
        Ok(())
    }
    // ANCHOR_END: test_with_database
}
