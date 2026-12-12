//! Sharded databases on a single node: creating them with the record builder, where
//! documents go, prefixed sharding, adding shards and `ForShard`.
//!
//! Ported from the Node.js client's `test/Ported/Sharding/PrefixedShardingTest.ts` (MIT),
//! with the sessions replaced by raw commands (the session comes in Phase 3). The bucket and
//! shard checks follow the behavior of C#'s `ShardHelper`.

use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::documents::operations::GetStatisticsOperation;
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::{
    CreateDatabaseOperation, DatabaseRecordBuilder, DeleteDatabasesOperation,
    GetDatabaseRecordOperation,
};
use ravendb_client::server_wide::sharding::{
    AddDatabaseShardOperation, AddPrefixedShardingSettingOperation,
    DeletePrefixedShardingSettingOperation, NUMBER_OF_BUCKETS, PrefixedShardingSetting,
    ShardingConfiguration, UpdatePrefixedShardingSettingOperation,
};
use ravendb_test_driver::TestServer;
use serde_json::json;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// A sharded database with shards 0, 1 and 2 on node A (the Node.js tests'
/// `getShardedDocumentStore`), deleted by [`ShardedDatabase::delete`].
struct ShardedDatabase {
    store: DocumentStore,
    name: String,
}

impl ShardedDatabase {
    async fn create(
        prefixed: Vec<PrefixedShardingSetting>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let server = TestServer::shared().await?;
        let name = format!("sharded_{}", uuid::Uuid::new_v4().simple());
        let mut record = DatabaseRecordBuilder::sharded(&name, |s| {
            s.add_shard(0, |t| t.add_node("A"))?
                .add_shard(1, |t| t.add_node("A"))?
                .add_shard(2, |t| t.add_node("A"))
        })?
        .to_database_record();
        if !prefixed.is_empty() {
            record.sharding.as_mut().unwrap().prefixed = Some(prefixed);
        }
        let store = server.store_builder()?.database(&name).initialize()?;
        store
            .maintenance()
            .server()
            .send(CreateDatabaseOperation::new(record)?)
            .await?;
        Ok(Self { store, name })
    }

    async fn sharding(&self) -> ravendb_client::Result<ShardingConfiguration> {
        let record = self
            .store
            .maintenance()
            .server()
            .send(GetDatabaseRecordOperation::new(&self.name))
            .await?
            .expect("the database exists");
        Ok(record.record.sharding.expect("a sharded database"))
    }

    async fn store_items(&self, ids: &[String]) -> ravendb_client::Result<()> {
        let executor = self.store.request_executor(None)?;
        for id in ids {
            let mut command = PutDocumentCommand::new(
                id,
                None,
                &json!({ "@metadata": { "@collection": "Items" } }),
            )?;
            executor.execute(&mut command, None).await?;
        }
        Ok(())
    }

    /// The number of documents on a shard whose id starts with `prefix`.
    async fn count_starting_with(&self, shard: i32, prefix: &str) -> ravendb_client::Result<usize> {
        let executor = self
            .store
            .request_executor(Some(&format!("{}${shard}", self.name)))?;
        let mut command = GetDocumentsCommand::starts_with(prefix, 0, 1024);
        executor.execute(&mut command, None).await?;
        Ok(command
            .into_result()
            .map(|r| r.results.len())
            .unwrap_or_default())
    }

    /// Whether the document is on the shard.
    async fn is_on_shard(&self, shard: i32, id: &str) -> ravendb_client::Result<bool> {
        let executor = self
            .store
            .request_executor(Some(&format!("{}${shard}", self.name)))?;
        let mut get = GetDocumentsCommand::new(id);
        executor.execute(&mut get, None).await?;
        Ok(get.into_result().is_some())
    }

    async fn delete(self) -> ravendb_client::Result<()> {
        self.store
            .maintenance()
            .server()
            .send(DeleteDatabasesOperation::new(&self.name, true))
            .await?;
        self.store.close().await;
        Ok(())
    }
}

fn ids(prefix: &str, count: usize) -> Vec<String> {
    (0..count).map(|i| format!("{prefix}{i}")).collect()
}

