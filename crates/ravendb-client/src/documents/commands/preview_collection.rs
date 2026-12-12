//! Port of `Raven.Client/Documents/Commands/PreviewCollectionCommand.cs` (internal in C#,
//! used by the Studio).

use super::get_collection_fields::parse_object;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;
use serde_json::Value;

/// `GET /databases/{db}/studio/collections/preview[?collection=…]`: a preview of the
/// documents of a collection (of all documents without one), as the server's JSON object
/// (`None` for no body).
#[derive(Debug, Clone, Default)]
pub struct PreviewCollectionCommand {
    collection: Option<String>,
    result: Option<Option<Value>>,
}

impl PreviewCollectionCommand {
    /// Port of `PreviewCollectionCommand(collection)`; an empty collection is the same as
    /// none.
    pub fn new(collection: Option<String>) -> Self {
        Self {
            collection,
            result: None,
        }
    }

    /// Port of `Collection`.
    pub fn collection(&self) -> Option<&str> {
        self.collection.as_deref()
    }
}

impl RavenCommand for PreviewCollectionCommand {
    type Result = Option<Value>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/studio/collections/preview",
            node.url, node.database
        );
        if let Some(collection) = self.collection.as_deref().filter(|c| !c.is_empty()) {
            url.push_str("?collection=");
            url.push_str(&escape_data_string(collection));
        }
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse_object(response, "the collection preview")?);
        Ok(())
    }

    fn into_result(self) -> Option<Value> {
        take_result(self.result, "PreviewCollectionCommand")
    }
}
