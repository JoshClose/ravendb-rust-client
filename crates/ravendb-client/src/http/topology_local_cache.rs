//! Port of `Raven.Client/Http/DatabaseTopologyLocalCache.cs` and
//! `Raven.Client/Http/ClusterTopologyLocalCache.cs`: the last topology seen is saved to a
//! file, so an executor whose initial URLs are all down can still start from the nodes it
//! knew about.
//!
//! Files go to the conventions' `topology_cache_location`, by default the directory of the
//! executable (C#'s `AppContext.BaseDirectory`), named after the database and the hash of
//! the initial URLs. `disable_topology_cache` turns this off. Failures are logged and
//! otherwise ignored, as in C#.

use crate::documents::conventions::DocumentConventions;
use crate::http::{ClusterTopology, ClusterTopologyResponse, ServerNode, ServerNodeRole, Topology};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The directory the files go to.
fn cache_location(conventions: &DocumentConventions) -> Option<PathBuf> {
    conventions.topology_cache_location().or_else(|| {
        std::env::current_exe()
            .ok()?
            .parent()
            .map(Path::to_path_buf)
    })
}

fn persisted_at() -> String {
    crate::serde::format_date_time_offset(&chrono::Utc::now().fixed_offset())
}

/// Runs blocking file work off the async threads.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path, what: &str) -> Option<T> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "could not read the persisted {what}");
            return None;
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(value) => Some(value),
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "could not understand the persisted {what}");
            None
        }
    }
}

fn write_json(path: &Path, json: &[u8], what: &str) {
    if let Err(e) = std::fs::write(path, json) {
        tracing::warn!(path = %path.display(), error = %e, "could not persist the {what}");
    }
}

fn clear(path: &Path, what: &str) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "could not clear the persisted {what}")
        }
    }
}

/// Port of `DatabaseTopologyLocalCache`.
pub(crate) mod database {
    use super::*;

    const WHAT: &str = "database topology";

    #[derive(Serialize)]
    #[serde(rename_all = "PascalCase")]
    struct PersistedTopology<'a> {
        nodes: Vec<PersistedNode<'a>>,
        promotables: Vec<PersistedNode<'a>>,
        etag: i64,
        persisted_at: String,
    }

    /// `ClusterTag` and `ServerRole` are included for debugging only, as in C#.
    #[derive(Serialize)]
    #[serde(rename_all = "PascalCase")]
    struct PersistedNode<'a> {
        url: &'a str,
        database: &'a str,
        cluster_tag: Option<&'a str>,
        server_role: String,
    }

    impl<'a> From<&'a ServerNode> for PersistedNode<'a> {
        fn from(node: &'a ServerNode) -> Self {
            Self {
                url: &node.url,
                database: &node.database,
                cluster_tag: node.cluster_tag.as_deref(),
                server_role: node.server_role.to_string(),
            }
        }
    }

    fn path(
        database_name: &str,
        topology_hash: &str,
        conventions: &DocumentConventions,
    ) -> Option<PathBuf> {
        Some(cache_location(conventions)?.join(format!(
            "{database_name}.{topology_hash}.raven-database-topology"
        )))
    }

    /// Port of `TryLoadAsync`.
    pub(crate) async fn try_load(
        database_name: &str,
        topology_hash: &str,
        conventions: &DocumentConventions,
    ) -> Option<Topology> {
        if conventions.disable_topology_cache() {
            return None;
        }
        let path = path(database_name, topology_hash, conventions)?;
        blocking(move || read_json::<Topology>(&path, WHAT))
            .await
            .flatten()
    }

    /// Port of `TrySavingAsync`: writes the topology unless the file already has one with the
    /// same or a newer etag; `None` deletes the file.
    pub(crate) async fn try_saving(
        database_name: &str,
        topology_hash: &str,
        topology: Option<&Topology>,
        conventions: &DocumentConventions,
    ) {
        if conventions.disable_topology_cache() {
            return;
        }
        let Some(path) = path(database_name, topology_hash, conventions) else {
            return;
        };
        let Some(topology) = topology else {
            blocking(move || clear(&path, WHAT)).await;
            return;
        };
        let persisted = PersistedTopology {
            nodes: topology.nodes.iter().map(PersistedNode::from).collect(),
            promotables: topology
                .promotables
                .iter()
                .map(PersistedNode::from)
                .collect(),
            etag: topology.etag,
            persisted_at: persisted_at(),
        };
        let json = match serde_json::to_vec(&persisted) {
            Ok(json) => json,
            Err(e) => {
                tracing::warn!(error = %e, "could not persist the {WHAT}");
                return;
            }
        };
        let etag = topology.etag;
        blocking(move || {
            if let Some(existing) = read_json::<Topology>(&path, WHAT)
                && existing.etag >= etag
            {
                tracing::debug!(
                    "skipping save topology with etag {etag} to cache as the cache already have a topology with etag: {}",
                    existing.etag
                );
                return;
            }
            write_json(&path, &json, WHAT);
        })
        .await;
    }
}

/// Port of `ClusterTopologyLocalCache`.
pub(crate) mod cluster {
    use super::*;

    const WHAT: &str = "cluster topology";

