//! Port of `Raven.Client/ServerWide/DatabaseRecord.cs` and `DatabaseTopology.cs`.
//!
//! Phase 1 has what creating a database needs. The full record (indexes, revisions,
//! expiration, ETL, replication, sharding, integrations, …) is added by the server
//! operations work (agent c).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The configuration of a database, stored in the cluster.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DatabaseRecord {
    /// The database name.
    pub database_name: String,
    /// Whether the database is disabled.
    #[serde(default)]
    pub disabled: bool,
    /// Whether the database is encrypted.
    #[serde(default)]
    pub encrypted: bool,
    /// The nodes of the database group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topology: Option<DatabaseTopology>,
    /// Database-level configuration overrides (`Settings`).
    #[serde(
        default,
        skip_serializing_if = "HashMap::is_empty",
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub settings: HashMap<String, String>,
}

impl DatabaseRecord {
    /// Port of `DatabaseRecord(string databaseName)`.
    pub fn new(database_name: impl Into<String>) -> Self {
        Self {
            database_name: database_name.into(),
            ..Self::default()
        }
    }
}

/// The nodes of a database group and their roles.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DatabaseTopology {
    /// Tags of the member nodes.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub members: Vec<String>,
    /// Tags of nodes catching up.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub promotables: Vec<String>,
    /// Tags of nodes recovering from a failure.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub rehabs: Vec<String>,
    /// How many nodes hold the database.
    #[serde(default)]
    pub replication_factor: i32,
    /// Whether the cluster moves the database when nodes fail.
    #[serde(default)]
    pub dynamic_nodes_distribution: bool,
}

impl DatabaseTopology {
    /// Port of `AllNodes`: members, promotables and rehabs.
    pub fn all_nodes(&self) -> impl Iterator<Item = &str> {
        self.members
            .iter()
            .chain(&self.promotables)
            .chain(&self.rehabs)
            .map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_a_minimal_record() {
        let record = DatabaseRecord::new("Northwind");
        assert_eq!(
            serde_json::to_string(&record).unwrap(),
            r#"{"DatabaseName":"Northwind","Disabled":false,"Encrypted":false}"#
        );
        let topology: DatabaseTopology = serde_json::from_str(
            r#"{"Members":["A"],"Promotables":[],"Rehabs":null,"ReplicationFactor":1,"Stamp":{}}"#,
        )
        .unwrap();
        assert_eq!(topology.all_nodes().collect::<Vec<_>>(), ["A"]);
    }
}
