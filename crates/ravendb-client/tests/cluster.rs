//! The request executor against a three-node cluster: failover, health checks, topology
//! updates, read and load balancing, client configuration and broadcasting.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/Cluster/ClusterModesForRequestExecutorTest.ts`
//! (round robin, round robin with a failing node, fastest node / RavenDB_7992),
//! `test/Ported/Issues/RavenDB_14978.ts` (session context) and
//! `test/Ported/Client/ClientConfigurationTests.ts`. The failover, health-check, topology and
//! broadcast tests follow the behavior of C#'s `RequestExecutor`.
//!
//! Every test needs a license for the cluster; without one, `ravendb_test_driver::cluster`
//! prints a note and the test returns early.

use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::documents::operations::configuration::{
    ClientConfiguration, PutClientConfigurationOperation,
};
use ravendb_client::documents::session::SessionInfo;
use ravendb_client::http::{
    ClusterRequestExecutor, LoadBalanceBehavior, RavenRequest, ReadBalanceBehavior, ServerNode,
    UpdateTopologyParameters,
};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::commands::GetTcpInfoCommand;
use ravendb_client::util::url_encode;
use serde_json::json;
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

async fn put(executor: &RequestExecutor, id: &str) -> ravendb_client::Result<()> {
    let mut command = PutDocumentCommand::new(id, None, &json!({ "Name": id }))?;
    executor.execute(&mut command, None).await
}

async fn load(executor: &RequestExecutor, id: &str) -> ravendb_client::Result<bool> {
    let mut command = GetDocumentsCommand::new(id);
    executor.execute(&mut command, None).await?;
    Ok(command.into_result().is_some())
}

