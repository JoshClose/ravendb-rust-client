//! Samples for the "Operations" page (`book/src/client-api/operations.md`).

// ANCHOR: statistics
use ravendb_client::documents::operations::GetStatisticsOperation;
use ravendb_client::prelude::*;

/// Counts the documents of the store's default database.
pub async fn count_documents(store: &DocumentStore) -> Result<i64> {
    let statistics = store
        .maintenance()
        .send(GetStatisticsOperation::new())
        .await?;
    Ok(statistics.count_of_documents)
}
// ANCHOR_END: statistics

// ANCHOR: for_database
/// Counts the documents of another database through the same store.
pub async fn count_documents_in(store: &DocumentStore, database: &str) -> Result<i64> {
    let statistics = store
        .maintenance()
        .for_database(database)
        .send(GetStatisticsOperation::new())
        .await?;
    Ok(statistics.count_of_documents)
}
// ANCHOR_END: for_database

// ANCHOR: identities
use ravendb_client::documents::operations::identities::{
    GetIdentitiesOperation, NextIdentityForOperation, SeedIdentityForOperation,
};

/// Moves the `orders` identity to at least 1000 and returns the next value.
pub async fn reserve_order_number(store: &DocumentStore) -> Result<i64> {
    let maintenance = store.maintenance();
    // Without `force_update` the server only raises the value, never lowers it.
    maintenance
        .send(SeedIdentityForOperation::new("orders", 1000, false)?)
        .await?;
    let next = maintenance
        .send(NextIdentityForOperation::new("orders")?)
        .await?;

    let identities = maintenance.send(GetIdentitiesOperation::new()).await?;
    assert_eq!(identities.get("orders|"), Some(&next));
    Ok(next)
}
// ANCHOR_END: identities

// ANCHOR: long_running
use ravendb_client::documents::operations::{DeleteByQueryOperation, OperationResult};
use std::time::Duration;

/// Deletes the cheap orders and returns how many documents went.
pub async fn delete_cheap_orders(store: &DocumentStore) -> Result<i64> {
    let operation = store
        .operations()
        .start(DeleteByQueryOperation::new("from Orders where Freight < 1"))
        .await?;
    println!(
        "operation {} runs on {:?}",
        operation.id(),
        operation.node_tag()
    );

    let result = operation
        .wait_for_completion_with_timeout(Duration::from_secs(60))
        .await?;
    Ok(result
        .as_ref()
        .and_then(OperationResult::as_bulk)
        .map_or(0, |bulk| bulk.total))
}
// ANCHOR_END: long_running

// ANCHOR: patch_by_query
use ravendb_client::documents::operations::{OperationProgress, PatchByQueryOperation};
use ravendb_client::documents::queries::{IndexQuery, QueryOperationOptions};

/// Raises the freight of every order shipped to `country`, reporting progress.
pub async fn raise_freight(store: &DocumentStore, country: &str) -> Result<()> {
    let query = IndexQuery::new(
        "from Orders where ShipTo.Country = $country update { this.Freight += 1; }",
    )
    .with_parameter("country", country)?;
    let options = QueryOperationOptions::new()
        .stale_timeout(Duration::from_secs(10))
        .max_ops_per_second(500)?;

    store
        .operations()
        .start(PatchByQueryOperation::new(query).options(options))
        .await?
        .on_progress(|progress| {
            if let OperationProgress::Determinate(p) = progress {
                println!("{} of {}", p.processed, p.total);
            }
        })
        .wait_for_completion()
        .await?;
    Ok(())
}
// ANCHOR_END: patch_by_query

// ANCHOR: by_query_builder
/// Deletes the orders shipped to `country`, with the query written with the query builder.
pub async fn delete_orders_to(store: &DocumentStore, country: &str) -> Result<()> {
    let query = {
        let mut session = store.open_session()?;
        session
            .query_collection::<serde_json::Value>("Orders")
            .where_equals("ShipTo.Country", country)
            .index_query()?
    };
    store
        .operations()
        .start(
            // Wait for the index to catch up with recent changes rather than fail.
            DeleteByQueryOperation::new(query)
                .options(QueryOperationOptions::new().stale_timeout(Duration::from_secs(10))),
        )
        .await?
        .wait_for_completion()
        .await?;
    Ok(())
}
// ANCHOR_END: by_query_builder

