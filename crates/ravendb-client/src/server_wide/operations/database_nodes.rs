//! Port of `Raven.Client/ServerWide/Operations/AddDatabaseNodeOperation.cs`,
//! `PromoteDatabaseNodeOperation.cs` and `ReorderDatabaseMembersOperation.cs`: the nodes of a
//! database group.

use super::{DatabasePutResult, ServerOperation};
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::sharding::shard_helper;
use crate::server_wide::support::parse;
use crate::util::{RaftIdGenerator, ResourceNameValidator};
use serde::Serialize;

/// Adds a node to a database group (C#'s `AddDatabaseNodeOperation`); without a node the
/// server picks one.
#[derive(Debug, Clone)]
pub struct AddDatabaseNodeOperation {
    database_name: String,
    node: Option<String>,
}

impl AddDatabaseNodeOperation {
    /// Port of `AddDatabaseNodeOperation(databaseName, node)`.
    pub fn new(database_name: impl Into<String>, node: Option<&str>) -> Result<Self> {
        let database_name = database_name.into();
        ResourceNameValidator::assert_valid_database_name(&database_name)?;
        Ok(Self {
            database_name,
            node: node.map(str::to_owned),
        })
    }

    /// Port of `AddDatabaseNodeOperation(databaseName, shardNumber, node)`: adds the node to
    /// one shard.
    pub fn for_shard(database_name: &str, shard_number: i32, node: Option<&str>) -> Result<Self> {
        ResourceNameValidator::assert_valid_database_name(database_name)?;
        Ok(Self {
            database_name: shard_helper::to_shard_name(database_name, shard_number)?,
            node: node.map(str::to_owned),
        })
    }
}

