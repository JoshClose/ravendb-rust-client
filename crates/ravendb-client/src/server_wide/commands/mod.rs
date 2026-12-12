//! Port of `Raven.Client.ServerWide.Commands`: the topology commands the request executor
//! uses (owned by the request-executor work, agent a).

pub mod cluster;
mod get_cluster_topology;
mod get_database_topology;
mod get_node_info;
mod get_raw_stream_result;
mod get_tcp_info;
mod is_database_loaded;
mod put_secret_key;
mod wait_for_raft_index;

pub use get_cluster_topology::GetClusterTopologyCommand;
pub use get_database_topology::GetDatabaseTopologyCommand;
pub use get_node_info::{GetNodeInfoCommand, NodeInfo};
pub use get_raw_stream_result::GetRawStreamResultCommand;
pub use get_tcp_info::{GetTcpInfoCommand, TcpConnectionInfo};
pub use is_database_loaded::{IsDatabaseLoadedCommand, IsDatabaseLoadedResult};
pub use put_secret_key::PutSecretKeyCommand;
pub use wait_for_raft_index::WaitForRaftIndexCommand;
