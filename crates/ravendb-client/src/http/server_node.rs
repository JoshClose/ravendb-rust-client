//! Port of `Raven.Client/Http/ServerNode.cs`.

use crate::http::Topology;
use crate::http::cluster_topology::ClusterTopology;
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

/// A node of a database group or cluster: a server URL and the database on it.
///
/// Two nodes are equal when their URL and database are equal, as in C#. The server version
/// the request executor last saw is shared by clones of the same node.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ServerNode {
    /// The server URL, such as `http://127.0.0.1:8080`, without a trailing slash.
    pub url: String,
    /// The database name; empty for the nodes of a cluster topology.
    #[serde(default, deserialize_with = "null_as_default")]
    pub database: String,
    /// The node's tag in the cluster, such as `A`.
    #[serde(default)]
    pub cluster_tag: Option<String>,
    /// The node's role in the database group.
    #[serde(default)]
    pub server_role: ServerNodeRole,
    #[serde(skip)]
    version: Arc<ServerVersion>,
}

/// Port of `ServerNode.Role`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum ServerNodeRole {
    /// `None`.
    #[default]
    None,
    /// `Promotable`: catching up before it becomes a member.
    Promotable,
    /// `Member`: a full member of the database group.
    Member,
    /// `Rehab`: recovering after a failure.
    Rehab,
    /// A role this client version doesn't know.
    Unknown(String),
}

impl From<String> for ServerNodeRole {
    fn from(value: String) -> Self {
        match value.as_str() {
            "None" => ServerNodeRole::None,
            "Promotable" => ServerNodeRole::Promotable,
            "Member" => ServerNodeRole::Member,
            "Rehab" => ServerNodeRole::Rehab,
            _ => ServerNodeRole::Unknown(value),
        }
    }
}

impl From<ServerNodeRole> for String {
    fn from(value: ServerNodeRole) -> Self {
        value.to_string()
    }
}

impl fmt::Display for ServerNodeRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ServerNodeRole::None => "None",
            ServerNodeRole::Promotable => "Promotable",
            ServerNodeRole::Member => "Member",
            ServerNodeRole::Rehab => "Rehab",
            ServerNodeRole::Unknown(value) => value,
        })
    }
}

#[derive(Debug, Default)]
struct ServerVersion {
    state: Mutex<ServerVersionState>,
    last_server_version_check: AtomicI32,
}

#[derive(Debug, Default)]
struct ServerVersionState {
    last_server_version: Option<String>,
    supports_atomic_cluster_writes: Option<bool>,
}

impl ServerNode {
    /// A node with the given URL and database, no cluster tag and the `None` role.
    pub fn new(url: impl Into<String>, database: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            database: database.into(),
            cluster_tag: None,
            server_role: ServerNodeRole::None,
            version: Arc::default(),
        }
    }

    /// Sets the cluster tag.
    pub fn with_cluster_tag(mut self, cluster_tag: impl Into<String>) -> Self {
        self.cluster_tag = Some(cluster_tag.into());
        self
    }

    /// Sets the role.
    pub fn with_server_role(mut self, server_role: ServerNodeRole) -> Self {
        self.server_role = server_role;
        self
    }

    /// The server version from the node's last `Raven-Server-Version` header.
    pub fn last_server_version(&self) -> Option<String> {
        self.lock_version().last_server_version.clone()
    }

    /// Port of `ShouldUpdateServerVersion`: true when the version is unknown or was last
    /// checked more than 100 requests ago.
    pub fn should_update_server_version(&self) -> bool {
        if self.lock_version().last_server_version.is_none()
            || self
                .version
                .last_server_version_check
                .load(Ordering::Relaxed)
                > 100
        {
            return true;
        }
        self.version
            .last_server_version_check
            .fetch_add(1, Ordering::Relaxed);
        false
    }

    /// Port of `UpdateServerVersion`.
    pub fn update_server_version(&self, server_version: Option<&str>) {
        let supports = server_version
            .and_then(parse_major_minor)
            .map(|(major, minor)| (major == 5 && minor >= 2) || major > 5)
            .unwrap_or(false);
        let mut state = self.lock_version();
        state.last_server_version = server_version.map(str::to_owned);
        state.supports_atomic_cluster_writes = Some(supports);
        drop(state);
        self.version
            .last_server_version_check
            .store(0, Ordering::Relaxed);
    }

    /// Port of `DiscardServerVersion`, used when the node is down.
    pub fn discard_server_version(&self) {
        self.lock_version().last_server_version = None;
        self.version
            .last_server_version_check
            .store(0, Ordering::Relaxed);
    }

    /// Port of `SupportsAtomicClusterWrites`: the server is 5.2 or newer (used by cluster-wide
    /// transactions in the session).
    #[allow(dead_code)]
    pub(crate) fn supports_atomic_cluster_writes(&self) -> bool {
        if let Some(value) = self.lock_version().supports_atomic_cluster_writes {
            return value;
        }
        let version = self.last_server_version();
        self.update_server_version(version.as_deref());
        self.lock_version()
            .supports_atomic_cluster_writes
            .unwrap_or(false)
    }

    /// Port of `ServerNode.CreateFrom(ClusterTopology, etag)`: members and watchers become
    /// member nodes.
    pub(crate) fn create_from(topology: Option<&ClusterTopology>, etag: i64) -> Topology {
        let mut new_topology = Topology::new(etag, Vec::new());
        let Some(topology) = topology else {
            return new_topology;
        };
        for (tag, url) in topology.members.iter().chain(topology.watchers.iter()) {
            new_topology.nodes.push(
                ServerNode::new(url.clone(), String::new())
                    .with_cluster_tag(tag.clone())
                    .with_server_role(ServerNodeRole::Member),
            );
        }
        new_topology
    }

    fn lock_version(&self) -> std::sync::MutexGuard<'_, ServerVersionState> {
        // A poisoned lock only means another thread panicked mid-update; the data is a plain
        // cache, so keep using it.
        self.version
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn parse_major_minor(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.split('.');
    let major = parts.next()?.trim().parse().ok()?;
    let minor = parts.next()?.trim().parse().ok()?;
    Some((major, minor))
}

