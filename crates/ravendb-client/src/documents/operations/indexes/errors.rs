//! Ports of `Raven.Client/Documents/Operations/Indexes/GetIndexErrorsOperation.cs` and
//! `DeleteIndexErrorsOperation.cs`.

use super::{Results, append_names, read, void_command};
use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::IndexErrors;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};

/// Gets the indexing errors of some or all indexes (C#'s `GetIndexErrorsOperation`). Fails
/// with [`Error::IndexDoesNotExist`](crate::Error::IndexDoesNotExist) if a named index
/// doesn't exist.
#[derive(Debug, Clone, Default)]
pub struct GetIndexErrorsOperation {
    index_names: Vec<String>,
}

impl GetIndexErrorsOperation {
    /// An operation for every index.
    pub fn new() -> Self {
        Self::default()
    }

    /// An operation for the named indexes.
    pub fn for_indexes<I, S>(index_names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            index_names: index_names.into_iter().map(Into::into).collect(),
        }
    }
}

impl MaintenanceOperation for GetIndexErrorsOperation {
    type Command = GetIndexErrorsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetIndexErrorsCommand {
            index_names: self.index_names.clone(),
            result: None,
        })
    }
}

/// `GET /databases/{database}/indexes/errors[?&name=…]` (C#'s
/// `GetIndexErrorsOperation.GetIndexErrorsCommand`).
#[derive(Debug, Clone)]
pub struct GetIndexErrorsCommand {
    index_names: Vec<String>,
    result: Option<Vec<IndexErrors>>,
}

impl RavenCommand for GetIndexErrorsCommand {
    type Result = Vec<IndexErrors>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/indexes/errors", node.url, node.database);
        append_names(&mut url, &self.index_names);
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let results: Results<IndexErrors> = read(response, "the index errors")?;
        self.result = Some(results.results);
        Ok(())
    }

    fn into_result(self) -> Vec<IndexErrors> {
        take_result(self.result, "GetIndexErrorsCommand")
    }
}

/// Clears the indexing errors of some or all indexes (C#'s `DeleteIndexErrorsOperation`).
#[derive(Debug, Clone, Default)]
pub struct DeleteIndexErrorsOperation {
    index_names: Vec<String>,
}

impl DeleteIndexErrorsOperation {
    /// An operation for every index.
    pub fn new() -> Self {
        Self::default()
    }

    /// An operation for the named indexes.
    pub fn for_indexes<I, S>(index_names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            index_names: index_names.into_iter().map(Into::into).collect(),
        }
    }
}

impl MaintenanceOperation for DeleteIndexErrorsOperation {
    type Command = DeleteIndexErrorsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        let mut path = "/indexes/errors".to_owned();
        append_names(&mut path, &self.index_names);
        Ok(DeleteIndexErrorsCommand::new(path))
    }
}

void_command! {
    /// `DELETE /databases/{database}/indexes/errors[?&name=…]` (C#'s
    /// `DeleteIndexErrorsOperation.DeleteIndexErrorsCommand`).
    DeleteIndexErrorsCommand, http::Method::DELETE, raft = false
}