/// Documents land on the shard the client computes from the bucket ranges.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn documents_land_on_the_shard_the_client_computes() -> TestResult {
    let db = ShardedDatabase::create(Vec::new()).await?;
    let sharding = db.sharding().await?;
    assert_eq!(sharding.shards.as_ref().unwrap().len(), 3);
    assert_eq!(sharding.bucket_ranges.len(), 3);
    assert_eq!(sharding.bucket_ranges[0].bucket_range_start, 0);
    let orchestrator = sharding.orchestrator.as_ref().unwrap().topology.as_ref();
    assert_eq!(orchestrator.unwrap().members, ["A"]);

    let ids: Vec<String> = ids("users/", 60)
        .into_iter()
        .chain(["Users/ABC".to_owned(), "orders/1$users/7".to_owned()])
        .collect();
    db.store_items(&ids).await?;
    for id in &ids {
        let shard = sharding.shard_number_for(id).expect("a shard");
        assert!(
            db.is_on_shard(shard, id).await?,
            "{id} isn't on shard {shard}"
        );
    }

    // ForShard sends maintenance operations to one shard.
    let mut total = 0;
    for shard in 0..3 {
        let statistics = db
            .store
            .maintenance()
            .for_shard(shard)?
            .send(GetStatisticsOperation::new())
            .await?;
        total += statistics.count_of_documents;
    }
    assert_eq!(total, ids.len() as i64);

    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_add_a_shard() -> TestResult {
    let db = ShardedDatabase::create(Vec::new()).await?;
    let result = db
        .store
        .maintenance()
        .server()
        .send(AddDatabaseShardOperation::new(&db.name)?.nodes(["A"]))
        .await?;
    assert_eq!(result.shard_number, 3);
    assert_eq!(result.shard_topology.unwrap().members, ["A"]);
    assert!(result.raft_command_index > 0);
    let sharding = db.sharding().await?;
    assert_eq!(sharding.shards.as_ref().unwrap().len(), 4);
    // A new shard has no buckets until resharding moves some there.
    assert!(!sharding.does_shard_have_buckets(3));

    db.delete().await?;
    Ok(())
}

// Node PrefixedShardingTest "canShardByDocumentsPrefix".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_shard_by_documents_prefix() -> TestResult {
    let db = ShardedDatabase::create(vec![
        PrefixedShardingSetting::new("eu/", [0]),
        PrefixedShardingSetting::new("asia/", [1, 2]),
    ])
    .await?;
    let sharding = db.sharding().await?;
    let prefixed = sharding.prefixed.as_ref().unwrap();
    assert_eq!(sharding.bucket_ranges.len(), 6);
    assert_eq!(prefixed[0].bucket_range_start(), NUMBER_OF_BUCKETS);
    assert_eq!(sharding.bucket_ranges[3].shard_number, 0);
    assert_eq!(
        sharding.bucket_ranges[3].bucket_range_start,
        NUMBER_OF_BUCKETS
    );
    assert_eq!(prefixed[1].bucket_range_start(), NUMBER_OF_BUCKETS * 2);
    assert_eq!(sharding.bucket_ranges[4].shard_number, 1);
    assert_eq!(
        sharding.bucket_ranges[4].bucket_range_start,
        NUMBER_OF_BUCKETS * 2
    );
    assert_eq!(sharding.bucket_ranges[5].shard_number, 2);
    assert_eq!(
        sharding.bucket_ranges[5].bucket_range_start,
        NUMBER_OF_BUCKETS * 5 / 2
    );

    let all: Vec<String> = [
        ids("eu/items/", 40),
        ids("asia/items/", 40),
        ids("us/items/", 40),
        ids("items/", 40),
    ]
    .concat();
    db.store_items(&all).await?;

    assert_eq!(db.count_starting_with(0, "eu/").await?, 40);
    assert_eq!(db.count_starting_with(0, "asia/").await?, 0);
    for shard in [1, 2] {
        assert_eq!(db.count_starting_with(shard, "eu/").await?, 0);
        assert!(db.count_starting_with(shard, "asia/").await? > 0);
    }
    assert_eq!(
        db.count_starting_with(1, "asia/").await? + db.count_starting_with(2, "asia/").await?,
        40
    );
    for prefix in ["us/", "items/"] {
        let mut total = 0;
        for shard in 0..3 {
            total += db.count_starting_with(shard, prefix).await?;
        }
        assert_eq!(total, 40);
    }
    // The client puts each id on the same shard as the server.
    for id in &all {
        let shard = sharding.shard_number_for(id).unwrap();
        assert!(
            db.is_on_shard(shard, id).await?,
            "{id} isn't on shard {shard}"
        );
    }

    db.delete().await?;
    Ok(())
}

// Node PrefixedShardingTest "shouldThrowOnAttemptToAddPrefixThatDoesntEndWithSlashOrComma".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_prefix_must_end_with_a_slash_or_dash() -> TestResult {
    let db = ShardedDatabase::create(Vec::new()).await?;
    let error = db
        .store
        .maintenance()
        .send(AddPrefixedShardingSettingOperation::new(
            PrefixedShardingSetting::new("asia", [1, 2]),
        ))
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains(
            "Cannot add prefix 'asia' to ShardingConfiguration.Prefixed. In order to define \
             sharding by prefix, the prefix string must end with '/' or '-' characters"
        ),
        "{error}"
    );
    db.delete().await?;
    Ok(())
}

