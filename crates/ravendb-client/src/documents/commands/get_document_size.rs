//! Port of `Raven.Client/Documents/Commands/GetDocumentSizeCommand.cs`,
//! `DocumentSizeDetails.cs` and `SizeDetails.cs` (internal in C#).

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;
use serde::Deserialize;

/// `GET /databases/{db}/docs/size?id=…`: the storage size of a document (`None` if it
/// doesn't exist).
#[derive(Debug, Clone)]
pub struct GetDocumentSizeCommand {
    id: String,
    result: Option<Option<DocumentSizeDetails>>,
}

impl GetDocumentSizeCommand {
    /// Port of `GetDocumentSizeCommand(id)`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            result: None,
        }
    }
}

/// Port of `DocumentSizeDetails` (with `SizeDetails`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DocumentSizeDetails {
    /// Port of `DocId`.
    #[serde(default)]
    pub doc_id: Option<String>,
    /// Port of `SizeDetails.ActualSize`: the size of the document's data, in bytes.
    #[serde(default)]
    pub actual_size: i32,
    /// Port of `SizeDetails.HumaneActualSize`.
    #[serde(default)]
    pub humane_actual_size: Option<String>,
    /// Port of `SizeDetails.AllocatedSize`: the space allocated for it, in bytes.
    #[serde(default)]
    pub allocated_size: i32,
    /// Port of `SizeDetails.HumaneAllocatedSize`.
    #[serde(default)]
    pub humane_allocated_size: Option<String>,
    /// Port of `SizeDetails.IsCompressed`.
    #[serde(default)]
    pub is_compressed: bool,
}

impl RavenCommand for GetDocumentSizeCommand {
    type Result = Option<DocumentSizeDetails>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/docs/size?id={}",
            node.url,
            node.database,
            escape_data_string(&self.id)
        )))
    }

    // C# throws on a missing response, including the 404 of a missing document; that is a
    // `None` here.
    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(
            response
                .map(|response| {
                    serde_json::from_slice(response)
                        .map_err(|e| Error::deserialization("the document size", e))
                })
                .transpose()?,
        );
        Ok(())
    }

    fn into_result(self) -> Option<DocumentSizeDetails> {
        take_result(self.result, "GetDocumentSizeCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_size() {
        let mut command = GetDocumentSizeCommand::new("users/1");
        command
            .set_response(
                Some(br#"{"DocId":"users/1","ActualSize":42,"HumaneActualSize":"42 Bytes","AllocatedSize":128,"HumaneAllocatedSize":"128 Bytes","IsCompressed":false}"#),
                false,
            )
            .unwrap();
        let size = command.into_result().unwrap();
        assert_eq!(size.actual_size, 42);
        assert_eq!(size.allocated_size, 128);
        let mut missing = GetDocumentSizeCommand::new("users/2");
        missing.set_response(None, false).unwrap();
        assert!(missing.into_result().is_none());
    }
}
