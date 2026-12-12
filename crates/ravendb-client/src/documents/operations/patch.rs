//! Port of `Raven.Client/Documents/Operations/PatchOperation.cs` and `PatchResult.cs`
//! (`PatchStatus`, `PatchResultBase`, `PatchResult`, `JsonPatchResult`).

use super::{Operation, PatchRequest};
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::{HttpCache, RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::escape_data_string;
use chrono::{DateTime, Utc};
use http::Method;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;

/// Port of `PatchStatus`: what a patch did.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum PatchStatus {
    /// `DocumentDoesNotExist`: there is no such document (and no `patch_if_missing`).
    DocumentDoesNotExist,
    /// `Created`: the document was missing and `patch_if_missing` created it.
    Created,
    /// `Patched`: the document was changed.
    Patched,
    /// `Skipped`: the change vector didn't match and
    /// `skip_patch_if_change_vector_mismatch` was set. The server answers a skipped patch
    /// with `304 Not Modified`, so [`OperationExecutor::send_patch`] reports it as
    /// [`NotModified`](Self::NotModified), as C# does.
    ///
    /// [`OperationExecutor::send_patch`]: super::OperationExecutor::send_patch
    Skipped,
    /// `NotModified`: the script ran but didn't change the document.
    NotModified,
    /// A status this client version doesn't know.
    Unknown(String),
}

impl PatchStatus {
    /// The wire name.
    pub fn as_str(&self) -> &str {
        match self {
            PatchStatus::DocumentDoesNotExist => "DocumentDoesNotExist",
            PatchStatus::Created => "Created",
            PatchStatus::Patched => "Patched",
            PatchStatus::Skipped => "Skipped",
            PatchStatus::NotModified => "NotModified",
            PatchStatus::Unknown(value) => value,
        }
    }
}

impl From<String> for PatchStatus {
    fn from(value: String) -> Self {
        match value.as_str() {
            "DocumentDoesNotExist" => PatchStatus::DocumentDoesNotExist,
            "Created" => PatchStatus::Created,
            "Patched" => PatchStatus::Patched,
            "Skipped" => PatchStatus::Skipped,
            "NotModified" => PatchStatus::NotModified,
            _ => PatchStatus::Unknown(value),
        }
    }
}

impl From<PatchStatus> for String {
    fn from(value: PatchStatus) -> Self {
        value.as_str().to_owned()
    }
}

impl fmt::Display for PatchStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Port of `PatchResult` (with `PatchResultBase`): the outcome of a [`PatchOperation`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PatchResult {
    /// Port of `Status`.
    pub status: PatchStatus,
    /// Port of `ModifiedDocument`: the document after the patch.
    #[serde(default)]
    pub modified_document: Option<Value>,
    /// Port of `OriginalDocument`: the document before the patch, sent in debug mode.
    #[serde(default)]
    pub original_document: Option<Value>,
    /// Port of `Debug`: the script's debug output (`output(…)` calls and actions), sent in
    /// debug mode.
    #[serde(default)]
    pub debug: Option<Value>,
    /// Port of `LastModified`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_modified: Option<DateTime<Utc>>,
    /// Port of `ChangeVector`.
    #[serde(default)]
    pub change_vector: Option<String>,
    /// Port of `Collection`.
    #[serde(default)]
    pub collection: Option<String>,
}

/// Port of `JsonPatchResult` (`PatchResultBase`): the outcome of a
/// [`JsonPatchOperation`](super::JsonPatchOperation).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct JsonPatchResult {
    /// Port of `Status`.
    pub status: PatchStatus,
    /// Port of `ModifiedDocument`: the document after the patch.
    #[serde(default)]
    pub modified_document: Option<Value>,
    /// Port of `LastModified`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_modified: Option<DateTime<Utc>>,
    /// Port of `ChangeVector`.
    #[serde(default)]
    pub change_vector: Option<String>,
    /// Port of `Collection`.
    #[serde(default)]
    pub collection: Option<String>,
}

/// Port of `PatchOperation.Result<TEntity>`: the status of a patch and the patched
/// document, returned by
/// [`OperationExecutor::send_patch_for`](super::OperationExecutor::send_patch_for).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PatchOperationResult<T> {
    /// Port of `Status`.
    pub status: PatchStatus,
    /// Port of `Document`: the document after the patch; `None` when nothing was patched.
    pub document: Option<T>,
}

