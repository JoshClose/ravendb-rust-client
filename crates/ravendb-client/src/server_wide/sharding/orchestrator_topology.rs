//! Port of `Raven.Client/ServerWide/Sharding/AddNodeToOrchestratorTopologyOperation.cs` (with
//! `ModifyOrchestratorTopologyResult`) and `RemoveNodeFromOrchestratorTopologyOperation.cs`.

use super::OrchestratorTopology;
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::parse;
use crate::util::{RaftIdGenerator, ResourceNameValidator, escape_data_string};
use serde::Deserialize;

/// Port of `ModifyOrchestratorTopologyResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ModifyOrchestratorTopologyResult {
    /// Port of `Name`: the database name.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `OrchestratorTopology`: the orchestrators after the change.
    #[serde(default)]
    pub orchestrator_topology: Option<OrchestratorTopology>,
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: i64,
}

/// Adds a node to the orchestrators of a sharded database (C#'s
/// `AddNodeToOrchestratorTopologyOperation`); without a node the server picks one.
#[derive(Debug, Clone)]
pub struct AddNodeToOrchestratorTopologyOperation {
    database_name: String,
    node: Option<String>,
}

impl AddNodeToOrchestratorTopologyOperation {
    /// Port of `AddNodeToOrchestratorTopologyOperation(databaseName, node)`.
    pub fn new(database_name: impl Into<String>, node: Option<&str>) -> Result<Self> {
        let database_name = database_name.into();
        ResourceNameValidator::assert_valid_database_name(&database_name)?;
        Ok(Self {
            database_name,
            node: node.map(str::to_owned),
        })
    }
}

impl ServerOperation for AddNodeToOrchestratorTopologyOperation {
    type Command = ModifyOrchestratorTopologyCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ModifyOrchestratorTopologyCommand> {
        let mut url_tail = format!("?name={}", escape_data_string(&self.database_name));
        if let Some(node) = self.node.as_deref().filter(|n| !n.is_empty()) {
            url_tail.push_str(&format!("&node={}", escape_data_string(node)));
        }
        Ok(ModifyOrchestratorTopologyCommand::new(
            http::Method::PUT,
            url_tail,
        ))
    }
}

/// Removes a node from the orchestrators of a sharded database (C#'s
/// `RemoveNodeFromOrchestratorTopologyOperation`).
#[derive(Debug, Clone)]
pub struct RemoveNodeFromOrchestratorTopologyOperation {
    database_name: String,
    node: String,
}

impl RemoveNodeFromOrchestratorTopologyOperation {
    /// Port of `RemoveNodeFromOrchestratorTopologyOperation(databaseName, node)`. Fails if the
    /// name isn't valid or the node is empty.
    pub fn new(database_name: impl Into<String>, node: impl Into<String>) -> Result<Self> {
        let database_name = database_name.into();
        let node = node.into();
        ResourceNameValidator::assert_valid_database_name(&database_name)?;
        if node.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'node')",
            ));
        }
        Ok(Self {
            database_name,
            node,
        })
    }
}

impl ServerOperation for RemoveNodeFromOrchestratorTopologyOperation {
    type Command = ModifyOrchestratorTopologyCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ModifyOrchestratorTopologyCommand> {
        Ok(ModifyOrchestratorTopologyCommand::new(
            http::Method::DELETE,
            format!(
                "?name={}&node={}",
                escape_data_string(&self.database_name),
                escape_data_string(&self.node)
            ),
        ))
    }
}

/// `PUT` or `DELETE /admin/databases/orchestrator?name=…&node=…` (C#'s private
/// `AddNodeToOrchestratorTopologyCommand` and `RemoveNodeFromOrchestratorTopologyCommand`).
#[derive(Debug, Clone)]
pub struct ModifyOrchestratorTopologyCommand {
    method: http::Method,
    query: String,
    raft_unique_request_id: String,
    result: Option<ModifyOrchestratorTopologyResult>,
}

impl ModifyOrchestratorTopologyCommand {
    fn new(method: http::Method, query: String) -> Self {
        Self {
            method,
            query,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        }
    }
}

impl RavenCommand for ModifyOrchestratorTopologyCommand {
    type Result = ModifyOrchestratorTopologyResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::new(
            self.method.clone(),
            format!("{}/admin/databases/orchestrator{}", node.url, self.query),
        ))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the orchestrator topology result")?);
        Ok(())
    }

    fn into_result(self) -> ModifyOrchestratorTopologyResult {
        take_result(self.result, "ModifyOrchestratorTopologyCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_reads_the_result() {
        assert!(RemoveNodeFromOrchestratorTopologyOperation::new("db", "").is_err());
        assert!(AddNodeToOrchestratorTopologyOperation::new("a b", None).is_err());
        let mut command = AddNodeToOrchestratorTopologyOperation::new("db", Some("B"))
            .unwrap()
            .get_command(&DocumentConventions::default())
            .unwrap();
        command
            .set_response(
                Some(br#"{"Name":"db","OrchestratorTopology":{"Members":["A","B"]},"RaftCommandIndex":7}"#),
                false,
            )
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.orchestrator_topology.unwrap().members, ["A", "B"]);
        assert_eq!(result.raft_command_index, 7);
    }
}