// ANCHOR: create_database
use ravendb_client::server_wide::operations::{
    CreateDatabaseOperation, DatabaseRecordBuilder, GetDatabaseRecordOperation,
};

/// Creates a database on two nodes of a cluster and reads its record back.
pub async fn create_replicated_database(store: &DocumentStore, name: &str) -> Result<()> {
    let record = DatabaseRecordBuilder::regular(name)?
        .with_replication_factor(2)
        .with_settings([("Indexing.MapBatchSize", "1024")]);
    let result = store
        .maintenance()
        .server()
        .send(CreateDatabaseOperation::new(record)?)
        .await?;
    println!("created on {:?}", result.nodes_added_to);

    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(name))
        .await?
        .expect("the database was just created");
    println!("record etag {}", record.etag);
    Ok(())
}
// ANCHOR_END: create_database

// ANCHOR: delete_database
use ravendb_client::server_wide::operations::DeleteDatabasesOperation;

/// Deletes a database and its files from every node, waiting up to 30 seconds for the nodes
/// to confirm.
pub async fn delete_database(store: &DocumentStore, name: &str) -> Result<()> {
    store
        .maintenance()
        .server()
        .send(
            DeleteDatabasesOperation::new(name, true)
                .time_to_wait_for_confirmation(Duration::from_secs(30)),
        )
        .await?;
    Ok(())
}
// ANCHOR_END: delete_database

// ANCHOR: for_node
use ravendb_client::server_wide::operations::GetBuildNumberOperation;

/// Reads the version of the server running node `tag`.
pub async fn version_of(store: &DocumentStore, tag: &str) -> Result<Option<String>> {
    let on_node = store.maintenance().server().for_node(tag).await?;
    let build = on_node.send(GetBuildNumberOperation::new()).await?;
    Ok(build.full_version)
}
// ANCHOR_END: for_node

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::documents::commands::PutDocumentCommand;
    use serde_json::json;

    #[test]
    fn invalid_arguments_fail_before_sending() {
        assert!(NextIdentityForOperation::new(" ").is_err());
        assert!(QueryOperationOptions::new().max_ops_per_second(0).is_err());
        assert!(DatabaseRecordBuilder::regular("no/slashes").is_err());
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        let executor = store.request_executor(None)?;
        for (id, freight, country) in [
            ("orders/1", 0.5, "Poland"),
            ("orders/2", 3.0, "Poland"),
            ("orders/3", 7.0, "Israel"),
        ] {
            let order = json!({
                "Freight": freight,
                "ShipTo": { "Country": country },
                "@metadata": { "@collection": "Orders" }
            });
            let mut put = PutDocumentCommand::new(id, None, &order)?;
            executor.execute(&mut put, None).await?;
        }

        assert_eq!(count_documents(&store).await?, 3);
        assert_eq!(count_documents_in(&store, db.name()).await?, 3);
        assert_eq!(reserve_order_number(&store).await?, 1001);
        assert_eq!(delete_cheap_orders(&store).await?, 1);
        raise_freight(&store, "Poland").await?;
        assert_eq!(count_documents(&store).await?, 2);
        delete_orders_to(&store, "Israel").await?;
        assert_eq!(count_documents(&store).await?, 1);

        let record = store
            .maintenance()
            .server()
            .send(GetDatabaseRecordOperation::new(db.name()))
            .await?
            .expect("the test database exists");
        let tag = &record.topology.as_ref().expect("a topology").members[0];
        assert!(version_of(&store, tag).await?.is_some());

        // A single node can't hold two replicas, so create and delete a one-node database
        // with the same calls.
        let name = format!("{}_copy", db.name());
        store
            .maintenance()
            .server()
            .send(CreateDatabaseOperation::new(
                DatabaseRecordBuilder::regular(&name)?,
            )?)
            .await?;
        delete_database(&store, &name).await?;

        store.close().await;
        db.delete().await?;
        Ok(())
    }
}