/// Runs a JavaScript patch on one document, optionally only if its change vector matches,
/// and with a second script to run when the document is missing.
///
/// [`OperationExecutor::send`](super::OperationExecutor::send) returns the full
/// [`PatchResult`] (`None` when the document doesn't exist or the patch changed nothing);
/// [`send_patch`](super::OperationExecutor::send_patch) returns the [`PatchStatus`] and
/// [`send_patch_for`](super::OperationExecutor::send_patch_for) the status and the
/// patched document.
///
/// ```no_run
/// # async fn example(store: &ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::{PatchOperation, PatchRequest, PatchStatus};
///
/// let patch = PatchRequest::new("this.Name = args.name;").with_value("name", "Jane");
/// let status = store
///     .operations()
///     .send_patch(PatchOperation::new("users/1", patch)?)
///     .await?;
/// assert_eq!(status, PatchStatus::Patched);
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct PatchOperation {
    id: String,
    change_vector: Option<String>,
    patch: PatchRequest,
    patch_if_missing: Option<PatchRequest>,
    skip_patch_if_change_vector_mismatch: bool,
    return_debug_information: bool,
    test: bool,
}

impl PatchOperation {
    /// Port of `PatchOperation(id, changeVector, patch)` without a change vector: fails if
    /// the script is blank.
    pub fn new(id: impl Into<String>, patch: PatchRequest) -> Result<Self> {
        validate_script(&patch, "Script")?;
        Ok(Self {
            id: id.into(),
            change_vector: None,
            patch,
            patch_if_missing: None,
            skip_patch_if_change_vector_mismatch: false,
            return_debug_information: false,
            test: false,
        })
    }

    /// Port of `changeVector`: patch only if the document's change vector is this one
    /// (otherwise the server fails with a concurrency error, or skips the patch with
    /// [`skip_patch_if_change_vector_mismatch`](Self::skip_patch_if_change_vector_mismatch)).
    pub fn change_vector(mut self, change_vector: impl Into<String>) -> Self {
        self.change_vector = Some(change_vector.into());
        self
    }

    /// Port of `patchIfMissing`: the script that creates the document when it doesn't
    /// exist. Its script must not be blank (checked when the command is built).
    pub fn patch_if_missing(mut self, patch_if_missing: PatchRequest) -> Self {
        self.patch_if_missing = Some(patch_if_missing);
        self
    }

    /// Port of `skipPatchIfChangeVectorMismatch`: skip the patch (status
    /// [`PatchStatus::Skipped`]) instead of failing when the change vector doesn't match.
    pub fn skip_patch_if_change_vector_mismatch(mut self, skip: bool) -> Self {
        self.skip_patch_if_change_vector_mismatch = skip;
        self
    }

    /// Port of `returnDebugInformation` (the `GetCommand` overload): the result includes the
    /// original document and the script's debug output.
    pub fn return_debug_information(mut self, value: bool) -> Self {
        self.return_debug_information = value;
        self
    }

    /// Port of `test` (the `GetCommand` overload): run the patch without saving the change.
    pub fn test(mut self, value: bool) -> Self {
        self.test = value;
        self
    }
}

/// Port of the `ArgumentNullException(nameof(patch.Script))` checks.
fn validate_script(patch: &PatchRequest, name: &str) -> Result<()> {
    if patch.script.trim().is_empty() {
        return Err(Error::invalid_argument(format!(
            "Value cannot be null. (Parameter '{name}')"
        )));
    }
    Ok(())
}

impl Operation for PatchOperation {
    type Command = PatchCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<PatchCommand> {
        PatchCommand::new(self)
    }
}

/// `PATCH /databases/{db}/docs?id=…` with `{"Patch":…,"PatchIfMissing":…}`: the command of
/// [`PatchOperation`].
#[derive(Debug, Clone)]
pub struct PatchCommand {
    id: String,
    change_vector: Option<String>,
    body: RequestBody,
    skip_patch_if_change_vector_mismatch: bool,
    return_debug_information: bool,
    test: bool,
    outcome: Option<PatchOutcome>,
}

/// What the response said.
#[derive(Debug, Clone)]
enum PatchOutcome {
    Result(PatchResult),
    /// `304 Not Modified`: the script changed nothing.
    NotModified,
    /// `404 Not Found` (or no body): the document doesn't exist.
    NotFound,
}

