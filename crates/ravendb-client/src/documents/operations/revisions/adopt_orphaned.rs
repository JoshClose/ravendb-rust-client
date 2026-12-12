//! Port of `AdoptOrphanedRevisionsOperation.cs` (`Raven.Client.Documents.Operations.Revisions`).

use super::RevisionsOperationParameters;
use super::continuable::ContinuableCommand;
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::{Operation, OperationIdResult};
use crate::exceptions::Result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, RequestBody, ServerNode};

/// Port of `AdoptOrphanedRevisionsOperation.Parameters`, which adds nothing to
/// [`RevisionsOperationParameters`].
pub type AdoptOrphanedRevisionsParameters = RevisionsOperationParameters;

/// Port of `AdoptOrphanedRevisionsOperation`: finds orphaned revisions (revisions of a deleted
/// document that has no "delete" revision, so they don't show in the revisions bin) and
/// gives them that revision, which puts them in the bin.
///
/// A long-running operation: start it with `store.operations().start(…)` and wait for it.
/// Its result is an [`AdoptOrphanedRevisionsResult`](super::AdoptOrphanedRevisionsResult),
/// read from the completed operation's result with `AdoptOrphanedRevisionsResult::try_from`.
#[derive(Debug, Clone, Default)]
pub struct AdoptOrphanedRevisionsOperation {
    parameters: AdoptOrphanedRevisionsParameters,
}

impl AdoptOrphanedRevisionsOperation {
    /// Port of `AdoptOrphanedRevisionsOperation()`: every collection.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `AdoptOrphanedRevisionsOperation(parameters)`.
    pub fn with_parameters(parameters: AdoptOrphanedRevisionsParameters) -> Self {
        Self { parameters }
    }
}

impl Operation for AdoptOrphanedRevisionsOperation {
    type Command = AdoptOrphanedRevisionsCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<AdoptOrphanedRevisionsCommand> {
        Ok(AdoptOrphanedRevisionsCommand {
            inner: ContinuableCommand::new(
                "/admin/revisions/orphaned/adopt",
                RequestBody::json(&self.parameters)?,
                self.parameters.continuation_parameters.as_ref(),
            ),
        })
    }
}

/// Port of `AdoptOrphanedRevisionsCommand` (internal in C#): `POST
/// /databases/{db}/admin/revisions/orphaned/adopt`, which starts the operation.
///
/// When the continuation parameters name a node for the database, the command is sent to that
/// node (C# sets `SelectedNodeTag` while building the request).
#[derive(Debug, Clone)]
pub struct AdoptOrphanedRevisionsCommand {
    inner: ContinuableCommand,
}

impl RavenCommand for AdoptOrphanedRevisionsCommand {
    type Result = OperationIdResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(self.inner.create_request(node))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.inner.set_response(response)
    }

    fn into_result(self) -> OperationIdResult {
        self.inner.into_result("AdoptOrphanedRevisionsCommand")
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.inner.selected_node_tag()
    }
}
