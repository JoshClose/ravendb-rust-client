//! Samples for the "Sharding" page (`book/src/sharding.md`).

// ANCHOR: create
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::{CreateDatabaseOperation, DatabaseRecordBuilder};

/// Creates a database split into three shards, all on node A, with A as its orchestrator.
pub async fn create_sharded_database(store: &DocumentStore, name: &str) -> Result<()> {
    let record = DatabaseRecordBuilder::sharded(name, |s| {
        s.orchestrator(|o| o.add_node("A"))?
            .add_shard(0, |t| t.add_node("A"))?
            .add_shard(1, |t| t.add_node("A"))?
            .add_shard(2, |t| t.add_node("A"))
    })?;
    store
        .maintenance()
        .server()
        .send(CreateDatabaseOperation::new(record)?)
        .await?;
    Ok(())
}
// ANCHOR_END: create

// ANCHOR: shard_for
use ravendb_client::server_wide::operations::GetDatabaseRecordOperation;

/// The shard that stores a document, computed on the client from the database record.
pub async fn shard_of(store: &DocumentStore, database: &str, id: &str) -> Result<Option<i32>> {
    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(database))
        .await?;
    Ok(record
        .and_then(|r| r.record.sharding)
        .and_then(|sharding| sharding.shard_number_for(id)))
}
// ANCHOR_END: shard_for

// ANCHOR: for_shard
use ravendb_client::documents::operations::GetStatisticsOperation;

/// Counts the documents on each shard.
pub async fn documents_per_shard(store: &DocumentStore, shards: i32) -> Result<Vec<i64>> {
    let mut counts = Vec::new();
    for shard in 0..shards {
        let statistics = store
            .maintenance()
            .for_shard(shard)?
            .send(GetStatisticsOperation::new())
            .await?;
        counts.push(statistics.count_of_documents);
    }
    Ok(counts)
}
// ANCHOR_END: for_shard

// ANCHOR: session
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct Order {
    #[serde(default)]
    pub id: Option<String>,
    pub company: String,
}

/// Stores orders and queries them like on any database. The orchestrator sends a query to
/// every shard, unless `shard_context` names the shards that hold some documents.
pub async fn orders_near(store: &DocumentStore, company_id: &str) -> Result<(usize, usize)> {
    let mut session = store.open_session()?;
    for i in 1..=4 {
        session
            .store(Order {
                id: None,
                company: format!("companies/{}", i % 2),
            })
            .await?;
    }
    session.save_changes().await?;

    let everywhere = session.query::<Order>().await?;
    let on_one_shard = session
        .query::<Order>()
        // Only the shard that stores this document.
        .shard_context(|s| {
            s.by_document_id(company_id);
        })
        .await?;
    Ok((everywhere.len(), on_one_shard.len()))
}
// ANCHOR_END: session

// ANCHOR: prefixed
use ravendb_client::server_wide::sharding::{
    AddPrefixedShardingSettingOperation, DeletePrefixedShardingSettingOperation,
    PrefixedShardingSetting, UpdatePrefixedShardingSettingOperation,
};

/// Keeps European customers on shard 0, then lets them spread to shard 1 too.
pub async fn pin_european_customers(store: &DocumentStore) -> Result<()> {
    let maintenance = store.maintenance();
    maintenance
        .send(AddPrefixedShardingSettingOperation::new(
            PrefixedShardingSetting::new("customers/eu/", [0]),
        ))
        .await?;
    maintenance
        .send(UpdatePrefixedShardingSettingOperation::new(
            PrefixedShardingSetting::new("customers/eu/", [0, 1]),
        ))
        .await?;
    // Only possible while no document id starts with the prefix.
    maintenance
        .send(DeletePrefixedShardingSettingOperation::new(
            "customers/eu/",
        )?)
        .await?;
    Ok(())
}
// ANCHOR_END: prefixed

// ANCHOR: add_shard
use ravendb_client::server_wide::sharding::AddDatabaseShardOperation;

/// Adds a shard on node A and returns its number.
pub async fn add_shard(store: &DocumentStore, database: &str) -> Result<i32> {
    let result = store
        .maintenance()
        .server()
        .send(AddDatabaseShardOperation::new(database)?.nodes(["A"]))
        .await?;
    Ok(result.shard_number)
}
// ANCHOR_END: add_shard

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::documents::commands::PutDocumentCommand;
    use ravendb_client::server_wide::operations::DeleteDatabasesOperation;
    use serde_json::json;

    #[test]
    fn a_sharded_record_needs_a_shard() {
        assert!(DatabaseRecordBuilder::sharded("db", Ok).is_err());
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let server = ravendb_test_driver::TestServer::shared().await?;
        let name = format!("sharded_{}", uuid_like());
        let store = server.store_builder()?.database(&name).initialize()?;
        create_sharded_database(&store, &name).await?;

        let executor = store.request_executor(None)?;
        for i in 0..20 {
            let id = format!("users/{i}");
            let mut put = PutDocumentCommand::new(&id, None, &json!({ "Name": id }))?;
            executor.execute(&mut put, None).await?;
        }
        assert!(shard_of(&store, &name, "users/1").await?.is_some());
        assert_eq!(
            documents_per_shard(&store, 3).await?.iter().sum::<i64>(),
            20
        );
        let (everywhere, on_one_shard) = orders_near(&store, "companies/1").await?;
        assert_eq!(everywhere, 4);
        assert!(on_one_shard <= everywhere);

        pin_european_customers(&store).await?;
        assert_eq!(add_shard(&store, &name).await?, 3);

        store
            .maintenance()
            .server()
            .send(DeleteDatabasesOperation::new(&name, true))
            .await?;
        store.close().await;
        Ok(())
    }

    fn uuid_like() -> String {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        format!("{nanos:x}")
    }
}