impl PatchCommand {
    /// The command of `operation`; fails if a script is blank.
    pub fn new(operation: &PatchOperation) -> Result<Self> {
        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct Body<'a> {
            patch: &'a PatchRequest,
            patch_if_missing: Option<&'a PatchRequest>,
        }
        validate_script(&operation.patch, "Script")?;
        if let Some(patch_if_missing) = &operation.patch_if_missing {
            validate_script(patch_if_missing, "Script")?;
        }
        Ok(Self {
            id: operation.id.clone(),
            change_vector: operation.change_vector.clone(),
            body: RequestBody::json(&Body {
                patch: &operation.patch,
                patch_if_missing: operation.patch_if_missing.as_ref(),
            })?,
            skip_patch_if_change_vector_mismatch: operation.skip_patch_if_change_vector_mismatch,
            return_debug_information: operation.return_debug_information,
            test: operation.test,
            outcome: None,
        })
    }

    /// The status of the executed patch, as `OperationExecutor.Patching` reads it from the
    /// response: [`PatchStatus::NotModified`] for `304`, [`PatchStatus::DocumentDoesNotExist`]
    /// for `404`, otherwise the result's status. `None` before the command ran.
    pub fn status(&self) -> Option<PatchStatus> {
        match self.outcome.as_ref()? {
            PatchOutcome::Result(result) => Some(result.status.clone()),
            PatchOutcome::NotModified => Some(PatchStatus::NotModified),
            PatchOutcome::NotFound => Some(PatchStatus::DocumentDoesNotExist),
        }
    }
}

impl RavenCommand for PatchCommand {
    type Result = Option<PatchResult>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/docs?id={}",
            node.url,
            node.database,
            escape_data_string(&self.id)
        );
        if self.skip_patch_if_change_vector_mismatch {
            url.push_str("&skipPatchIfChangeVectorMismatch=true");
        }
        if self.return_debug_information {
            url.push_str("&debug=true");
        }
        if self.test {
            url.push_str("&test=true");
        }
        let mut request = RavenRequest::new(Method::PATCH, url).with_body(self.body.clone());
        request.add_change_vector_if_not_null(self.change_vector.as_deref())?;
        Ok(request)
    }

    fn set_response(&mut self, response: Option<&[u8]>, from_cache: bool) -> Result<()> {
        self.outcome = Some(match response {
            Some(response) => PatchOutcome::Result(
                serde_json::from_slice(response)
                    .map_err(|e| Error::deserialization("the patch result", e))?,
            ),
            // The patch isn't a read request, so nothing is cached: the executor reports a
            // 304 as a cached response without a body.
            None if from_cache => PatchOutcome::NotModified,
            None => PatchOutcome::NotFound,
        });
        Ok(())
    }

    fn into_result(self) -> Option<PatchResult> {
        match self.outcome {
            Some(PatchOutcome::Result(result)) => Some(result),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command() -> PatchCommand {
        PatchCommand::new(&PatchOperation::new("users/1", PatchRequest::new("this.X = 1")).unwrap())
            .unwrap()
    }

    #[test]
    fn validates_scripts_like_csharp() {
        match PatchOperation::new("users/1", PatchRequest::new(" ")) {
            Err(Error::InvalidArgument { message }) => {
                assert_eq!(message, "Value cannot be null. (Parameter 'Script')")
            }
            other => panic!("{other:?}"),
        }
        let operation = PatchOperation::new("users/1", PatchRequest::new("this.X = 1"))
            .unwrap()
            .patch_if_missing(PatchRequest::new(""));
        assert!(PatchCommand::new(&operation).is_err());
    }

    #[test]
    fn reads_the_status_like_the_csharp_executor() {
        let mut patched = command();
        assert_eq!(patched.status(), None);
        patched
            .set_response(
                Some(br#"{"Status":"Patched","ModifiedDocument":{"X":1,"@metadata":{"@collection":"Users"}},"OriginalDocument":null,"Debug":null,"LastModified":"2024-01-02T03:04:05.1234567Z","ChangeVector":"A:2-x","Collection":"Users"}"#),
                false,
            )
            .unwrap();
        assert_eq!(patched.status(), Some(PatchStatus::Patched));
        let result = patched.into_result().unwrap();
        assert_eq!(result.modified_document.unwrap()["X"], 1);
        assert_eq!(result.change_vector.as_deref(), Some("A:2-x"));
        assert!(result.last_modified.is_some());

        let mut not_modified = command();
        not_modified.set_response(None, true).unwrap();
        assert_eq!(not_modified.status(), Some(PatchStatus::NotModified));
        assert!(not_modified.into_result().is_none());

        let mut missing = command();
        missing.set_response(None, false).unwrap();
        assert_eq!(missing.status(), Some(PatchStatus::DocumentDoesNotExist));

        assert_eq!(
            serde_json::from_str::<PatchStatus>(r#""Later""#).unwrap(),
            PatchStatus::Unknown("Later".into())
        );
    }
}