impl ServerOperation for AddDatabaseNodeOperation {
    type Command = AddDatabaseNodeCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<AddDatabaseNodeCommand> {
        Ok(AddDatabaseNodeCommand {
            database_name: self.database_name.clone(),
            node: self.node.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `PUT /admin/databases/node?name=…&node=…` (C#'s private `AddDatabaseNodeCommand`).
#[derive(Debug, Clone)]
pub struct AddDatabaseNodeCommand {
    database_name: String,
    node: Option<String>,
    raft_unique_request_id: String,
    result: Option<DatabasePutResult>,
}

impl RavenCommand for AddDatabaseNodeCommand {
    type Result = DatabasePutResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/admin/databases/node?name={}",
            node.url, self.database_name
        );
        if let Some(tag) = self.node.as_deref().filter(|n| !n.is_empty()) {
            url.push_str(&format!("&node={tag}"));
        }
        Ok(RavenRequest::put(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the database put result")?);
        Ok(())
    }

    fn into_result(self) -> DatabasePutResult {
        take_result(self.result, "AddDatabaseNodeCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Promotes a promotable node of a database group to a member (C#'s
/// `PromoteDatabaseNodeOperation`).
#[derive(Debug, Clone)]
pub struct PromoteDatabaseNodeOperation {
    database_name: String,
    node: String,
}

impl PromoteDatabaseNodeOperation {
    /// Port of `PromoteDatabaseNodeOperation(databaseName, node)`. Fails if the name isn't
    /// valid or the node is empty.
    pub fn new(database_name: impl Into<String>, node: impl Into<String>) -> Result<Self> {
        let database_name = database_name.into();
        ResourceNameValidator::assert_valid_database_name(&database_name)?;
        Self::checked(database_name, node.into())
    }

    /// Port of `PromoteDatabaseNodeOperation(databaseName, shardNumber, node)`.
    pub fn for_shard(
        database_name: &str,
        shard_number: i32,
        node: impl Into<String>,
    ) -> Result<Self> {
        ResourceNameValidator::assert_valid_database_name(database_name)?;
        Self::checked(
            shard_helper::to_shard_name(database_name, shard_number)?,
            node.into(),
        )
    }

    fn checked(database_name: String, node: String) -> Result<Self> {
        // C# checks this when it creates the command.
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

impl ServerOperation for PromoteDatabaseNodeOperation {
    type Command = PromoteDatabaseNodeCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<PromoteDatabaseNodeCommand> {
        Ok(PromoteDatabaseNodeCommand {
            database_name: self.database_name.clone(),
            node: self.node.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /admin/databases/promote?name=…&node=…` (C#'s private
/// `PromoteDatabaseNodeCommand`).
#[derive(Debug, Clone)]
pub struct PromoteDatabaseNodeCommand {
    database_name: String,
    node: String,
    raft_unique_request_id: String,
    result: Option<DatabasePutResult>,
}

impl RavenCommand for PromoteDatabaseNodeCommand {
    type Result = DatabasePutResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/admin/databases/promote?name={}&node={}",
            node.url, self.database_name, self.node
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the database put result")?);
        Ok(())
    }

    fn into_result(self) -> DatabasePutResult {
        take_result(self.result, "PromoteDatabaseNodeCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `ReorderDatabaseMembersOperation.Parameters`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ReorderDatabaseMembersParameters {
    /// Port of `MembersOrder`: every member's tag, in the new order.
    pub members_order: Vec<String>,
    /// Port of `Fixed`: keep this order (otherwise the cluster may change it later).
    pub fixed: bool,
}

/// Changes the order of the members of a database group (C#'s
/// `ReorderDatabaseMembersOperation`).
#[derive(Debug, Clone)]
pub struct ReorderDatabaseMembersOperation {
    database_name: String,
    parameters: ReorderDatabaseMembersParameters,
}

impl ReorderDatabaseMembersOperation {
    /// Port of `ReorderDatabaseMembersOperation(database, order)`. Fails if `order` is empty.
    pub fn new<I, S>(database_name: impl Into<String>, order: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::with_fixed(database_name, order, false)
    }

    /// Port of `ReorderDatabaseMembersOperation(database, order, fixedTopology)`.
    pub fn with_fixed<I, S>(database_name: impl Into<String>, order: I, fixed: bool) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let members_order: Vec<String> = order.into_iter().map(Into::into).collect();
        if members_order.is_empty() {
            return Err(Error::invalid_argument("Order list must contain values"));
        }
        let database_name = database_name.into();
        if database_name.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'databaseName')",
            ));
        }
        Ok(Self {
            database_name,
            parameters: ReorderDatabaseMembersParameters {
                members_order,
                fixed,
            },
        })
    }
}

impl ServerOperation for ReorderDatabaseMembersOperation {
    type Command = ReorderDatabaseMembersCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ReorderDatabaseMembersCommand> {
        Ok(ReorderDatabaseMembersCommand {
            database_name: self.database_name.clone(),
            body: RequestBody::json(&self.parameters)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `POST /admin/databases/reorder?name=…` (C#'s private `ReorderDatabaseMembersCommand`).
#[derive(Debug, Clone)]
pub struct ReorderDatabaseMembersCommand {
    database_name: String,
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for ReorderDatabaseMembersCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/admin/databases/reorder?name={}",
            node.url, self.database_name
        ))
        .with_body(self.body.clone()))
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
    fn validates_the_arguments() {
        assert!(AddDatabaseNodeOperation::new("a/b", None).is_err());
        assert!(AddDatabaseNodeOperation::for_shard("db$1", 1, None).is_err());
        assert!(PromoteDatabaseNodeOperation::new("db", "").is_err());
        let error = ReorderDatabaseMembersOperation::new("db", Vec::<String>::new()).unwrap_err();
        assert!(error.to_string().contains("Order list must contain values"));
    }

    #[test]
    fn reads_the_results() {
        let conventions = DocumentConventions::default();
        let mut command = PromoteDatabaseNodeOperation::new("db", "B")
            .unwrap()
            .get_command(&conventions)
            .unwrap();
        assert!(command.set_response(None, false).is_err());
        command
            .set_response(
                Some(br#"{"RaftCommandIndex":5,"Name":"db","Topology":{"Members":["A","B"]},"NodesAddedTo":null}"#),
                false,
            )
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.raft_command_index, 5);
        assert!(result.nodes_added_to.is_empty());
    }
}
