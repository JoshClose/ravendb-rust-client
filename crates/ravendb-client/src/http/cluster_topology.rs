//! Port of `Raven.Client/Http/ClusterTopology.cs` (with `NodeStatus`) and
//! `Raven.Client/Http/ClusterTopologyResponse.cs`.

use crate::http::ServerNodeRole;
use crate::http::server_node::null_as_default;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// The nodes of a RavenDB cluster by tag, as `GET /cluster/topology` returns them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ClusterTopology {
    /// The cluster's id.
    #[serde(default)]
    pub topology_id: Option<String>,
    /// The voting members: tag → URL.
    #[serde(default, deserialize_with = "null_as_default")]
    pub members: BTreeMap<String, String>,
    /// Nodes that are joining: tag → URL.
    #[serde(default, deserialize_with = "null_as_default")]
    pub promotables: BTreeMap<String, String>,
    /// Non-voting members: tag → URL.
    #[serde(default, deserialize_with = "null_as_default")]
    pub watchers: BTreeMap<String, String>,
    /// The last node tag that was assigned.
    #[serde(default)]
    pub last_node_id: Option<String>,
    /// The topology's etag (its Raft index).
    #[serde(default)]
    pub etag: i64,
}

impl ClusterTopology {
    /// Port of `Contains`: whether the tag is a member, promotable or watcher.
    pub fn contains(&self, node: &str) -> bool {
        self.members.contains_key(node)
            || self.promotables.contains_key(node)
            || self.watchers.contains_key(node)
    }

    /// Port of `GetUrlFromTag`.
    pub fn url_from_tag(&self, tag: &str) -> Option<&str> {
        self.members
            .get(tag)
            .or_else(|| self.promotables.get(tag))
            .or_else(|| self.watchers.get(tag))
            .map(String::as_str)
    }

    /// Port of `TryGetNodeTagByUrl`.
    pub fn node_tag_by_url(&self, node_url: &str) -> Option<&str> {
        self.members
            .iter()
            .chain(self.promotables.iter())
            .chain(self.watchers.iter())
            .find(|(_, url)| url.as_str() == node_url)
            .map(|(tag, _)| tag.as_str())
    }

    /// Port of `AllNodes`: members, promotables and watchers together.
    pub fn all_nodes(&self) -> BTreeMap<String, String> {
        let mut all = self.members.clone();
        all.extend(self.promotables.clone());
        all.extend(self.watchers.clone());
        all
    }

    /// Port of `GetServerRoleForTag`.
    pub fn server_role_for_tag(&self, node_tag: &str) -> ServerNodeRole {
        if self.members.contains_key(node_tag) || self.watchers.contains_key(node_tag) {
            ServerNodeRole::Member
        } else if self.promotables.contains_key(node_tag) {
            ServerNodeRole::Promotable
        } else {
            ServerNodeRole::None
        }
    }
}

/// Port of `NodeStatus`: the leader's view of its connection to a node.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct NodeStatus {
    /// The node's name.
    #[serde(default)]
    pub name: Option<String>,
    /// Whether the leader is connected to the node.
    #[serde(default)]
    pub connected: bool,
    /// Why the connection failed, if it did.
    #[serde(default)]
    pub error_details: Option<String>,
    /// When the leader last sent to the node.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_sent: Option<DateTime<Utc>>,
    /// When the node last replied.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_reply: Option<DateTime<Utc>>,
    /// The last message sent.
    #[serde(default)]
    pub last_sent_message: Option<String>,
    /// The last Raft index both agree on.
    #[serde(default)]
    pub last_matching_index: i64,
}

/// Port of `ClusterTopologyResponse`: the body of `GET /cluster/topology`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ClusterTopologyResponse {
    /// The leader's tag.
    #[serde(default)]
    pub leader: Option<String>,
    /// The tag of the node that answered.
    #[serde(default)]
    pub node_tag: Option<String>,
    /// The answering node's role.
    #[serde(default)]
    pub server_role: ServerNodeRole,
    /// The cluster topology.
    #[serde(default)]
    pub topology: Option<ClusterTopology>,
    /// The topology etag.
    #[serde(default)]
    pub etag: i64,
    /// The leader's connection status for each node.
    #[serde(default, deserialize_with = "null_as_default")]
    pub status: HashMap<String, NodeStatus>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_cluster_topology_response() {
        let json = r#"{"Topology":{"TopologyId":"x","AllNodes":{"A":"http://a"},"Members":{"A":"http://a"},"Promotables":{},"Watchers":{"B":"http://b"},"LastNodeId":"B","Etag":5},"Etag":5,"Leader":"A","LeaderShipDuration":1,"CurrentState":"Leader","NodeTag":"A","CurrentTerm":1,"NodeLicenseDetails":{},"ServerRole":"Member","Status":{"B":{"Name":"B","Connected":true,"ErrorDetails":null,"LastSent":"2026-12-11T10:15:30.1234567Z","LastReply":"2026-12-11T10:15:30.1234567Z","LastSentMessage":"Heartbeat","LastMatchingIndex":5}}}"#;
        let response: ClusterTopologyResponse = serde_json::from_str(json).unwrap();
        assert_eq!(response.leader.as_deref(), Some("A"));
        assert_eq!(response.server_role, ServerNodeRole::Member);
        let topology = response.topology.unwrap();
        assert_eq!(topology.url_from_tag("B"), Some("http://b"));
        assert_eq!(topology.node_tag_by_url("http://a"), Some("A"));
        assert_eq!(topology.server_role_for_tag("B"), ServerNodeRole::Member);
        assert_eq!(topology.all_nodes().len(), 2);
        assert!(response.status["B"].connected);
    }
}
