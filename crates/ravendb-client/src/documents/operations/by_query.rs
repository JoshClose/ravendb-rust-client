//! Port of `Raven.Client/Documents/Operations/DeleteByQueryOperation.cs` and
//! `PatchByQueryOperation.cs`.
//!
//! Partial: the overloads that build the query from a LINQ expression
//! (`DeleteByQueryOperation<TEntity>`) are not ported (LINQ is out of scope): pass the query
//! builder's [`index_query`](crate::documents::session::DocumentQuery::index_query) instead.
//! The `operationId` argument of the commands is internal to sharding and not ported.

use super::{Operation, OperationIdResult};
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::queries::{IndexQuery, QueryOperationOptions};
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, RequestBody, ServerNode};
use http::Method;
use serde::Serialize;

/// Deletes the documents a query matches, as a long-running operation: send it with
/// [`OperationExecutor::start`](super::OperationExecutor::start) and wait on the handle.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::DeleteByQueryOperation;
///
/// let operation = store
///     .operations()
///     .start(DeleteByQueryOperation::new("from Orders where Freight < 1"))
///     .await?;
/// operation.wait_for_completion().await?;
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct DeleteByQueryOperation {
    query: IndexQuery,
    options: Option<QueryOperationOptions>,
}

impl DeleteByQueryOperation {
    /// Port of `DeleteByQueryOperation(string)` and `DeleteByQueryOperation(IndexQuery)`.
    pub fn new(query: impl Into<IndexQuery>) -> Self {
        Self {
            query: query.into(),
            options: None,
        }
    }

    /// Port of the `options` argument.
    #[must_use]
    pub fn options(mut self, options: QueryOperationOptions) -> Self {
        self.options = Some(options);
        self
    }
}

impl Operation for DeleteByQueryOperation {
    type Command = DeleteByQueryCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<DeleteByQueryCommand> {
        Ok(DeleteByQueryCommand {
            body: RequestBody::json(&self.query)?,
            options: self.options.clone().unwrap_or_default(),
            result: None,
        })
    }
}

/// `DELETE /databases/{db}/queries` (C#'s internal
/// `DeleteByQueryOperation.DeleteByQueryCommand`).
#[derive(Debug, Clone)]
pub struct DeleteByQueryCommand {
    body: RequestBody,
    options: QueryOperationOptions,
    result: Option<OperationIdResult>,
}

impl RavenCommand for DeleteByQueryCommand {
    type Result = OperationIdResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/queries", node.url, node.database);
        self.options.append_common(&mut url);
        self.options.append_index_patch_options(&mut url);
        Ok(RavenRequest::delete(url).with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_operation_id(response)?);
        Ok(())
    }

    fn into_result(self) -> OperationIdResult {
        take_result(self.result, "DeleteByQueryCommand")
    }
}

/// Patches the documents a query matches (`from Users update { … }`), as a long-running
/// operation: send it with [`OperationExecutor::start`](super::OperationExecutor::start).
#[derive(Debug, Clone)]
pub struct PatchByQueryOperation {
    query: IndexQuery,
    options: Option<QueryOperationOptions>,
}

impl PatchByQueryOperation {
    /// Port of `PatchByQueryOperation(string)` and `PatchByQueryOperation(IndexQuery)`.
    pub fn new(query: impl Into<IndexQuery>) -> Self {
        Self {
            query: query.into(),
            options: None,
        }
    }

    /// Port of the `options` argument.
    #[must_use]
    pub fn options(mut self, options: QueryOperationOptions) -> Self {
        self.options = Some(options);
        self
    }
}

impl Operation for PatchByQueryOperation {
    type Command = PatchByQueryCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<PatchByQueryCommand> {
        #[derive(Serialize)]
        struct Body<'a> {
            #[serde(rename = "Query")]
            query: &'a IndexQuery,
        }
        Ok(PatchByQueryCommand {
            body: RequestBody::json(&Body { query: &self.query })?,
            options: self.options.clone().unwrap_or_default(),
            result: None,
        })
    }
}

/// `PATCH /databases/{db}/queries` (C#'s internal `PatchByQueryOperation.PatchByQueryCommand`).
#[derive(Debug, Clone)]
pub struct PatchByQueryCommand {
    body: RequestBody,
    options: QueryOperationOptions,
    result: Option<OperationIdResult>,
}

impl RavenCommand for PatchByQueryCommand {
    type Result = OperationIdResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/queries", node.url, node.database);
        self.options.append_common(&mut url);
        if self.options.ignore_max_steps_for_script {
            url.push_str("&ignoreMaxStepsForScript=True");
        }
        self.options.append_index_patch_options(&mut url);
        Ok(RavenRequest::new(Method::PATCH, url).with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_operation_id(response)?);
        Ok(())
    }

    fn into_result(self) -> OperationIdResult {
        take_result(self.result, "PatchByQueryCommand")
    }
}

fn read_operation_id(response: Option<&[u8]>) -> Result<OperationIdResult> {
    let Some(response) = response else {
        return Err(Error::invalid_response());
    };
    serde_json::from_slice(response).map_err(|e| Error::deserialization("the operation id", e))
}