/// Polls `check` every 100 ms until it returns true or `timeout` passes.
async fn wait_until<F, Fut>(timeout: Duration, mut check: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let started = Instant::now();
    loop {
        if check().await {
            return true;
        }
        if started.elapsed() > timeout {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn conventions(
    read: ReadBalanceBehavior,
    load: LoadBalanceBehavior,
) -> ravendb_client::Result<DocumentConventions> {
    DocumentConventions::builder()
        .read_balance_behavior(read)
        .load_balance_behavior(load)
        .build()
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn learns_the_cluster_topology_and_reports_updates() -> TestResult {
    let Some(cluster) = ravendb_test_driver::cluster().await? else {
        return Ok(());
    };
    let db = cluster.create_database().await?;
    // The store knows only node A; the executor learns the others from the topology.
    let store = DocumentStore::builder()
        .urls([cluster.url("A")?])
        .database(db.name())
        .initialize()?;
    let executor = store.request_executor(None)?;
    put(&executor, "users/1").await?;

    let topology = executor.topology().expect("a topology");
    assert_eq!(topology.nodes.len(), 3);
    let urls: HashSet<_> = topology.nodes.iter().map(|n| n.url.clone()).collect();
    assert_eq!(urls, cluster.urls().into_iter().collect());

    let reasons = Arc::new(Mutex::new(Vec::new()));
    let seen = reasons.clone();
    let handle = executor.on_topology_updated(move |args| {
        seen.lock()
            .unwrap()
            .push((args.topology.nodes.len(), args.reason.map(str::to_owned)));
    });
    let (_, node) = executor.preferred_node().await?;
    let updated = executor
        .update_topology(
            UpdateTopologyParameters::new(node)
                .with_force_update(true)
                .with_debug_tag("cluster-test"),
        )
        .await?;
    assert!(updated);
    assert_eq!(
        *reasons.lock().unwrap(),
        vec![(3, Some("cluster-test".to_owned()))]
    );
    handle.unregister();

    // The cluster executor learns the cluster topology and checks nodes with GetTcpInfo.
    let cluster_executor =
        ClusterRequestExecutor::create(&[cluster.url("B")?], None, DocumentConventions::default())?;
    let mut tcp = GetTcpInfoCommand::new("cluster-test");
    cluster_executor.execute(&mut tcp, None).await?;
    let info = tcp.into_result();
    assert!(
        info.url.as_deref().is_some_and(|u| u.starts_with("tcp://")),
        "{info:?}"
    );
    assert!(info.node_tag.is_some());
    assert_eq!(
        cluster_executor.topology().expect("a topology").nodes.len(),
        3
    );
    cluster_executor.close();

    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn fails_over_when_a_node_goes_down_and_restores_it_when_it_comes_back() -> TestResult {
    let Some(cluster) = ravendb_test_driver::cluster().await? else {
        return Ok(());
    };
    let db = cluster.create_database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;
    put(&executor, "users/1").await?;
    // Every node has the document before one goes down.
    let urls = cluster.urls();
    for url in &urls {
        let node = ServerNode::new(url.clone(), db.name());
        assert!(
            wait_until(Duration::from_secs(30), || async {
                let mut command = GetDocumentsCommand::new("users/1");
                executor
                    .execute_on_node(&mut command, &node, None, None, false)
                    .await
                    .is_ok_and(|()| command.into_result().is_some())
            })
            .await,
            "users/1 was not replicated to {url}"
        );
    }

    let failures = Arc::new(Mutex::new(Vec::new()));
    let seen = failures.clone();
    let _failed = executor.on_failed_request(move |args| {
        seen.lock().unwrap().push(args.url.to_owned());
    });

    let (_, preferred) = executor.preferred_node().await?;
    let tag = preferred.cluster_tag.clone().expect("a cluster tag");
    cluster.stop_node(&tag).await?;

    // Reads and writes fail over to the other nodes.
    assert!(load(&executor, "users/1").await?);
    put(&executor, "users/2").await?;
    let failed_urls = failures.lock().unwrap().clone();
    assert!(
        failed_urls.iter().any(|u| u.starts_with(&preferred.url)),
        "expected a failed request to {} in {failed_urls:?}",
        preferred.url
    );
    let (_, now_preferred) = executor.preferred_node().await?;
    assert_ne!(now_preferred.cluster_tag.as_deref(), Some(tag.as_str()));

    // When the node is back, the executor uses it again: a health check restores it, or, if
    // the cluster moved it to rehab meanwhile (7.x does that quickly), a newer topology lists
    // it as a member again once it caught up. Reads pick up topology changes; round-robin
    // session ids cover every available member.
    cluster.start_node(&tag).await?;
    let restored = wait_until(Duration::from_secs(120), || async {
        let _ = load(&executor, "users/1").await;
        for session_id in 0..3 {
            if executor
                .node_by_session_id(session_id)
                .await
                .is_ok_and(|(_, n)| n.cluster_tag.as_deref() == Some(tag.as_str()))
            {
                return true;
            }
        }
        false
    })
    .await;
    assert!(restored, "node {tag} was not restored");

    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn round_robin_load_balancing_should_work() -> TestResult {
    let Some(cluster) = ravendb_test_driver::cluster().await? else {
        return Ok(());
    };
    let db = cluster.create_database().await?;
    let store = db
        .store_builder()?
        .conventions(conventions(
            ReadBalanceBehavior::RoundRobin,
            LoadBalanceBehavior::None,
        )?)
        .initialize()?;
    let executor = store.request_executor(None)?;
    put(&executor, "users/1").await?;

    let mut used_urls = HashSet::new();
    for _ in 0..3 {
        let info = SessionInfo::from_conventions(executor.conventions());
        let node = info.current_session_node(&executor).await?;
        used_urls.insert(node.url);
    }
    assert_eq!(used_urls.len(), 3);

    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn round_robin_load_balancing_with_failing_node_should_work() -> TestResult {
    let Some(cluster) = ravendb_test_driver::cluster().await? else {
        return Ok(());
    };
    let db = cluster.create_database().await?;
    let store = db
        .store_builder()?
        .conventions(conventions(
            ReadBalanceBehavior::RoundRobin,
            LoadBalanceBehavior::None,
        )?)
        .initialize()?;
    let executor = store.request_executor(None)?;
    put(&executor, "users/1").await?;
    let failed = Arc::new(AtomicUsize::new(0));
    let count = failed.clone();
    let _handle = executor.on_failed_request(move |_| {
        count.fetch_add(1, Ordering::Relaxed);
    });

    let leader = cluster.leader().await?;
    cluster.stop_node(&leader).await?;

    for _ in 0..5 {
        executor.cache().clear();
        let info = SessionInfo::from_conventions(executor.conventions());
        let mut command = GetDocumentsCommand::new("users/1");
        executor.execute(&mut command, Some(&info)).await?;
    }
    assert!(failed.load(Ordering::Relaxed) >= 1);

    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn fastest_node_read_balance_runs_speed_tests() -> TestResult {
    let Some(cluster) = ravendb_test_driver::cluster().await? else {
        return Ok(());
    };
    let db = cluster.create_database().await?;
    let store = db
        .store_builder()?
        .conventions(conventions(
            ReadBalanceBehavior::FastestNode,
            LoadBalanceBehavior::None,
        )?)
        .initialize()?;
    let executor = store.request_executor(None)?;
    put(&executor, "users/1").await?;
    assert!(executor.in_speed_test_phase());

    // Each read during the speed test goes to every node; the first node to win ten times
    // becomes the fastest.
    let before = executor.number_of_server_requests();
    for _ in 0..40 {
        if !executor.in_speed_test_phase() {
            break;
        }
        executor.cache().clear();
        let mut command = GetDocumentsCommand::new("users/1");
        executor.execute(&mut command, None).await?;
    }
    assert!(!executor.in_speed_test_phase());
    assert!(executor.number_of_server_requests() - before > 10);
    let (_, fastest) = executor.fastest_node().await?;
    assert!(cluster.urls().contains(&fastest.url));

    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_context_picks_the_same_node_for_the_same_context() -> TestResult {
    let Some(cluster) = ravendb_test_driver::cluster().await? else {
        return Ok(());
    };
    let db = cluster.create_database().await?;
    let store = db
        .store_builder()?
        .conventions(conventions(
            ReadBalanceBehavior::None,
            LoadBalanceBehavior::UseSessionContext,
        )?)
        .initialize()?;
    let executor = store.request_executor(None)?;
    put(&executor, "users/1").await?;

    let node_for = |context: &'static str| {
        let executor = executor.clone();
        async move {
            let info = SessionInfo::from_conventions(executor.conventions());
            info.set_context(context)?;
            info.current_session_node(&executor).await
        }
    };
    let first = node_for("users/1").await?;
    for _ in 0..5 {
        assert_eq!(node_for("users/1").await?.url, first.url);
    }
    // Different contexts spread over the nodes.
    let mut urls = HashSet::new();
    for context in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"] {
        urls.insert(node_for(context).await?.url);
    }
    assert!(urls.len() > 1, "all contexts went to {urls:?}");

    // Writes go where the session context says.
    let info = SessionInfo::from_conventions(executor.conventions());
    info.set_context("users/1")?;
    let mut command = PutDocumentCommand::new("users/2", None, &json!({}))?;
    let (_, chosen) = executor.choose_node_for_request(&command, Some(&info))?;
    assert_eq!(chosen.url, first.url);
    executor.execute(&mut command, Some(&info)).await?;

    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn client_configuration_from_the_server_changes_read_balancing() -> TestResult {
    let Some(cluster) = ravendb_test_driver::cluster().await? else {
        return Ok(());
    };
    let db = cluster.create_database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;
    put(&executor, "users/1").await?;
    assert_eq!(
        executor.conventions().read_balance_behavior(),
        ReadBalanceBehavior::None
    );
    let changes = Arc::new(AtomicUsize::new(0));
    let count = changes.clone();
    let _handle = executor.on_client_configuration_changed(move |_| {
        count.fetch_add(1, Ordering::Relaxed);
    });

    let mut configuration = ClientConfiguration::default();
    configuration.read_balance_behavior = Some(ReadBalanceBehavior::RoundRobin);
    store
        .maintenance()
        .send(PutClientConfigurationOperation::new(configuration))
        .await?;

    // The next response asks the client to refresh its configuration.
    assert!(
        wait_until(Duration::from_secs(10), || async {
            let _ = load(&executor, "users/1").await;
            executor.conventions().read_balance_behavior() == ReadBalanceBehavior::RoundRobin
        })
        .await
    );
    assert!(changes.load(Ordering::Relaxed) >= 1);
    assert!(executor.client_configuration_etag() > 0);
    // The store's own conventions are unchanged.
    assert_eq!(
        store.conventions().read_balance_behavior(),
        ReadBalanceBehavior::None
    );

    let mut urls = HashSet::new();
    for _ in 0..3 {
        let info = SessionInfo::from_conventions(executor.conventions());
        let command = GetDocumentsCommand::new("users/1");
        let (_, node) = executor.choose_node_for_request(&command, Some(&info))?;
        urls.insert(node.url);
    }
    assert_eq!(urls.len(), 3);

    store.close().await;
    Ok(())
}

/// A command C# would mark `IBroadcast`, modeled on `NextIdentityForCommand`.
struct NextIdentityCommand {
    name: String,
    raft_id: String,
    result: Option<i64>,
}

impl RavenCommand for NextIdentityCommand {
    type Result = i64;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> ravendb_client::Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/identity/next?name={}",
            node.url,
            node.database,
            url_encode(&self.name)
        )))
    }

    fn set_response(
        &mut self,
        response: Option<&[u8]>,
        _from_cache: bool,
    ) -> ravendb_client::Result<()> {
        let value: serde_json::Value =
            serde_json::from_slice(response.unwrap_or(b"{}")).unwrap_or_default();
        self.result = value["NewIdentityValue"].as_i64();
        Ok(())
    }

    fn into_result(self) -> i64 {
        self.result.expect("a result")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_id)
    }

    fn prepare_to_broadcast(&self) -> Option<Self> {
        Some(Self {
            name: self.name.clone(),
            raft_id: self.raft_id.clone(),
            result: None,
        })
    }
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn broadcasts_commands_when_a_node_is_down() -> TestResult {
    let Some(cluster) = ravendb_test_driver::cluster().await? else {
        return Ok(());
    };
    let db = cluster.create_database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;
    let next = |raft_id: &str| NextIdentityCommand {
        name: "users".to_owned(),
        raft_id: raft_id.to_owned(),
        result: None,
    };

    let mut command = next(&uuid::Uuid::new_v4().to_string());
    executor.execute(&mut command, None).await?;
    assert_eq!(command.into_result(), 1);

    // With the preferred node down, the command goes to all nodes; the first copy that
    // succeeds answers.
    let (_, preferred) = executor.preferred_node().await?;
    let tag = preferred.cluster_tag.clone().expect("a cluster tag");
    cluster.stop_node(&tag).await?;
    let mut command = next(&uuid::Uuid::new_v4().to_string());
    executor.execute(&mut command, None).await?;
    assert_eq!(command.into_result(), 2);

    store.close().await;
    Ok(())
}
