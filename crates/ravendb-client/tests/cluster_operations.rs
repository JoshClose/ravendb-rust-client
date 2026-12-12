//! Server and cluster operations against the three-node test cluster: database groups across
//! nodes, sharded databases with orchestrators, and the cluster node commands.
//!
//! `can_work_with_a_sharded_database` is ported from the Node.js client's
//! `test/ServerWide/Commands/ShardedDatabasesTest.ts` (MIT); the reorder check follows its
//! `test/Ported/Cluster/ClusterOperationTest.ts` (`reverseOrderSuccessfully`). The other tests
//! follow the behavior of the C# operations.
//!
//! Every test needs a license for the cluster; without one, `ravendb_test_driver::cluster`
//! prints a note and the test returns early. Each test leaves the cluster with three members.

use ravendb_client::http::{ClusterRequestExecutor, ClusterTopologyResponse};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::DatabaseRecord;
use ravendb_client::server_wide::commands::cluster::{
    AddClusterNodeCommand, DemoteClusterNodeCommand, PromoteClusterNodeCommand,
    RemoveClusterNodeCommand,
};
use ravendb_client::server_wide::commands::{GetClusterTopologyCommand, WaitForRaftIndexCommand};
use ravendb_client::server_wide::operations::{
    AddDatabaseNodeOperation, CreateDatabaseOperation, DatabaseRecordBuilder,
    DeleteDatabasesOperation, GetDatabaseRecordOperation, PromoteDatabaseNodeOperation,
    ReorderDatabaseMembersOperation,
};
use ravendb_client::server_wide::sharding::{
    AddDatabaseShardOperation, AddNodeToOrchestratorTopologyOperation,
    RemoveNodeFromOrchestratorTopologyOperation,
};
use ravendb_test_driver::TestCluster;
use std::time::{Duration, Instant};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

const TIMEOUT: Duration = Duration::from_secs(60);

