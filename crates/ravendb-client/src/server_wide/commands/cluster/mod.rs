//! Port of `Raven.Client/ServerWide/Commands/Cluster`: `AddClusterNodeCommand.cs`,
//! `RemoveClusterNodeCommand.cs` (with `RemoveClusterNodeOperation`),
//! `PromoteClusterNodeCommand.cs` and `DemoteClusterNodeCommand.cs`.
//!
//! Internal in C# (the tests use them); public here, as in the Node.js and Java clients. Each
//! command is also a [`ServerOperation`]: send it with `store.maintenance().server()` (or run
//! it on a [`ClusterRequestExecutor`](crate::http::ClusterRequestExecutor)).

use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::Result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, ResponseType, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::dotnet_bool;
use crate::util::{RaftIdGenerator, escape_data_string};
use http::Method;

/// Adds a node to the cluster (C#'s internal `AddClusterNodeCommand`): `PUT
/// /admin/cluster/node?url=…&watcher=…&tag=…`.
#[derive(Debug, Clone)]
pub struct AddClusterNodeCommand {
    url: String,
    tag: Option<String>,
    watcher: bool,
    raft_unique_request_id: String,
}

impl AddClusterNodeCommand {
    /// Port of `AddClusterNodeCommand(url, tag, watcher)`: the node at `url` joins as a member
    /// (or as a watcher, which doesn't vote), with the given tag or one the leader picks.
    pub fn new(url: impl Into<String>, tag: Option<&str>, watcher: bool) -> Self {
        Self {
            url: url.into(),
            tag: tag.map(str::to_owned),
            watcher,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        }
    }
}

impl RavenCommand for AddClusterNodeCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/admin/cluster/node?url={}&watcher={}",
            node.url,
            escape_data_string(&self.url),
            dotnet_bool(self.watcher)
        );
        if let Some(tag) = self.tag.as_deref().filter(|t| !t.is_empty()) {
            url.push_str("&tag=");
            url.push_str(tag);
        }
        Ok(RavenRequest::put(url))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

impl ServerOperation for AddClusterNodeCommand {
    type Command = Self;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self> {
        Ok(Self {
            raft_unique_request_id: RaftIdGenerator::new_id(),
            ..self.clone()
        })
    }
}

/// A cluster command with no body and no result: `{method} {path}?nodeTag={tag}`.
macro_rules! node_tag_command {
    ($(#[$meta:meta])* $name:ident, $method:expr, $path:literal) => {
        $(#[$meta])*
        #[derive(Debug, Clone)]
        pub struct $name {
            node_tag: String,
            raft_unique_request_id: String,
        }

        impl $name {
            /// A command for the node with this tag.
            pub fn new(node_tag: impl Into<String>) -> Self {
                Self {
                    node_tag: node_tag.into(),
                    raft_unique_request_id: RaftIdGenerator::new_id(),
                }
            }
        }

        impl RavenCommand for $name {
            type Result = ();

            fn is_read_request(&self) -> bool {
                false
            }

            fn response_type(&self) -> ResponseType {
                ResponseType::Empty
            }

            fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
                Ok(RavenRequest::new(
                    $method,
                    format!(concat!("{}", $path, "?nodeTag={}"), node.url, self.node_tag),
                ))
            }

            fn into_result(self) {}

            fn raft_unique_request_id(&self) -> Option<&str> {
                Some(&self.raft_unique_request_id)
            }
        }

        impl ServerOperation for $name {
            type Command = Self;

            fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self> {
                Ok(Self::new(self.node_tag.clone()))
            }
        }
    };
}

node_tag_command! {
    /// Removes a node from the cluster (C#'s internal `RemoveClusterNodeCommand`): `DELETE
    /// /admin/cluster/node?nodeTag=…`.
    RemoveClusterNodeCommand, Method::DELETE, "/admin/cluster/node"
}

node_tag_command! {
    /// Promotes a watcher to a voting member (C#'s internal `PromoteClusterNodeCommand`):
    /// `POST /admin/cluster/promote?nodeTag=…`.
    PromoteClusterNodeCommand, Method::POST, "/admin/cluster/promote"
}

node_tag_command! {
    /// Demotes a member to a watcher (C#'s internal `DemoteClusterNodeCommand`): `POST
    /// /admin/cluster/demote?nodeTag=…`.
    DemoteClusterNodeCommand, Method::POST, "/admin/cluster/demote"
}

/// Removes a node from the cluster (C#'s internal `RemoveClusterNodeOperation`); send it with
/// `store.operations()`.
#[derive(Debug, Clone)]
pub struct RemoveClusterNodeOperation {
    node_tag: String,
}

impl RemoveClusterNodeOperation {
    /// Port of `RemoveClusterNodeOperation(node)`.
    pub fn new(node_tag: impl Into<String>) -> Self {
        Self {
            node_tag: node_tag.into(),
        }
    }
}

impl Operation for RemoveClusterNodeOperation {
    type Command = RemoveClusterNodeCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<RemoveClusterNodeCommand> {
        Ok(RemoveClusterNodeCommand::new(self.node_tag.clone()))
    }
}
