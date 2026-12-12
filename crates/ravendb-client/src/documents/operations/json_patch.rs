//! Port of `Raven.Client/Documents/Operations/JsonPatchOperation.cs`.

use super::{JsonPatchResult, Operation};
use crate::documents::DocumentStore;
use crate::documents::commands::batches::{JsonPatchDocument, JsonPatchOperationType};
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::{HttpCache, RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::url_encode;
use http::Method;
use serde::Serialize;
use serde_json::value::RawValue;

/// Applies an RFC 6902 JSON patch to one document.
///
/// ```no_run
/// # async fn example(store: &ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::commands::batches::JsonPatchDocument;
/// use ravendb_client::documents::operations::JsonPatchOperation;
///
/// let patch = JsonPatchDocument::new().add("/Name", &"Jane")?.remove("/Nickname");
/// let result = store.operations().send(JsonPatchOperation::new("users/1", patch)).await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct JsonPatchOperation {
    id: String,
    json_patch_document: JsonPatchDocument,
}

impl JsonPatchOperation {
    /// Port of `JsonPatchOperation(id, jsonPatchDocument)`.
    pub fn new(id: impl Into<String>, json_patch_document: JsonPatchDocument) -> Self {
        Self {
            id: id.into(),
            json_patch_document,
        }
    }

    /// Port of `Id`.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Port of `JsonPatchDocument`.
    pub fn json_patch_document(&self) -> &JsonPatchDocument {
        &self.json_patch_document
    }
}

impl Operation for JsonPatchOperation {
    type Command = JsonPatchCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<JsonPatchCommand> {
        JsonPatchCommand::new(self.id.clone(), &self.json_patch_document)
    }
}

/// `PATCH /databases/{db}/json-patch?id=…` with `{"Operations":[…]}`: the command of
/// [`JsonPatchOperation`]. The result is `None` when the server sends no body.
#[derive(Debug, Clone)]
pub struct JsonPatchCommand {
    id: String,
    body: RequestBody,
    result: Option<JsonPatchResult>,
}

/// One operation as the ASP.NET Core type serializes with Newtonsoft:
/// `{"value":…,"path":…,"op":…,"from":…}`.
#[derive(Serialize)]
struct OperationJson<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<&'a RawValue>,
    path: &'a str,
    op: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Body<'a> {
    operations: Vec<OperationJson<'a>>,
}

impl JsonPatchCommand {
    /// A command applying `json_patch_document` to the document `id`.
    pub fn new(id: impl Into<String>, json_patch_document: &JsonPatchDocument) -> Result<Self> {
        let operations = json_patch_document
            .operations()
            .iter()
            .map(|operation| {
                let (op, has_value, has_from) = match operation.op() {
                    JsonPatchOperationType::Add => ("add", true, false),
                    JsonPatchOperationType::Remove => ("remove", false, false),
                    JsonPatchOperationType::Replace => ("replace", true, false),
                    JsonPatchOperationType::Move => ("move", false, true),
                    JsonPatchOperationType::Copy => ("copy", false, true),
                    JsonPatchOperationType::Test => ("test", true, false),
                };
                OperationJson {
                    value: operation.value().filter(|_| has_value),
                    path: operation.path(),
                    op,
                    from: operation.from().filter(|_| has_from),
                }
            })
            .collect();
        Ok(Self {
            id: id.into(),
            body: RequestBody::json(&Body { operations })?,
            result: None,
        })
    }
}

impl RavenCommand for JsonPatchCommand {
    type Result = Option<JsonPatchResult>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::new(
            Method::PATCH,
            format!(
                "{}/databases/{}/json-patch?id={}",
                node.url,
                node.database,
                url_encode(&self.id)
            ),
        )
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = response
            .map(|response| {
                serde_json::from_slice(response)
                    .map_err(|e| Error::deserialization("the JSON patch result", e))
            })
            .transpose()?;
        Ok(())
    }

    fn into_result(self) -> Option<JsonPatchResult> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::PatchStatus;

    #[test]
    fn reads_the_result() {
        let mut command = JsonPatchCommand::new("users/1", &JsonPatchDocument::new()).unwrap();
        command
            .set_response(
                Some(br#"{"Status":"Patched","ModifiedDocument":{"Name":"x"},"ChangeVector":"A:3-x","Collection":"Users","LastModified":"2024-01-02T03:04:05.0000000Z"}"#),
                false,
            )
            .unwrap();
        let result = command.into_result().unwrap();
        assert_eq!(result.status, PatchStatus::Patched);
        assert_eq!(result.modified_document.unwrap()["Name"], "x");
        let mut command = JsonPatchCommand::new("users/1", &JsonPatchDocument::new()).unwrap();
        command.set_response(None, false).unwrap();
        assert!(command.into_result().is_none());
    }
}
