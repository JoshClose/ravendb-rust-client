//! Port of `Raven.Client/ServerWide/Operations/ModifyDatabaseTopologyOperation.cs` (with
//! `ModifyDatabaseTopologyResult.cs`) and `SetDatabaseDynamicDistributionOperation.cs`.

use super::ServerOperation;
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::DatabaseTopology;
use crate::server_wide::sharding::shard_helper;
use crate::server_wide::support::{dotnet_bool, parse};
use crate::util::{RaftIdGenerator, ResourceNameValidator};
use serde::Deserialize;

/// Port of `ModifyDatabaseTopologyResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ModifyDatabaseTopologyResult {
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: i64,
}

/// Replaces the topology of a database group (C#'s `ModifyDatabaseTopologyOperation`).
#[derive(Debug, Clone)]
pub struct ModifyDatabaseTopologyOperation {
    database_name: String,
    topology: DatabaseTopology,
}

impl ModifyDatabaseTopologyOperation {
    /// Port of `ModifyDatabaseTopologyOperation(databaseName, databaseTopology)`.
    pub fn new(database_name: impl Into<String>, topology: DatabaseTopology) -> Result<Self> {
        let database_name = database_name.into();
        ResourceNameValidator::assert_valid_database_name(&database_name)?;
        Ok(Self {
            database_name,
            topology,
        })
    }

    /// Port of `ModifyDatabaseTopologyOperation(databaseName, shardNumber, databaseTopology)`.
    pub fn for_shard(
        database_name: &str,
        shard_number: i32,
        topology: DatabaseTopology,
    ) -> Result<Self> {
        ResourceNameValidator::assert_valid_database_name(database_name)?;
        Ok(Self {
            database_name: shard_helper::to_shard_name(database_name, shard_number)?,
            topology,
        })
    }
}

impl ServerOperation for ModifyDatabaseTopologyOperation {
    type Command = ModifyDatabaseTopologyCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ModifyDatabaseTopologyCommand> {
        Ok(ModifyDatabaseTopologyCommand {
            database_name: self.database_name.clone(),
            body: RequestBody::json(&self.topology)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /admin/databases/topology/modify?name=…` with the topology (C#'s internal
/// `ModifyDatabaseTopologyCommand`).
#[derive(Debug, Clone)]
pub struct ModifyDatabaseTopologyCommand {
    database_name: String,
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ModifyDatabaseTopologyResult>,
}

impl RavenCommand for ModifyDatabaseTopologyCommand {
    type Result = ModifyDatabaseTopologyResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/admin/databases/topology/modify?name={}",
            node.url, self.database_name
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the modify database topology result")?);
        Ok(())
    }

    fn into_result(self) -> ModifyDatabaseTopologyResult {
        take_result(self.result, "ModifyDatabaseTopologyCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Turns dynamic node distribution of a database group on or off (C#'s
/// `SetDatabaseDynamicDistributionOperation`): with it on, the cluster replaces a failed node
/// with another one.
#[derive(Debug, Clone)]
pub struct SetDatabaseDynamicDistributionOperation {
    database_name: String,
    allow_dynamic_distribution: bool,
}

impl SetDatabaseDynamicDistributionOperation {
    /// Port of `SetDatabaseDynamicDistributionOperation(databaseName,
    /// allowDynamicDistribution)`. Fails if the name is empty.
    pub fn new(database_name: impl Into<String>, allow_dynamic_distribution: bool) -> Result<Self> {
        let database_name = database_name.into();
        if database_name.is_empty() {
            return Err(Error::invalid_argument(
                "databaseName should not be null or empty",
            ));
        }
        Ok(Self {
            database_name,
            allow_dynamic_distribution,
        })
    }
}

impl ServerOperation for SetDatabaseDynamicDistributionOperation {
    type Command = SetDatabaseDynamicDistributionCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<SetDatabaseDynamicDistributionCommand> {
        Ok(SetDatabaseDynamicDistributionCommand {
            database_name: self.database_name.clone(),
            allow_dynamic_distribution: self.allow_dynamic_distribution,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `POST /admin/databases/dynamic-node-distribution?name=…&enable=…` (C#'s private
/// `SetDatabaseDynamicDistributionCommand`).
#[derive(Debug, Clone)]
pub struct SetDatabaseDynamicDistributionCommand {
    database_name: String,
    allow_dynamic_distribution: bool,
    raft_unique_request_id: String,
}

impl RavenCommand for SetDatabaseDynamicDistributionCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/admin/databases/dynamic-node-distribution?name={}&enable={}",
            node.url,
            self.database_name,
            dotnet_bool(self.allow_dynamic_distribution)
        )))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_reads_the_result() {
        assert!(SetDatabaseDynamicDistributionOperation::new("", true).is_err());
        assert!(ModifyDatabaseTopologyOperation::new("a b", DatabaseTopology::new()).is_err());
        let mut command = ModifyDatabaseTopologyOperation::new("db", DatabaseTopology::new())
            .unwrap()
            .get_command(&DocumentConventions::default())
            .unwrap();
        command
            .set_response(Some(br#"{"RaftCommandIndex":42}"#), false)
            .unwrap();
        assert_eq!(command.into_result().raft_command_index, 42);
    }
}
