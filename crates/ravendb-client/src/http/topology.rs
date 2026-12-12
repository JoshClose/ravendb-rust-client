//! Port of `Raven.Client/Http/Topology.cs` and `Raven.Client/Http/TopologyHash.cs`.

use crate::http::ServerNode;
use crate::http::server_node::null_as_default;
use serde::{Deserialize, Serialize};

/// The nodes of a database group (or of the cluster, for the cluster request executor) and
/// the etag of that topology.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct Topology {
    /// Increases whenever the topology changes.
    #[serde(default)]
    pub etag: i64,
    /// The nodes requests can go to, in the server's order of preference.
    #[serde(default, deserialize_with = "null_as_default")]
    pub nodes: Vec<ServerNode>,
    /// Nodes that are catching up and don't serve requests yet.
    #[serde(default, deserialize_with = "null_as_default")]
    pub promotables: Vec<ServerNode>,
}

impl Topology {
    /// A topology with the given etag and nodes and no promotables.
    pub fn new(etag: i64, nodes: Vec<ServerNode>) -> Self {
        Self {
            etag,
            nodes,
            promotables: Vec::new(),
        }
    }
}

/// Port of `TopologyHash.GetTopologyHash`: identifies a set of initial URLs in the topology
/// cache file names.
pub(crate) fn topology_hash(initial_urls: &[String]) -> String {
    let key = initial_urls.join(",").to_lowercase();
    format!("{:X}", xxhash_rust::xxh64::xxh64(key.as_bytes(), 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_database_topology_response() {
        let json = r#"{"Nodes":[{"Url":"http://a","ClusterTag":"A","ServerRole":"Member","Database":"db"}],"Promotables":[],"Etag":3,"SomethingNew":true}"#;
        let topology: Topology = serde_json::from_str(json).unwrap();
        assert_eq!(topology.etag, 3);
        assert_eq!(topology.nodes.len(), 1);
        assert!(topology.promotables.is_empty());
        let topology: Topology = serde_json::from_str(r#"{"Etag":1,"Promotables":null}"#).unwrap();
        assert!(topology.nodes.is_empty());
    }

    #[test]
    fn hashes_urls_case_insensitively() {
        let a = topology_hash(&["http://A:8080".into(), "http://b".into()]);
        let b = topology_hash(&["http://a:8080".into(), "http://B".into()]);
        assert_eq!(a, b);
        assert!(
            a.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
        );
    }
}
