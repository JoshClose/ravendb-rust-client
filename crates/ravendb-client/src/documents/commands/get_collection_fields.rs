//! Port of `Raven.Client/Documents/Commands/GetCollectionFieldsCommand.cs` (internal in C#,
//! used by the Studio).

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;
use serde_json::Value;

/// `GET /databases/{db}/studio/collections/fields[?collection=…&prefix=…]`: the field names
/// (and their JSON types) of a collection's documents, optionally under a property path
/// prefix. The result is the server's JSON object (`None` for no body).
#[derive(Debug, Clone, Default)]
pub struct GetCollectionFieldsCommand {
    collection: Option<String>,
    prefix: Option<String>,
    result: Option<Option<Value>>,
}

impl GetCollectionFieldsCommand {
    /// Port of `GetCollectionFieldsCommand(collection, prefix)`; an empty collection or
    /// prefix is the same as none.
    pub fn new(collection: Option<String>, prefix: Option<String>) -> Self {
        Self {
            collection,
            prefix,
            result: None,
        }
    }

    /// Port of `Collection`.
    pub fn collection(&self) -> Option<&str> {
        self.collection.as_deref()
    }

    /// Port of `Prefix`.
    pub fn prefix(&self) -> Option<&str> {
        self.prefix.as_deref()
    }
}

impl RavenCommand for GetCollectionFieldsCommand {
    type Result = Option<Value>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/studio/collections/fields",
            node.url, node.database
        );
        let collection = self.collection.as_deref().filter(|c| !c.is_empty());
        let prefix = self.prefix.as_deref().filter(|p| !p.is_empty());
        match (collection, prefix) {
            (Some(collection), Some(prefix)) => {
                url.push_str(&format!(
                    "?collection={}&prefix={}",
                    escape_data_string(collection),
                    escape_data_string(prefix)
                ));
            }
            (Some(collection), None) => {
                url.push_str(&format!("?collection={}", escape_data_string(collection)));
            }
            (None, Some(prefix)) => {
                url.push_str(&format!("?prefix={}", escape_data_string(prefix)));
            }
            (None, None) => {}
        }
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse_object(response, "the collection fields")?);
        Ok(())
    }

    fn into_result(self) -> Option<Value> {
        take_result(self.result, "GetCollectionFieldsCommand")
    }
}

/// The response as a JSON value; `None` for no body.
pub(crate) fn parse_object(response: Option<&[u8]>, what: &str) -> Result<Option<Value>> {
    response
        .map(|response| {
            serde_json::from_slice(response).map_err(|e| Error::deserialization(what, e))
        })
        .transpose()
}
