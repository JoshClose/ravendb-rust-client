//! [`TestCluster`]: a three-node RavenDB cluster for tests, started with the `docker` CLI.
//!
//! # Layout
//!
//! A small holder container owns the network namespace and publishes six free ports of the
//! host's `127.0.0.1` (an HTTP and a TCP port per node). The three RavenDB containers (nodes
//! `A`, `B` and `C`) join that namespace, each listening on its own ports, so every node is
//! reachable at `http://127.0.0.1:<port>` from the other nodes and from the host. Those are
//! the URLs the cluster topology reports. Stopping a node container leaves the others (and
//! the network) running, and starting it again brings the node back with its data.
//!
//! # Sharing
//!
//! A test process starts one cluster, on first use, and tests take turns with it:
//! [`TestCluster::shared`] waits for an exclusive lease, which the returned handle holds until
//! it is dropped. Each lease begins with every node running and the cluster converged, so a
//! test may stop nodes without cleaning up after itself.
//!
//! # License
//!
//! A cluster needs a RavenDB license (an unlicensed server refuses to add nodes). The license
//! comes from `RAVEN_License`, else from the file named by `RAVENDB_TEST_LICENSE_FILE`. Without
//! one, [`cluster`](crate::cluster) and [`TestCluster::shared`] print a note and return
//! `Ok(None)`, so cluster tests skip themselves where no license is configured.

use crate::database::TestDatabase;
use crate::docker::{self, Container, LABEL, NAME_PREFIX, SESSION_LABEL};
use crate::error::{Error, Result};
use crate::server::{
    DEFAULT_STARTUP_TIMEOUT, IMAGE_ENV, TestServer, check, http_client, license_from_env,
    non_empty_env, send,
};
use serde_json::Value;
use std::fmt;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, OnceCell, OwnedMutexGuard};

/// The node tags, in the order the nodes are created.
pub const CLUSTER_TAGS: [&str; 3] = ["A", "B", "C"];

/// How long to wait for the nodes to agree on members and a leader.
const CONVERGE_TIMEOUT: Duration = Duration::from_secs(120);

struct ClusterNode {
    tag: &'static str,
    url: String,
    container: Container,
}

struct ClusterInner {
    _holder: Container,
    nodes: Vec<ClusterNode>,
}

static SHARED: OnceCell<std::result::Result<Arc<ClusterInner>, String>> = OnceCell::const_new();
static LEASE: LazyLock<Arc<Mutex<()>>> = LazyLock::new(|| Arc::new(Mutex::new(())));

/// A three-node cluster (nodes `A`, `B` and `C`) for tests that need failover, load
/// balancing or replication.
///
/// The nodes are Docker containers sharing one network namespace, each reachable at
/// `http://127.0.0.1:<port>` from the host and from the other nodes. A test process starts
/// one cluster on first use, and [`TestCluster::shared`] lends it to one test at a time, with
/// every node running and the cluster converged at the start of each lease. A cluster needs
/// a RavenDB license (`RAVEN_License` or `RAVENDB_TEST_LICENSE_FILE`); without one,
/// [`cluster`](crate::cluster) returns `Ok(None)`.
///
/// ```no_run
/// #[tokio::test]
/// #[ignore = "requires a RavenDB server"]
/// async fn fails_over() -> Result<(), Box<dyn std::error::Error>> {
///     let Some(cluster) = ravendb_test_driver::cluster().await? else {
///         return Ok(()); // no license: skipped
///     };
///     let db = cluster.create_database().await?;
///     let store = db.store()?; // knows all three URLs
///     cluster.stop_node("A").await?;
///     // ... requests fail over to B or C ...
///     store.close().await;
///     Ok(())
/// }
/// # fn main() {}
/// ```
pub struct TestCluster {
    inner: Arc<ClusterInner>,
    http: reqwest::Client,
    _lease: OwnedMutexGuard<()>,
}

impl fmt::Debug for TestCluster {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestCluster")
            .field("urls", &self.urls())
            .finish()
    }
}

