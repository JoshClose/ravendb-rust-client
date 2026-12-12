//! Port of `Raven.Client/Documents/Operations/Replication/InternalReplication.cs`.
//!
//! Not ported: `IsEqualTo` and `GetHashCode`, which the server uses.

use crate::documents::replication::{
    ReplicationNode, ReplicationType, ReplicationTypeTag, tag, url_trimmed,
};
use serde::{Deserialize, Serialize};

/// Port of `InternalReplication`: replication between two nodes of a database group.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct InternalReplication {
    /// Port of `ReplicationNode.Database`.
    #[serde(default)]
    pub database: Option<String>,
    /// Port of `ReplicationNode.Url`, written without trailing slashes.
    #[serde(default, with = "crate::documents::replication::url_serde")]
    pub url: Option<String>,
    /// Port of `ReplicationNode.Disabled`.
    #[serde(default)]
    pub disabled: bool,
    #[serde(default, rename = "Type")]
    replication_type: ReplicationTypeTag<{ tag::INTERNAL }>,
    /// Port of `NodeTag`: the destination node.
    #[serde(default)]
    pub node_tag: Option<String>,
}

impl ReplicationNode for InternalReplication {
    fn database(&self) -> Option<&str> {
        self.database.as_deref()
    }

    fn url(&self) -> Option<&str> {
        url_trimmed(&self.url)
    }

    fn disabled(&self) -> bool {
        self.disabled
    }

    fn replication_type(&self) -> ReplicationType {
        self.replication_type.replication_type()
    }

    /// Port of `FromString`: `[node/url]`.
    fn describe(&self) -> String {
        format!(
            "[{}/{}]",
            self.node_tag.as_deref().unwrap_or_default(),
            self.url().unwrap_or_default()
        )
    }
}
