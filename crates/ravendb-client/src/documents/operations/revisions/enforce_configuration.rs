//! Port of `EnforceRevisionsConfigurationOperation.cs`
//! (`Raven.Client.Documents.Operations.Revisions`).

use super::continuable::ContinuableCommand;
use super::parameters::node_tag;
use super::{RevisionsOperationContinuationParameters, RevisionsOperationParameters};
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::{Operation, OperationIdResult};
use crate::exceptions::{Error, Result};
use crate::http::{HttpCache, RavenCommand, RavenRequest, RequestBody, ServerNode};
use serde::Serialize;

/// Port of `EnforceRevisionsConfigurationOperation`: applies the current revisions
/// configuration to the revisions that already exist, deleting the ones it no longer keeps
/// (normally that happens only when a document changes).
///
/// A long-running operation: start it with `store.operations().start(…)` and wait for it.
/// Its result is an [`EnforceConfigurationResult`](super::EnforceConfigurationResult), read
/// from the completed operation's result with `EnforceConfigurationResult::try_from`.
#[derive(Debug, Clone, Default)]
pub struct EnforceRevisionsConfigurationOperation {
    parameters: EnforceRevisionsConfigurationParameters,
}

/// Port of `EnforceRevisionsConfigurationOperation.Parameters`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct EnforceRevisionsConfigurationParameters {
    /// Port of `IncludeForceCreated`: also apply the configuration to revisions created by
    /// force (default `false`).
    pub include_force_created: bool,
    /// Port of `MaxOpsPerSecond` (7.2): throttles the operation to this many documents per
    /// second; `None` (the default) doesn't throttle. Must be positive: set it with
    /// [`max_ops_per_second`](Self::max_ops_per_second), which checks it as C#'s setter does
    /// (a value set directly is checked when the operation's command is built).
    pub max_ops_per_second: Option<i32>,
    /// Port of `Collections`: the collections to process. `None` processes all of them.
    pub collections: Option<Vec<String>>,
    /// Port of `ContinuationParameters`: where a previous run stopped.
    pub continuation_parameters: Option<RevisionsOperationContinuationParameters>,
}

impl EnforceRevisionsConfigurationParameters {
    /// All collections, without force-created revisions, from the start.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`include_force_created`](Self::include_force_created).
    #[must_use]
    pub fn include_force_created(mut self, include: bool) -> Self {
        self.include_force_created = include;
        self
    }

    /// Sets [`max_ops_per_second`](Self::max_ops_per_second). Fails with
    /// [`Error::InvalidOperation`] unless it is positive.
    pub fn max_ops_per_second(mut self, max_ops_per_second: Option<i32>) -> Result<Self> {
        check_max_ops_per_second(max_ops_per_second)?;
        self.max_ops_per_second = max_ops_per_second;
        Ok(self)
    }

    /// Sets [`collections`](Self::collections).
    #[must_use]
    pub fn collections<I, S>(mut self, collections: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.collections = Some(collections.into_iter().map(Into::into).collect());
        self
    }

    /// Sets [`continuation_parameters`](Self::continuation_parameters).
    #[must_use]
    pub fn continuation_parameters(
        mut self,
        parameters: RevisionsOperationContinuationParameters,
    ) -> Self {
        self.continuation_parameters = Some(parameters);
        self
    }

    /// Port of `GetNodeTag`: the node a resumed run must go to for `database`.
    pub fn node_tag(&self, database: &str) -> Option<&str> {
        node_tag(self.continuation_parameters.as_ref(), database)
    }
}

impl From<RevisionsOperationParameters> for EnforceRevisionsConfigurationParameters {
    fn from(parameters: RevisionsOperationParameters) -> Self {
        Self {
            include_force_created: false,
            max_ops_per_second: None,
            collections: parameters.collections,
            continuation_parameters: parameters.continuation_parameters,
        }
    }
}

/// The check of C#'s `MaxOpsPerSecond` setter.
fn check_max_ops_per_second(value: Option<i32>) -> Result<()> {
    if value.is_some_and(|v| v <= 0) {
        return Err(Error::invalid_operation(
            "MaxOpsPerSecond must be greater than 0",
        ));
    }
    Ok(())
}

impl EnforceRevisionsConfigurationOperation {
    /// Port of `EnforceRevisionsConfigurationOperation()`: every collection.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `EnforceRevisionsConfigurationOperation(parameters)`.
    pub fn with_parameters(parameters: EnforceRevisionsConfigurationParameters) -> Self {
        Self { parameters }
    }
}

impl Operation for EnforceRevisionsConfigurationOperation {
    type Command = EnforceRevisionsConfigurationCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<EnforceRevisionsConfigurationCommand> {
        check_max_ops_per_second(self.parameters.max_ops_per_second)?;
        Ok(EnforceRevisionsConfigurationCommand {
            inner: ContinuableCommand::new(
                "/admin/revisions/config/enforce",
                RequestBody::json(&self.parameters)?,
                self.parameters.continuation_parameters.as_ref(),
            ),
        })
    }
}

/// Port of `EnforceRevisionsConfigurationCommand` (internal in C#): `POST
/// /databases/{db}/admin/revisions/config/enforce`, which starts the operation.
///
/// When the continuation parameters name a node for the database, the command is sent to that
/// node (C# sets `SelectedNodeTag` while building the request).
#[derive(Debug, Clone)]
pub struct EnforceRevisionsConfigurationCommand {
    inner: ContinuableCommand,
}

impl RavenCommand for EnforceRevisionsConfigurationCommand {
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
        self.inner
            .into_result("EnforceRevisionsConfigurationCommand")
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.inner.selected_node_tag()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn parameters_convert_and_find_their_node() {
        let parameters: EnforceRevisionsConfigurationParameters =
            RevisionsOperationParameters::new()
                .collections(["Users"])
                .continuation_parameters(
                    RevisionsOperationContinuationParameters::new()
                        .node_tags(BTreeMap::from([("db".to_owned(), "A".to_owned())])),
                )
                .into();
        assert!(!parameters.include_force_created);
        assert_eq!(parameters.collections, Some(vec!["Users".to_owned()]));
        assert_eq!(parameters.node_tag("db"), Some("A"));
        assert_eq!(parameters.max_ops_per_second, None);
    }

    // Java's EnforceRevisionsMaxOpsPerSecondTest (MIT): positive and null values are taken,
    // zero and negative ones rejected.
    #[test]
    fn max_ops_per_second_must_be_positive() {
        let parameters = EnforceRevisionsConfigurationParameters::new()
            .max_ops_per_second(Some(100))
            .unwrap();
        assert_eq!(parameters.max_ops_per_second, Some(100));
        let parameters = parameters.max_ops_per_second(None).unwrap();
        assert_eq!(parameters.max_ops_per_second, None);
        for value in [0, -5] {
            let error = EnforceRevisionsConfigurationParameters::new()
                .max_ops_per_second(Some(value))
                .unwrap_err();
            assert!(matches!(error, Error::InvalidOperation { .. }));
            assert_eq!(error.to_string(), "MaxOpsPerSecond must be greater than 0");
        }
    }
}