impl TestCluster {
    /// The cluster shared by the tests of this process, started on first use, with an
    /// exclusive lease held until the handle is dropped. `Ok(None)` when no license is
    /// available (after printing a note to standard error).
    ///
    /// The image comes from `RAVENDB_TEST_IMAGE`, else [`DEFAULT_IMAGE`](crate::DEFAULT_IMAGE).
    /// If startup fails, every later call in the process returns the same error.
    pub async fn shared() -> Result<Option<TestCluster>> {
        let Some(license) = license_from_env() else {
            eprintln!(
                "ravendb-test-driver: skipping a cluster test: a 3-node cluster needs a RavenDB \
                 license; set RAVEN_License or RAVENDB_TEST_LICENSE_FILE"
            );
            return Ok(None);
        };
        let lease = LEASE.clone().lock_owned().await;
        let inner = SHARED
            .get_or_init(|| async {
                start_cluster(&license)
                    .await
                    .map(Arc::new)
                    .map_err(|e| e.to_string())
            })
            .await;
        let inner = match inner {
            Ok(inner) => inner.clone(),
            Err(message) => return Err(Error::SharedServer(message.clone())),
        };
        let cluster = TestCluster {
            inner,
            http: http_client(None)?,
            _lease: lease,
        };
        cluster.ensure_all_nodes_running().await?;
        Ok(Some(cluster))
    }

