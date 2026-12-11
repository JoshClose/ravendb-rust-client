//! Port of `Raven.Client/Http/ClusterRequestExecutor.cs`: the request executor for server
//! operations, which follows the cluster topology (`GET /cluster/topology`) instead of a
//! database group's.
//!
//! The cluster-specific behavior lives in `RequestExecutor` behind its kind: the topology
//! command (`UpdateTopologyAsync`), the `Cluster-Topology-Etag` header, no client
//! configuration (`UpdateClientConfigurationAsync`), the health check with
//! `GetTcpInfoCommand` (`PerformHealthCheck`), the cluster topology cache
//! (`TryLoadFromCacheAsync`) and the error message (`ThrowExceptions`).

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::Result;
use crate::http::request_executor::ExecutorKind;
use crate::http::{Certificate, RequestExecutor};
use std::ops::Deref;
use std::sync::Arc;

/// A [`RequestExecutor`] for the cluster rather than a database. Cheap to clone; derefs to
/// the executor.
#[derive(Debug, Clone)]
pub struct ClusterRequestExecutor {
    inner: Arc<RequestExecutor>,
}

impl ClusterRequestExecutor {
    /// Port of `Create`: learns the cluster topology from the first of `initial_urls` that
    /// answers.
    pub fn create<S: AsRef<str>>(
        initial_urls: &[S],
        certificate: Option<Certificate>,
        conventions: DocumentConventions,
    ) -> Result<Self> {
        Ok(Self {
            inner: RequestExecutor::create_cluster(initial_urls, certificate, conventions)?,
        })
    }

    /// Port of `CreateForSingleNode`: talks to `url` only.
    pub fn create_for_single_node(
        url: &str,
        certificate: Option<Certificate>,
        conventions: DocumentConventions,
    ) -> Result<Self> {
        Ok(Self {
            inner: RequestExecutor::single_node(
                ExecutorKind::Cluster,
                url,
                None,
                certificate,
                conventions,
            )?
            .into_arc(),
        })
    }

    /// The underlying executor.
    pub fn executor(&self) -> &Arc<RequestExecutor> {
        &self.inner
    }
}

impl Deref for ClusterRequestExecutor {
    type Target = RequestExecutor;

    fn deref(&self) -> &RequestExecutor {
        &self.inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cluster_executors_have_no_database() {
        let executor = ClusterRequestExecutor::create(
            &["http://localhost:1"],
            None,
            DocumentConventions::default(),
        )
        .unwrap();
        assert_eq!(executor.database_name(), None);
        let executor = ClusterRequestExecutor::create_for_single_node(
            "http://localhost:1/",
            None,
            DocumentConventions::default(),
        )
        .unwrap();
        let topology = executor.topology().unwrap();
        assert_eq!(topology.nodes[0].url, "http://localhost:1");
        assert_eq!(topology.nodes[0].database, "");
    }
}
