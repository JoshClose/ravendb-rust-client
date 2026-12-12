//! Port of `Raven.Client/ServerWide/Commands/GetDatabaseTopologyCommand.cs` and
//! `TopologyCommandHelper.cs`.

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{
    HttpCache, RavenCommand, RavenRequest, RavenResponse, ResponseDisposeHandling, ServerNode,
    Topology,
};
use crate::util::escape_data_string;
use std::time::Duration;
use uuid::Uuid;

/// Port of `TopologyCommandHelper.MaxTopologyResponseSize`.
const MAX_TOPOLOGY_RESPONSE_SIZE: usize = 1024 * 1024;

/// `GET /topology?name={database}`: the nodes of the node's database group.
#[derive(Debug, Clone)]
pub struct GetDatabaseTopologyCommand {
    debug_tag: Option<String>,
    application_identifier: Option<Uuid>,
    use_private_urls: bool,
    include_promotables: bool,
    timeout: Duration,
    result: Option<Topology>,
}

impl Default for GetDatabaseTopologyCommand {
    fn default() -> Self {
        Self {
            debug_tag: None,
            application_identifier: None,
            use_private_urls: false,
            include_promotables: false,
            timeout: Duration::from_secs(15),
            result: None,
        }
    }
}

impl GetDatabaseTopologyCommand {
    /// A command without a debug tag.
    pub fn new() -> Self {
        Self::default()
    }

    /// A command whose URL carries `debug_tag` (shows up in the server's request logs).
    pub fn with_debug_tag(debug_tag: impl Into<String>) -> Self {
        Self {
            debug_tag: Some(debug_tag.into()),
            ..Self::default()
        }
    }

    /// Sends `applicationIdentifier` so the server can count client instances.
    pub fn application_identifier(mut self, application_identifier: Option<Uuid>) -> Self {
        self.application_identifier = application_identifier;
        self
    }

    pub(crate) fn private_urls(
        mut self,
        use_private_urls: bool,
        include_promotables: bool,
    ) -> Self {
        self.use_private_urls = use_private_urls;
        self.include_promotables = include_promotables;
        self
    }

    /// Overrides the 15-second timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl RavenCommand for GetDatabaseTopologyCommand {
    type Result = Topology;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/topology?name={}", node.url, node.database);
        if let Some(debug_tag) = &self.debug_tag {
            url.push('&');
            url.push_str(debug_tag);
        }
        if let Some(id) = self.application_identifier {
            url.push_str(&format!("&applicationIdentifier={id}"));
        }
        if self.use_private_urls {
            url.push_str("&private=true");
        }
        if self.include_promotables {
            url.push_str("&includePromotables=true");
        }
        if node.url.to_ascii_lowercase().contains(".fiddler") {
            // Keep the '.fiddler' host so requests stay tracked.
            url.push_str("&localUrl=");
            url.push_str(&escape_data_string(&node.url));
        }
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        let topology: Topology = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the database topology", e))?;
        self.result = Some(topology);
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
        let has_nodes = serde_json::from_slice::<serde_json::Value>(&body)
            .ok()
            .is_some_and(|json| json.get("Nodes").is_some_and(|n| n.is_array()));
        if !has_nodes {
            return Err(unexpected_topology_response(url, &body));
        }
        self.set_response(Some(&body), false)?;
        Ok(ResponseDisposeHandling::Automatic)
    }

    fn into_result(self) -> Topology {
        take_result(self.result, "GetDatabaseTopologyCommand")
    }

    fn timeout(&self) -> Option<Duration> {
        Some(self.timeout)
    }

    fn can_cache_aggressively(&self) -> bool {
        false
    }
}

/// Port of `TopologyCommandHelper.ParseTopologyResponseAsync`: reads the body and checks it
/// is JSON no bigger than 1 MB.
pub(crate) async fn parse_topology_response(
    response: RavenResponse,
    url: &str,
) -> Result<bytes::Bytes> {
    let body = response.bytes().await?;
    if body.len() > MAX_TOPOLOGY_RESPONSE_SIZE
        || serde_json::from_slice::<serde::de::IgnoredAny>(&body).is_err()
    {
        let window = &body[..body.len().min(4096)];
        let mut text = String::from_utf8_lossy(window).into_owned();
        if body.len() > window.len() {
            text.push_str("... (truncated)");
        }
        return Err(Error::invalid_operation(format!(
            "Failed to parse the topology response from '{url}'. This may indicate that the URL does not point to a RavenDB server. Response: {text}"
        )));
    }
    Ok(body)
}

/// Port of `TopologyCommandHelper.ThrowUnexpectedTopologyResponse`.
pub(crate) fn unexpected_topology_response(url: &str, body: &[u8]) -> Error {
    Error::invalid_operation(format!(
        "Received an unexpected topology response from '{url}'. This may indicate that the URL does not point to a RavenDB server. Response: {}",
        String::from_utf8_lossy(body)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::{HeaderMap, StatusCode};

    #[test]
    fn builds_the_url_like_csharp() {
        let node = ServerNode::new("http://127.0.0.1:8080", "Northwind");
        let id = Uuid::parse_str("8f8b9f4e-2a4b-4f5d-9d43-1c1f2a6b7c8d").unwrap();
        let command = GetDatabaseTopologyCommand::with_debug_tag("first-topology-update")
            .application_identifier(Some(id))
            .private_urls(true, true);
        let request = command.create_request(&node).unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/topology?name=Northwind&first-topology-update&applicationIdentifier=8f8b9f4e-2a4b-4f5d-9d43-1c1f2a6b7c8d&private=true&includePromotables=true"
        );
        assert_eq!(command.timeout(), Some(Duration::from_secs(15)));
        assert!(!command.can_cache_aggressively());
    }

    #[tokio::test]
    async fn parses_and_validates_responses() {
        let cache = HttpCache::new(1 << 20);
        let body = r#"{"Nodes":[{"Url":"http://a","ClusterTag":"A","ServerRole":"Member","Database":"db"}],"Etag":4}"#;
        let mut headers = HeaderMap::new();
        headers.insert("ETag", "\"4\"".parse().unwrap());
        let response = RavenResponse::from_bytes("u", StatusCode::OK, headers, body);
        let mut command = GetDatabaseTopologyCommand::new();
        command
            .process_response(&cache, response, "u")
            .await
            .unwrap();
        assert_eq!(cache.get("u").change_vector(), Some("4"));
        let topology = command.into_result();
        assert_eq!(topology.etag, 4);
        assert_eq!(topology.nodes[0].cluster_tag.as_deref(), Some("A"));

        let response = RavenResponse::from_bytes("u", StatusCode::OK, HeaderMap::new(), "{}");
        let error = GetDatabaseTopologyCommand::new()
            .process_response(&cache, response, "http://x/topology")
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("Received an unexpected topology response from 'http://x/topology'.")
        );

        let response =
            RavenResponse::from_bytes("u", StatusCode::OK, HeaderMap::new(), "<html></html>");
        let error = GetDatabaseTopologyCommand::new()
            .process_response(&cache, response, "http://x/topology")
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("Failed to parse the topology response")
        );
    }
}