/// Polls `check` every 250 ms until it returns `Some` or [`TIMEOUT`] passes.
async fn wait_for<T, F, Fut>(what: &str, mut check: F) -> T
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<T>>,
{
    let started = Instant::now();
    loop {
        if let Some(value) = check().await {
            return value;
        }
        assert!(started.elapsed() < TIMEOUT, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

async fn record(store: &DocumentStore, name: &str) -> Option<DatabaseRecord> {
    store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(name))
        .await
        .ok()
        .flatten()
        .map(|r| r.record)
}

/// The cluster topology as the node with this tag sees it.
async fn cluster_topology(cluster: &TestCluster, tag: &str) -> Option<ClusterTopologyResponse> {
    let executor = ClusterRequestExecutor::create_for_single_node(
        cluster.url(tag).ok()?,
        None,
        DocumentConventions::default(),
    )
    .ok()?;
    let mut command = GetClusterTopologyCommand::new();
    let result = executor.execute(&mut command, None).await;
    executor.close();
    result.ok()?;
    Some(command.into_result())
}

async fn delete_database(store: &DocumentStore, name: &str) -> ravendb_client::Result<()> {
    store
        .maintenance()
        .server()
        .send(DeleteDatabasesOperation::new(name, true))
        .await?;
    Ok(())
}

// Node ShardedDatabasesTest "canWorkWithShardedDatabase".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_work_with_a_sharded_database() -> TestResult {
    let Some(cluster) = ravendb_test_driver::cluster().await? else {
        return Ok(());
    };
    let store = cluster.store()?;
    let server = store.maintenance().server();
    let name = format!("sharded_{}", uuid::Uuid::new_v4().simple());

    // Shards on A and B, one orchestrator on C.
    let sharded = DatabaseRecordBuilder::sharded(&name, |s| {
        s.orchestrator(|o| o.add_node("C"))?
            .add_shard(1, |t| t.add_node("A"))?
            .add_shard(2, |t| t.add_node("B"))
    })?;
    server.send(CreateDatabaseOperation::new(sharded)?).await?;

    // Orchestrators B and C.
    server
        .send(AddNodeToOrchestratorTopologyOperation::new(
            &name,
            Some("B"),
        )?)
        .await?;
    let members = wait_for("B to orchestrate", || async {
        let sharding = record(&store, &name).await?.sharding?;
        let members = sharding.orchestrator?.topology?.members.clone();
        members.contains(&"B".to_owned()).then_some(members)
    })
    .await;
    assert!(members.contains(&"C".to_owned()), "{members:?}");

    // Only B.
    let result = server
        .send(RemoveNodeFromOrchestratorTopologyOperation::new(
            &name, "C",
        )?)
        .await?;
    assert!(result.raft_command_index > 0);
    let sharding = record(&store, &name).await.unwrap().sharding.unwrap();
    let members = &sharding.orchestrator.unwrap().topology.unwrap().members;
    assert_eq!(members, &["B"]);

    // A third shard on A and B.
    let result = server
        .send(AddDatabaseShardOperation::new(&name)?.nodes(["A", "B"]))
        .await?;
    assert!(![1, 2].contains(&result.shard_number), "{result:?}");
    let sharding = record(&store, &name).await.unwrap().sharding.unwrap();
    let shards = sharding.shards.as_ref().unwrap();
    assert_eq!(shards.len(), 3, "{shards:?}");
    assert!(shards.contains_key(&result.shard_number));

    // The shard-level node operations (a license may limit shards to one node each).
    match server
        .send(AddDatabaseNodeOperation::for_shard(&name, 1, Some("C"))?)
        .await
    {
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping the shard replication part: the license allows one node per shard");
        }
        result => {
            result?;
            wait_for("C to join shard 1", || async {
                let sharding = record(&store, &name).await?.sharding?;
                let shard = sharding.shards?.get(&1)?.clone();
                shard.members.contains(&"C".to_owned()).then_some(())
            })
            .await;
            server
                .send(PromoteDatabaseNodeOperation::for_shard(&name, 1, "C")?)
                .await?;
        }
    }

    delete_database(&store, &name).await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_grow_reorder_and_shrink_a_database_group() -> TestResult {
    let Some(cluster) = ravendb_test_driver::cluster().await? else {
        return Ok(());
    };
    let store = cluster.store()?;
    let server = store.maintenance().server();
    let name = format!("group_{}", uuid::Uuid::new_v4().simple());

    server
        .send(CreateDatabaseOperation::new(
            DatabaseRecordBuilder::regular(&name)?.with_topology(|t| t.add_node("A"))?,
        )?)
        .await?;

    // B joins as a promotable and becomes a member once it caught up.
    match server
        .send(AddDatabaseNodeOperation::new(&name, Some("B"))?)
        .await
    {
        Ok(result) => assert_eq!(result.name.as_deref(), Some(name.as_str())),
        // The command was committed, but B was slow to apply it.
        Err(error)
            if error
                .to_string()
                .contains("didn't get an index notification") => {}
        Err(error) => return Err(error.into()),
    }
    // The server picks the node (C, the only one left).
    server
        .send(AddDatabaseNodeOperation::new(&name, None)?)
        .await?;
    let members = wait_for("three members", || async {
        let topology = record(&store, &name).await?.topology?;
        (topology.members.len() == 3).then_some(topology.members)
    })
    .await;

    // Reverse the order of the members.
    let reversed: Vec<String> = members.iter().rev().cloned().collect();
    server
        .send(ReorderDatabaseMembersOperation::new(
            &name,
            reversed.clone(),
        )?)
        .await?;
    wait_for("the new order", || async {
        let topology = record(&store, &name).await?.topology?;
        (topology.members == reversed).then_some(())
    })
    .await;

    // Remove the database from C.
    server
        .send(DeleteDatabasesOperation::new(&name, true).from_node("C"))
        .await?;
    wait_for("C to leave the group", || async {
        let topology = record(&store, &name).await?.topology?;
        (!topology.all_nodes().any(|n| n == "C")).then_some(())
    })
    .await;

    delete_database(&store, &name).await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_demote_and_promote_a_cluster_node() -> TestResult {
    let Some(cluster) = ravendb_test_driver::cluster().await? else {
        return Ok(());
    };
    let leader = cluster.leader().await?;
    let tag = cluster
        .tags()
        .into_iter()
        .find(|t| *t != leader)
        .expect("a follower");
    let store = cluster.store()?;
    let server = store.maintenance().server();

    server.send(DemoteClusterNodeCommand::new(tag)).await?;
    wait_for("the node to become a watcher", || async {
        let topology = cluster_topology(&cluster, &leader).await?.topology?;
        topology.watchers.contains_key(tag).then_some(())
    })
    .await;

    server.send(PromoteClusterNodeCommand::new(tag)).await?;
    cluster.wait_for_members().await?;
    let topology = cluster_topology(&cluster, &leader)
        .await
        .unwrap()
        .topology
        .unwrap();
    assert!(topology.members.contains_key(tag));

    // Wait until the node applied the leader's topology change.
    let executor = ClusterRequestExecutor::create_for_single_node(
        cluster.url(tag)?,
        None,
        DocumentConventions::default(),
    )?;
    executor
        .execute(&mut WaitForRaftIndexCommand::new(topology.etag), None)
        .await?;
    executor.close();
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_remove_a_cluster_node_and_add_it_back() -> TestResult {
    let Some(cluster) = ravendb_test_driver::cluster().await? else {
        return Ok(());
    };
    let leader = cluster.leader().await?;
    // A follower, preferably C (the store's last URL).
    let tag = cluster
        .tags()
        .into_iter()
        .rev()
        .find(|t| *t != leader)
        .expect("a follower");
    let url = cluster.url(tag)?.to_owned();
    // Talk to the leader only: a store could pick the removed node.
    let executor = ClusterRequestExecutor::create_for_single_node(
        cluster.url(&leader)?,
        None,
        DocumentConventions::default(),
    )?;

    let removed = async {
        executor
            .execute(&mut RemoveClusterNodeCommand::new(tag), None)
            .await?;
        wait_for("two members", || async {
            let topology = cluster_topology(&cluster, &leader).await?.topology?;
            (topology.members.len() == 2 && !topology.contains(tag)).then_some(())
        })
        .await;
        Ok::<(), Error>(())
    }
    .await;

    // The removed node becomes passive; it joins again under its old tag. This also restores
    // the cluster if the removal failed halfway.
    let added = wait_for("the node to be added back", || async {
        let topology = cluster_topology(&cluster, &leader).await?.topology?;
        if topology.contains(tag) {
            return Some(Ok(()));
        }
        match executor
            .execute(
                &mut AddClusterNodeCommand::new(&url, Some(tag), false),
                None,
            )
            .await
        {
            Ok(()) => Some(Ok(())),
            // The removed node needs a moment to become passive.
            Err(error) if error.to_string().contains("passive") => None,
            Err(error) => Some(Err(error)),
        }
    })
    .await;
    let converged = cluster.wait_for_members().await;
    executor.close();
    removed?;
    added?;
    converged?;
    Ok(())
}