    /// The node tags, `A`, `B` and `C`.
    pub fn tags(&self) -> Vec<&'static str> {
        self.inner.nodes.iter().map(|n| n.tag).collect()
    }

    /// The node URLs, in tag order, such as `http://127.0.0.1:55001`.
    pub fn urls(&self) -> Vec<String> {
        self.inner.nodes.iter().map(|n| n.url.clone()).collect()
    }

    /// The URL of the node with the given tag.
    pub fn url(&self, tag: &str) -> Result<&str> {
        Ok(&self.node(tag)?.url)
    }

    fn node(&self, tag: &str) -> Result<&ClusterNode> {
        self.inner
            .nodes
            .iter()
            .find(|n| n.tag.eq_ignore_ascii_case(tag))
            .ok_or_else(|| Error::Config(format!("the test cluster has no node {tag:?}")))
    }

    /// A store builder with every node's URL, without a database.
    pub fn store_builder(&self) -> ravendb_client::DocumentStoreBuilder {
        ravendb_client::DocumentStore::builder().urls(self.urls())
    }

    /// A `ravendb_client::DocumentStore` with every node's URL, without a default database
    /// (for server operations).
    pub fn store(&self) -> Result<ravendb_client::DocumentStore> {
        Ok(self.store_builder().initialize()?)
    }

    /// Creates a database with a unique name on all three nodes (replication factor 3) and
    /// waits until every node is a member of its group. Its stores know all three URLs. It is
    /// hard-deleted like a database from
    /// [`TestServer::create_database`](crate::TestServer::create_database).
    pub async fn create_database(&self) -> Result<TestDatabase> {
        let name = format!("test_{}", uuid::Uuid::new_v4().simple());
        let leader_url = self.url(&self.leader().await?)?.to_owned();
        let url = format!("{leader_url}/admin/databases");
        let raft_request_id = uuid::Uuid::new_v4().to_string();
        let record = serde_json::json!({
            "DatabaseName": name,
            "Disabled": false,
            "Encrypted": false,
            "Settings": {},
        });
        let request = self
            .http
            .put(&url)
            .query(&[
                ("name", name.as_str()),
                ("replicationFactor", "3"),
                ("raft-request-id", &raft_request_id),
            ])
            .json(&record);
        send(request, "PUT", &url).await?;
        let db = TestDatabase::new(TestServer::unmanaged(leader_url)?, name).with_urls(self.urls());
        self.wait_for_database_members(db.name()).await?;
        Ok(db)
    }

    /// The tag of the current leader, as node `A` (or the first node that answers) sees it.
    pub async fn leader(&self) -> Result<String> {
        let started = Instant::now();
        loop {
            for node in &self.inner.nodes {
                if let Ok(topology) = self.cluster_topology(&node.url).await
                    && let Some(leader) = topology["Leader"].as_str().filter(|l| !l.is_empty())
                {
                    return Ok(leader.to_owned());
                }
            }
            if started.elapsed() > CONVERGE_TIMEOUT {
                return Err(Error::Timeout(
                    "no node of the test cluster reports a leader".into(),
                ));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Stops the node's container (as if the server went down). The other nodes keep running.
    pub async fn stop_node(&self, tag: &str) -> Result<()> {
        let node = self.node(tag)?;
        docker::docker(&["stop", "--time", "10", &node.container.name]).await?;
        Ok(())
    }

    /// Starts a stopped node again and waits until it answers and the cluster has converged.
    pub async fn start_node(&self, tag: &str) -> Result<()> {
        let node = self.node(tag)?;
        if docker::is_running(&node.container.name).await != Some(true) {
            docker::docker(&["start", &node.container.name]).await?;
        }
        self.wait_ready(node).await?;
        self.wait_for_members().await
    }

    /// Waits until every node reports all three nodes as members and the same leader.
    pub async fn wait_for_members(&self) -> Result<()> {
        let started = Instant::now();
        loop {
            let mut last = String::new();
            let mut leaders = Vec::new();
            for node in &self.inner.nodes {
                match self.cluster_topology(&node.url).await {
                    Ok(t) => {
                        let members = t["Topology"]["Members"].as_object().map_or(0, |m| m.len());
                        let leader = t["Leader"].as_str().unwrap_or_default().to_owned();
                        if members != self.inner.nodes.len() || leader.is_empty() {
                            last = format!("{}: {members} members, leader {leader:?}", node.tag);
                        }
                        leaders.push(leader);
                    }
                    Err(e) => last = format!("{}: {e}", node.tag),
                }
            }
            leaders.dedup();
            if last.is_empty() && leaders.len() == 1 {
                return Ok(());
            }
            if started.elapsed() > CONVERGE_TIMEOUT {
                return Err(Error::Timeout(format!(
                    "the test cluster did not converge within {CONVERGE_TIMEOUT:?}: {last} (leaders {leaders:?})"
                )));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    async fn ensure_all_nodes_running(&self) -> Result<()> {
        for node in &self.inner.nodes {
            if docker::is_running(&node.container.name).await != Some(true) {
                docker::docker(&["start", &node.container.name]).await?;
            }
        }
        for node in &self.inner.nodes {
            self.wait_ready(node).await?;
        }
        self.wait_for_members().await
    }

    async fn wait_ready(&self, node: &ClusterNode) -> Result<()> {
        TestServer::unmanaged(node.url.clone())?
            .wait_until_ready(DEFAULT_STARTUP_TIMEOUT)
            .await
            .map_err(|e| match e {
                Error::NotReady {
                    url,
                    timeout,
                    reason,
                    ..
                } => Error::NotReady {
                    url,
                    timeout,
                    reason,
                    logs: String::new(),
                },
                other => other,
            })
    }

    async fn cluster_topology(&self, url: &str) -> Result<Value> {
        let url = format!("{url}/cluster/topology");
        let response = self
            .http
            .get(&url)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|source| Error::Http {
                url: url.clone(),
                source,
            })?;
        check(response, "GET", &url)
            .await?
            .json()
            .await
            .map_err(|source| Error::Http { url, source })
    }

    /// Waits until every node of the database's group is a member.
    async fn wait_for_database_members(&self, name: &str) -> Result<()> {
        let started = Instant::now();
        let url = format!("{}/topology?name={name}", self.inner.nodes[0].url);
        loop {
            let response = self
                .http
                .get(&url)
                .send()
                .await
                .map_err(|source| Error::Http {
                    url: url.clone(),
                    source,
                })?;
            let mut last = format!("GET {url} answered {}", response.status());
            if response.status().is_success() {
                let topology: Value = response.json().await.map_err(|source| Error::Http {
                    url: url.clone(),
                    source,
                })?;
                let members = topology["Nodes"].as_array().map_or(0, |nodes| {
                    nodes
                        .iter()
                        .filter(|n| n["ServerRole"].as_str() == Some("Member"))
                        .count()
                });
                if members == self.inner.nodes.len() {
                    return Ok(());
                }
                last = format!("{members} members");
            }
            if started.elapsed() > CONVERGE_TIMEOUT {
                return Err(Error::Timeout(format!(
                    "database {name} did not reach {} members: {last}",
                    self.inner.nodes.len()
                )));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
}

/// Starts the holder and the three nodes, then forms the cluster.
async fn start_cluster(license: &str) -> Result<ClusterInner> {
    let image = non_empty_env(IMAGE_ENV).unwrap_or_else(|| crate::DEFAULT_IMAGE.to_owned());
    let session = docker::session().await?;
    docker::ensure_image(&image).await?;
    let n = docker::CONTAINER_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let prefix = format!("{NAME_PREFIX}-{}-cluster-{n}", &session[..12]);
    let labels = [
        format!("{LABEL}=true"),
        format!("{SESSION_LABEL}={session}"),
        "ravendb-rust-test.role=test-driver-cluster".to_owned(),
    ];

    // The holder publishes every port; a port found free can be taken before Docker binds it.
    let mut attempt = 0;
    let (holder, ports) = loop {
        attempt += 1;
        let ports = docker::free_port_list(CLUSTER_TAGS.len() * 2)?;
        let name = format!("{prefix}-net-{attempt}");
        let mut args: Vec<String> = vec![
            "run".into(),
            "--detach".into(),
            "--name".into(),
            name.clone(),
        ];
        for label in &labels {
            args.push("--label".into());
            args.push(label.clone());
        }
        for port in &ports {
            args.push("--publish".into());
            args.push(format!("127.0.0.1:{port}:{port}"));
        }
        // The nodes share the holder's network, and with it its hosts file.
        args.push(docker::HOST_GATEWAY_ARG.into());
        // The image's health check is for RavenDB, which doesn't run in the holder.
        args.extend([
            "--no-healthcheck".into(),
            "--entrypoint".into(),
            "sleep".into(),
            image.clone(),
            "infinity".into(),
        ]);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        match docker::docker(&refs).await {
            Ok(_) => break (Container { name }, ports),
            Err(e) => {
                docker::remove_container_blocking(&name);
                if !docker::is_port_clash(&e) || attempt >= 5 {
                    return Err(e);
                }
            }
        }
    };

    let mut nodes = Vec::new();
    for (i, tag) in CLUSTER_TAGS.iter().enumerate() {
        let (http_port, tcp_port) = (ports[i * 2], ports[i * 2 + 1]);
        let name = format!("{prefix}-{}", tag.to_ascii_lowercase());
        let mut args: Vec<String> = vec![
            "run".into(),
            "--detach".into(),
            "--name".into(),
            name.clone(),
            "--network".into(),
            format!("container:{}", holder.name),
        ];
        for label in &labels {
            args.push("--label".into());
            args.push(label.clone());
        }
        for (k, v) in docker::server_env(http_port, tcp_port) {
            args.push("--env".into());
            args.push(format!("{k}={v}"));
        }
        // The license goes through the CLI's environment, never the command line.
        args.push("--env".into());
        args.push("RAVEN_License".into());
        args.push(image.clone());
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        if let Err(e) = docker::docker_with_env(&refs, &[("RAVEN_License", license)]).await {
            docker::remove_container_blocking(&name);
            return Err(e);
        }
        nodes.push(ClusterNode {
            tag,
            url: format!("http://127.0.0.1:{http_port}"),
            container: Container { name },
        });
    }
    let inner = ClusterInner {
        _holder: holder,
        nodes,
    };
    form_cluster(&inner).await?;
    Ok(inner)
}

/// Node `A` bootstraps a cluster and adds `B` and `C` (`PUT /admin/cluster/node`, as
/// `AddClusterNodeOperation` does), then the nodes converge.
async fn form_cluster(inner: &ClusterInner) -> Result<()> {
    let http = http_client(None)?;
    for node in &inner.nodes {
        let server = TestServer::unmanaged(node.url.clone())?;
        if let Err(e) = server.wait_until_ready(DEFAULT_STARTUP_TIMEOUT).await {
            let logs = docker::logs_tail(&node.container.name).await;
            return Err(Error::Docker(format!(
                "node {} of the test cluster did not start: {e}\n--- last lines of `docker logs {}` ---\n{logs}",
                node.tag, node.container.name
            )));
        }
    }
    let leader = &inner.nodes[0].url;
    let url = format!("{leader}/admin/cluster/bootstrap");
    send(http.post(&url), "POST", &url).await?;
    for node in inner.nodes.iter().skip(1) {
        let url = format!("{leader}/admin/cluster/node");
        let request = http.put(&url).query(&[
            ("url", node.url.as_str()),
            ("tag", node.tag),
            ("watcher", "false"),
        ]);
        send(request, "PUT", &url).await.map_err(|e| {
            Error::Docker(format!(
                "could not add node {} to the test cluster (is the license valid for 3 nodes?): {e}",
                node.tag
            ))
        })?;
    }
    let started = Instant::now();
    loop {
        let mut converged = true;
        for node in &inner.nodes {
            let url = format!("{}/cluster/topology", node.url);
            let topology: Option<Value> = match http.get(&url).send().await {
                Ok(response) if response.status().is_success() => response.json().await.ok(),
                _ => None,
            };
            let members = topology
                .as_ref()
                .and_then(|t| t["Topology"]["Members"].as_object().map(|m| m.len()))
                .unwrap_or(0);
            let leader = topology
                .as_ref()
                .and_then(|t| t["Leader"].as_str().map(str::to_owned))
                .unwrap_or_default();
            converged &= members == inner.nodes.len() && !leader.is_empty();
        }
        if converged {
            return Ok(());
        }
        if started.elapsed() > CONVERGE_TIMEOUT {
            return Err(Error::Timeout(
                "the test cluster's nodes did not agree on three members and a leader".into(),
            ));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}
