//! Port of `Raven.Client.Http`: commands, the request executor, nodes and topology, the
//! HTTP cache and their settings (ADR-0007).
//!
//! Owned by the request-executor work (agent a), except `raven_command.rs`, `request.rs` and
//! `response.rs`, whose shapes are fixed by ADR-0007.
//!
//! | C# | Rust |
//! |---|---|
//! | `RavenCommand<T>`, `RavenCommandResponseType`, `ResponseDisposeHandling` | [`RavenCommand`], [`ResponseType`], [`ResponseDisposeHandling`] |
//! | `HttpRequestMessage` / `HttpResponseMessage` | [`RavenRequest`] / [`RavenResponse`] |
//! | `StreamContent`, `AttachmentStreamContent` (request bodies) | [`RequestBody`], [`StreamBody`] |
//! | `RequestExecutor`, `UpdateTopologyParameters` | [`RequestExecutor`], [`UpdateTopologyParameters`] |
//! | `ClusterRequestExecutor` | [`ClusterRequestExecutor`] |
//! | `ServerNode`, `ServerNode.Role` | [`ServerNode`], [`ServerNodeRole`] |
//! | `Topology`, `ClusterTopology`, `ClusterTopologyResponse`, `NodeStatus` | [`Topology`], [`ClusterTopology`], [`ClusterTopologyResponse`], [`NodeStatus`] |
//! | `NodeSelector` | [`NodeSelector`] |
//! | `HttpCache`, `HttpCache.ReleaseCacheItem` | [`HttpCache`], [`ReleaseCacheItem`] |
//! | `ReadBalanceBehavior`, `LoadBalanceBehavior` | [`ReadBalanceBehavior`], [`LoadBalanceBehavior`] |
//! | `AggressiveCacheMode`, `AggressiveCacheOptions` | [`AggressiveCacheMode`], [`AggressiveCacheOptions`] |
//! | `HttpCompressionAlgorithm` | [`HttpCompressionAlgorithm`] |
//! | `X509Certificate2` (client certificate) | [`Certificate`] |
//! | `BeforeRequestEventArgs`, `SucceedRequestEventArgs`, `FailedRequestEventArgs`, `TopologyUpdatedEventArgs` | [`BeforeRequestEventArgs`], [`SucceedRequestEventArgs`], [`FailedRequestEventArgs`], [`TopologyUpdatedEventArgs`] |
//! | `ClientConfigurationChanged` event arguments | [`ClientConfigurationChangedEventArgs`] |
//! | `DefaultRavenHttpClientFactory`, `HttpClientCacheKey` | crate-private (`http_client_factory`) |
//! | `DatabaseTopologyLocalCache`, `ClusterTopologyLocalCache` | crate-private (`topology_local_cache`) |

pub(crate) mod aggressive_cache;
pub(crate) mod certificate;
mod cluster_request_executor;
pub(crate) mod cluster_topology;
mod events;
mod executor_conventions;
mod http_cache;
mod http_client_factory;
mod http_compression_algorithm;
mod load_balance_behavior;
mod node_selector;
pub(crate) mod raven_command;
mod read_balance_behavior;
mod request;
pub(crate) mod request_executor;
pub(crate) mod response;
pub(crate) mod server_node;
pub(crate) mod topology;
mod topology_local_cache;

pub use aggressive_cache::{AggressiveCacheMode, AggressiveCacheOptions};
pub use certificate::Certificate;
pub use cluster_request_executor::ClusterRequestExecutor;
pub use cluster_topology::{ClusterTopology, ClusterTopologyResponse, NodeStatus};
pub use events::{
    BeforeRequestEventArgs, ClientConfigurationChangedEventArgs, EventHandle,
    FailedRequestEventArgs, SucceedRequestEventArgs, TopologyUpdatedEventArgs,
};
pub use http_cache::{HttpCache, HttpCacheItem, HttpCacheItemFlags, ReleaseCacheItem};
pub use http_compression_algorithm::HttpCompressionAlgorithm;
pub use load_balance_behavior::LoadBalanceBehavior;
pub use node_selector::NodeSelector;
pub use raven_command::{RavenCommand, ResponseDisposeHandling, ResponseType};
pub use read_balance_behavior::ReadBalanceBehavior;
pub(crate) use request::reader_stream;
pub use request::{RavenRequest, RequestBody, StreamBody};
pub use request_executor::{RequestExecutor, UpdateTopologyParameters};
pub use response::{RavenResponse, status_code_name};
pub use server_node::{ServerNode, ServerNodeRole};
pub use topology::Topology;
