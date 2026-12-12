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

    // ANCHOR: test_driver
    use futures_util::TryStreamExt;
    use ravendb_client::documents::indexes::IndexDefinition;
    use ravendb_client::documents::operations::indexes::PutIndexesOperation;
    use ravendb_client::documents::queries::IndexQuery;
    use ravendb_test_driver::{DocumentStoreOptions, TestDriver};
    use std::time::Duration;

    /// The hooks every test of this module shares, like a C# class deriving from
    /// `RavenTestDriver`.
    fn driver() -> TestDriver {
        TestDriver::new()
            .database_prefix("users")
            .conventions(|c| c.max_number_of_requests_per_session(50))
            .setup_database(|store| async move {
                let index = IndexDefinition::builder("Users/ByName")
                    .map("from u in docs.Users select new { u.Name }")
                    .build()?;
                store
                    .maintenance()
                    .send(PutIndexesOperation::new([index]))
                    .await?;
                let user = json!({ "Name": "Jane", "@metadata": { "@collection": "Users" } });
                let mut put = PutDocumentCommand::new("users/1", None, &user)?;
                store
                    .request_executor(None)?
                    .execute(&mut put, None)
                    .await?;
                Ok(())
            })
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn finds_users_by_name() -> Result<(), Box<dyn std::error::Error>> {
        // A database of its own, set up by the hooks, with its indexes caught up.
        let store = driver()
            .document_store_with(
                DocumentStoreOptions::new().wait_for_indexing_timeout(Duration::from_secs(30)),
            )
            .await?;

        // The index caught up, so a stream sees every document.
        let mut session = store.open_session()?;
        let query = IndexQuery::new("from index 'Users/ByName' where Name = 'Jane'");
        let users: Vec<_> = session
            .advanced()
            .stream_query::<serde_json::Value>(query)
            .await?
            .try_collect()
            .await?;
        assert_eq!(users.len(), 1);

        // Dropping the store deletes its database; `close` does it now and reports errors.
        store.close().await?;
        Ok(())
    }
    // ANCHOR_END: test_driver

    // ANCHOR: configure_server
    use ravendb_test_driver::TestServerOptions;

    /// Call before any test asks for the shared server, for example from the helper that
    /// builds the driver. Fails once the server has started.
    #[allow(dead_code)]
    fn configure_server() -> ravendb_test_driver::Result<()> {
        ravendb_test_driver::configure_server(
            TestServerOptions::default()
                .license_file("ravendb-license.json")
                .setting("Indexing.MapBatchSize", "128"),
        )
    }
    // ANCHOR_END: configure_server
}