    #[derive(Serialize)]
    #[serde(rename_all = "PascalCase")]
    struct PersistedClusterTopology<'a> {
        topology: Option<&'a ClusterTopology>,
        leader: Option<&'a str>,
        node_tag: Option<&'a str>,
        server_role: &'a ServerNodeRole,
        etag: i64,
        persisted_at: String,
    }

    fn path(topology_hash: &str, conventions: &DocumentConventions) -> Option<PathBuf> {
        Some(cache_location(conventions)?.join(format!("{topology_hash}.raven-cluster-topology")))
    }

    /// Port of `TryLoadAsync`.
    pub(crate) async fn try_load(
        topology_hash: &str,
        conventions: &DocumentConventions,
    ) -> Option<ClusterTopologyResponse> {
        if conventions.disable_topology_cache() {
            return None;
        }
        let path = path(topology_hash, conventions)?;
        blocking(move || read_json::<ClusterTopologyResponse>(&path, WHAT))
            .await
            .flatten()
    }

    /// Port of `TrySavingAsync`; `None` deletes the file.
    pub(crate) async fn try_saving(
        topology_hash: &str,
        response: Option<&ClusterTopologyResponse>,
        conventions: &DocumentConventions,
    ) {
        if conventions.disable_topology_cache() {
            return;
        }
        let Some(path) = path(topology_hash, conventions) else {
            return;
        };
        let Some(response) = response else {
            blocking(move || clear(&path, WHAT)).await;
            return;
        };
        let persisted = PersistedClusterTopology {
            topology: response.topology.as_ref(),
            leader: response.leader.as_deref(),
            node_tag: response.node_tag.as_deref(),
            server_role: &response.server_role,
            etag: response.etag,
            persisted_at: persisted_at(),
        };
        match serde_json::to_vec(&persisted) {
            Ok(json) => {
                blocking(move || write_json(&path, &json, WHAT)).await;
            }
            Err(e) => tracing::warn!(error = %e, "could not persist the {WHAT}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn conventions(dir: &Path) -> DocumentConventions {
        DocumentConventions::builder()
            .topology_cache_location(dir.to_path_buf())
            .build()
            .unwrap()
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ravendb-topology-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn topology(etag: i64, tags: &[&str]) -> Topology {
        Topology::new(
            etag,
            tags.iter()
                .map(|t| {
                    ServerNode::new(format!("http://{t}"), "db")
                        .with_cluster_tag(*t)
                        .with_server_role(ServerNodeRole::Member)
                })
                .collect(),
        )
    }

    #[tokio::test]
    async fn saves_and_loads_database_topologies_by_etag() {
        let dir = temp_dir();
        let conventions = conventions(&dir);
        assert!(
            database::try_load("db", "ABC", &conventions)
                .await
                .is_none()
        );

        database::try_saving("db", "ABC", Some(&topology(5, &["A", "B"])), &conventions).await;
        let file = dir.join("db.ABC.raven-database-topology");
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(json["Etag"], 5);
        assert_eq!(json["Nodes"][1]["ClusterTag"], "B");
        assert_eq!(json["Nodes"][0]["ServerRole"], "Member");
        assert_eq!(json["Promotables"], serde_json::json!([]));
        assert!(json["PersistedAt"].as_str().unwrap().ends_with("+00:00"));

        // An older topology doesn't replace a newer one.
        database::try_saving("db", "ABC", Some(&topology(3, &["C"])), &conventions).await;
        let loaded = database::try_load("db", "ABC", &conventions).await.unwrap();
        assert_eq!(loaded.etag, 5);
        assert_eq!(loaded.nodes.len(), 2);
        assert_eq!(loaded.nodes[0].url, "http://A");

        database::try_saving("db", "ABC", None, &conventions).await;
        assert!(!file.exists());

        let disabled = conventions
            .to_builder()
            .disable_topology_cache(true)
            .build()
            .unwrap();
        database::try_saving("db", "ABC", Some(&topology(9, &["A"])), &disabled).await;
        assert!(!file.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn saves_and_loads_cluster_topologies() {
        let dir = temp_dir();
        let conventions = conventions(&dir);
        let mut members = BTreeMap::new();
        members.insert("A".to_owned(), "http://a".to_owned());
        let response: ClusterTopologyResponse = serde_json::from_value(serde_json::json!({
            "Leader": "A",
            "NodeTag": "A",
            "ServerRole": "Member",
            "Etag": 4,
            "Topology": { "TopologyId": "t", "Members": members, "Promotables": {}, "Watchers": {}, "Etag": 4 }
        }))
        .unwrap();
        cluster::try_saving("HASH", Some(&response), &conventions).await;
        let loaded = cluster::try_load("HASH", &conventions).await.unwrap();
        assert_eq!(loaded.etag, 4);
        assert_eq!(loaded.leader.as_deref(), Some("A"));
        assert_eq!(loaded.topology.unwrap().url_from_tag("A"), Some("http://a"));
        // Unreadable files are ignored.
        std::fs::write(dir.join("BAD.raven-cluster-topology"), b"{not json").unwrap();
        assert!(cluster::try_load("BAD", &conventions).await.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
