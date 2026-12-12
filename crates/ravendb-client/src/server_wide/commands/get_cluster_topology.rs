//! Port of `Raven.Client/ServerWide/Commands/GetClusterTopologyCommand.cs`.

use super::get_database_topology::{parse_topology_response, unexpected_topology_response};
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{
    ClusterTopologyResponse, HttpCache, RavenCommand, RavenRequest, RavenResponse,
    ResponseDisposeHandling, ServerNode,
};

/// `GET /cluster/topology`: the cluster's nodes, leader and connection status.
#[derive(Debug, Clone, Default)]
pub struct GetClusterTopologyCommand {
    debug_tag: Option<String>,
    result: Option<ClusterTopologyResponse>,
}

impl GetClusterTopologyCommand {
    /// A command without a debug tag.
    pub fn new() -> Self {
        Self::default()
    }

    /// A command whose URL carries `debug_tag` as its query string.
    pub fn with_debug_tag(debug_tag: impl Into<String>) -> Self {
        Self {
            debug_tag: Some(debug_tag.into()),
            result: None,
        }
    }
}

impl RavenCommand for GetClusterTopologyCommand {
    type Result = ClusterTopologyResponse;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/cluster/topology", node.url);
        if let Some(debug_tag) = &self.debug_tag {
            url.push('?');
            url.push_str(debug_tag);
        }
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        let result: ClusterTopologyResponse = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the cluster topology", e))?;
        self.result = Some(result);
        Ok(())
    }

    async fn process_response(
        &mut self,
        cache: &HttpCache,
        response: RavenResponse,
        url: &str,
    ) -> Result<ResponseDisposeHandling> {
        let change_vector = response.etag_header();
        let body = parse_topology_response(response, url).await?;
        if self.can_cache()
            && let Some(change_vector) = change_vector
        {
            cache.set(url, &change_vector, body.clone());
        }
        self.set_response(Some(&body), false)?;
        if self.result.as_ref().is_none_or(|r| r.topology.is_none()) {
            return Err(unexpected_topology_response(url, &body));
        }
        Ok(ResponseDisposeHandling::Automatic)
    }

    fn into_result(self) -> ClusterTopologyResponse {
        take_result(self.result, "GetClusterTopologyCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_url_like_csharp() {
        let node = ServerNode::new("http://a:8080", "");
        assert_eq!(
            GetClusterTopologyCommand::new()
                .create_request(&node)
                .unwrap()
                .url,
            "http://a:8080/cluster/topology"
        );
        assert_eq!(
            GetClusterTopologyCommand::with_debug_tag("first-topology-update")
                .create_request(&node)
                .unwrap()
                .url,
            "http://a:8080/cluster/topology?first-topology-update"
        );
    }
}