pub(crate) fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

impl PartialEq for ServerNode {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url && self.database == other.database
    }
}

impl Eq for ServerNode {}

impl Hash for ServerNode {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.url.hash(state);
        self.database.hash(state);
    }
}

impl fmt::Debug for ServerNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerNode")
            .field("url", &self.url)
            .field("database", &self.database)
            .field("cluster_tag", &self.cluster_tag)
            .field("server_role", &self.server_role)
            .finish()
    }
}

impl fmt::Display for ServerNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{{Url: {}, Database: {}, ClusterTag: {}, ServerRole: {}}}",
            self.url,
            self.database,
            self.cluster_tag.as_deref().unwrap_or_default(),
            self.server_role
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nodes_from_topology_json() {
        let json = r#"{"Url":"http://127.0.0.1:8080","ClusterTag":"A","ServerRole":"Member","Database":"db","Extra":1}"#;
        let node: ServerNode = serde_json::from_str(json).unwrap();
        assert_eq!(node.url, "http://127.0.0.1:8080");
        assert_eq!(node.database, "db");
        assert_eq!(node.cluster_tag.as_deref(), Some("A"));
        assert_eq!(node.server_role, ServerNodeRole::Member);

        let node: ServerNode =
            serde_json::from_str(r#"{"Url":"http://a","Database":null,"ServerRole":"Observer"}"#)
                .unwrap();
        assert_eq!(node.database, "");
        assert_eq!(node.server_role, ServerNodeRole::Unknown("Observer".into()));
    }

    #[test]
    fn equality_uses_url_and_database_only() {
        let a = ServerNode::new("http://a", "db").with_cluster_tag("A");
        let b = ServerNode::new("http://a", "db").with_server_role(ServerNodeRole::Member);
        assert_eq!(a, b);
        assert_ne!(a, ServerNode::new("http://a", "other"));
        assert_eq!(
            a.to_string(),
            "{Url: http://a, Database: db, ClusterTag: A, ServerRole: None}"
        );
    }

    #[test]
    fn tracks_the_server_version_like_csharp() {
        let node = ServerNode::new("http://a", "db");
        assert!(node.should_update_server_version());
        node.update_server_version(Some("6.2.24"));
        let clone = node.clone();
        assert_eq!(clone.last_server_version().as_deref(), Some("6.2.24"));
        assert!(clone.supports_atomic_cluster_writes());
        for _ in 0..=100 {
            assert!(!node.should_update_server_version());
        }
        assert!(node.should_update_server_version());
        node.discard_server_version();
        assert_eq!(clone.last_server_version(), None);
        node.update_server_version(Some("5.1"));
        assert!(!node.supports_atomic_cluster_writes());
    }
}