// Node PrefixedShardingTest "shouldNotAllowToAddPrefixIfWeHaveDocsStartingWith" and
// "canAddPrefixIfNoDocsStartingWith".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_add_a_prefix_only_without_documents_starting_with_it() -> TestResult {
    let db = ShardedDatabase::create(vec![PrefixedShardingSetting::new("eu/", [0])]).await?;
    db.store_items(&ids("eu/items/", 10)).await?;
    db.store_items(&ids("asia/items/", 10)).await?;
    assert_eq!(db.sharding().await?.bucket_ranges.len(), 4);

    let error = db
        .store
        .maintenance()
        .send(AddPrefixedShardingSettingOperation::new(
            PrefixedShardingSetting::new("asia/", [1, 2]),
        ))
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains(&format!(
            "Cannot add prefix 'asia/' to ShardingConfiguration.Prefixed. There are existing \
             documents in database '{}' that start with 'asia/'",
            db.name
        )),
        "{error}"
    );

    db.store
        .maintenance()
        .send(AddPrefixedShardingSettingOperation::new(
            PrefixedShardingSetting::new("africa/", [1, 2]),
        ))
        .await?;
    let sharding = db.sharding().await?;
    let prefixed = sharding.prefixed.as_ref().unwrap();
    assert_eq!(prefixed.len(), 2);
    assert_eq!(prefixed[1].bucket_range_start(), NUMBER_OF_BUCKETS * 2);
    assert_eq!(sharding.bucket_ranges.len(), 6);

    db.delete().await?;
    Ok(())
}

// Node PrefixedShardingTest "canDeletePrefixIfNoDocsStartingWith" and
// "shouldNotAllowToDeletePrefixIfWeHaveDocsStartingWith".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_a_prefix_only_without_documents_starting_with_it() -> TestResult {
    let db = ShardedDatabase::create(vec![
        PrefixedShardingSetting::new("asia/", [0]),
        PrefixedShardingSetting::new("eu/", [0, 1]),
    ])
    .await?;
    db.store_items(&ids("asia/items/", 10)).await?;
    assert_eq!(db.sharding().await?.bucket_ranges.len(), 6);

    let error = db
        .store
        .maintenance()
        .send(DeletePrefixedShardingSettingOperation::new("asia/")?)
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains(&format!(
            "Cannot remove prefix 'asia/' from ShardingConfiguration.Prefixed. There are \
             existing documents in database '{}' that start with 'asia/'",
            db.name
        )),
        "{error}"
    );

    db.store
        .maintenance()
        .send(DeletePrefixedShardingSettingOperation::new("eu/")?)
        .await?;
    let sharding = db.sharding().await?;
    assert_eq!(sharding.prefixed.as_ref().unwrap().len(), 1);
    assert_eq!(sharding.bucket_ranges.len(), 4);

    db.delete().await?;
    Ok(())
}

// Node PrefixedShardingTest "canUpdatePrefixSetting".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_update_a_prefix_setting() -> TestResult {
    let db = ShardedDatabase::create(vec![
        PrefixedShardingSetting::new("eu/", [0, 1]),
        PrefixedShardingSetting::new("us/", [1, 2]),
    ])
    .await?;
    db.store_items(&ids("eu/users/", 10)).await?;
    let before = db.sharding().await?.bucket_ranges;
    assert_eq!(before.len(), 7);
    let starts: Vec<i32> = before[3..].iter().map(|r| r.bucket_range_start).collect();
    assert_eq!(
        starts,
        [
            NUMBER_OF_BUCKETS,
            NUMBER_OF_BUCKETS * 3 / 2,
            NUMBER_OF_BUCKETS * 2,
            NUMBER_OF_BUCKETS * 5 / 2
        ]
    );

    db.store
        .maintenance()
        .send(UpdatePrefixedShardingSettingOperation::new(
            PrefixedShardingSetting::new("eu/", [0, 1, 2]),
        ))
        .await?;
    let sharding = db.sharding().await?;
    let prefixed = sharding.prefixed.as_ref().unwrap();
    assert_eq!(prefixed.len(), 2);
    assert_eq!(prefixed[1].prefix, "eu/");
    assert_eq!(prefixed[1].shards.as_ref().unwrap().len(), 3);
    // Shard 2 gets no bucket ranges of 'eu/'.
    assert_eq!(sharding.bucket_ranges, before);

    // Shard 1 still has bucket ranges of 'us/'.
    assert!(
        db.store
            .maintenance()
            .send(UpdatePrefixedShardingSettingOperation::new(
                PrefixedShardingSetting::new("us/", [2]),
            ))
            .await
            .is_err()
    );

    db.delete().await?;
    Ok(())
}
