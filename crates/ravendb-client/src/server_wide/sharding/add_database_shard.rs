//! Port of `Raven.Client/ServerWide/Sharding/AddDatabaseShardOperation.cs` (with
//! `AddDatabaseShardResult`).

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::server_wide::DatabaseTopology;
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::{dotnet_bool, parse};
use crate::util::{RaftIdGenerator, ResourceNameValidator, escape_data_string};
use serde::Deserialize;

/// Port of `AddDatabaseShardResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AddDatabaseShardResult {
    /// Port of `Name`: the database name.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `ShardNumber`: the number of the new shard.
    #[serde(default)]
    pub shard_number: i32,
    /// Port of `ShardTopology`: the nodes of the new shard.
    #[serde(default)]
    pub shard_topology: Option<DatabaseTopology>,
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: i64,
}

/// Adds a shard to a sharded database (C#'s `AddDatabaseShardOperation`).
///
/// Without nodes or a replication factor the server picks the nodes; without a shard number
/// it picks the next one.
#[derive(Debug, Clone)]
pub struct AddDatabaseShardOperation {
    database_name: String,
    shard_number: Option<i32>,
    nodes: Option<Vec<String>>,
    replication_factor: Option<i32>,
    dynamic_node_distribution: Option<bool>,
}

impl AddDatabaseShardOperation {
    /// Port of `AddDatabaseShardOperation(databaseName)`. Fails if the name isn't a valid
    /// database name.
    pub fn new(database_name: impl Into<String>) -> Result<Self> {
        let database_name = database_name.into();
        ResourceNameValidator::assert_valid_database_name(&database_name)?;
        Ok(Self {
            database_name,
            shard_number: None,
            nodes: None,
            replication_factor: None,
            dynamic_node_distribution: None,
        })
    }

    /// Port of the `shardNumber` argument: the number of the new shard.
    #[must_use]
    pub fn shard_number(mut self, shard_number: i32) -> Self {
        self.shard_number = Some(shard_number);
        self
    }

    /// Port of the `nodes` argument: the nodes of the new shard.
    #[must_use]
    pub fn nodes<I, S>(mut self, nodes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.nodes = Some(nodes.into_iter().map(Into::into).collect());
        self
    }

    /// Port of the `replicationFactor` argument: how many nodes the server puts the shard on.
    #[must_use]
    pub fn replication_factor(mut self, replication_factor: i32) -> Self {
        self.replication_factor = Some(replication_factor);
        self
    }

    /// Port of the `dynamicNodeDistribution` argument.
    #[must_use]
    pub fn dynamic_node_distribution(mut self, enabled: bool) -> Self {
        self.dynamic_node_distribution = Some(enabled);
        self
    }
}

impl ServerOperation for AddDatabaseShardOperation {
    type Command = AddDatabaseShardCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<AddDatabaseShardCommand> {
        Ok(AddDatabaseShardCommand {
            operation: self.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `PUT /admin/databases/shard?name=…` (C#'s internal
/// `AddDatabaseShardOperation.AddDatabaseShardCommand`).
#[derive(Debug, Clone)]
pub struct AddDatabaseShardCommand {
    operation: AddDatabaseShardOperation,
    raft_unique_request_id: String,
    result: Option<AddDatabaseShardResult>,
}

impl RavenCommand for AddDatabaseShardCommand {
    type Result = AddDatabaseShardResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let op = &self.operation;
        let mut url = format!(
            "{}/admin/databases/shard?name={}",
            node.url,
            escape_data_string(&op.database_name)
        );
        if let Some(shard_number) = op.shard_number {
            url.push_str(&format!("&shardNumber={shard_number}"));
        }
        if let Some(replication_factor) = op.replication_factor {
            url.push_str(&format!("&replicationFactor={replication_factor}"));
        }
        if let Some(dynamic) = op.dynamic_node_distribution {
            url.push_str("&dynamicNodeDistribution=");
            url.push_str(dotnet_bool(dynamic));
        }
        for node_tag in op.nodes.iter().flatten() {
            url.push_str("&node=");
            url.push_str(&escape_data_string(node_tag));
        }
        Ok(RavenRequest::put(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the add database shard result")?);
        Ok(())
    }

    fn into_result(self) -> AddDatabaseShardResult {
        take_result(self.result, "AddDatabaseShardCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_result() {
        let mut command = AddDatabaseShardOperation::new("db")
            .unwrap()
            .get_command(&DocumentConventions::default())
            .unwrap();
        command
            .set_response(
                Some(br#"{"Name":"db","ShardNumber":3,"ShardTopology":{"Members":["A"]},"RaftCommandIndex":12}"#),
                false,
            )
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.shard_number, 3);
        assert_eq!(result.shard_topology.unwrap().members, ["A"]);
        assert!(AddDatabaseShardOperation::new("bad/name").is_err());
    }
}
