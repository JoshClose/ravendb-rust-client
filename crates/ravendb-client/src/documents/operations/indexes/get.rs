//! Ports of `Raven.Client/Documents/Operations/Indexes/GetIndexOperation.cs`,
//! `GetIndexesOperation.cs` and `GetIndexNamesOperation.cs`.

use super::{Results, read};
use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::IndexDefinition;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;

/// Gets the definition of an index (C#'s `GetIndexOperation`); `None` if there is no index
/// with that name.
#[derive(Debug, Clone)]
pub struct GetIndexOperation {
    index_name: String,
}

impl GetIndexOperation {
    /// An operation getting the index named `index_name`.
    pub fn new(index_name: impl Into<String>) -> Self {
        Self {
            index_name: index_name.into(),
        }
    }
}

impl MaintenanceOperation for GetIndexOperation {
    type Command = GetIndexCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetIndexCommand {
            index_name: self.index_name.clone(),
            result: None,
        })
    }
}

/// `GET /databases/{database}/indexes?name=…` (C#'s private
/// `GetIndexOperation.GetIndexCommand`).
#[derive(Debug, Clone)]
pub struct GetIndexCommand {
    index_name: String,
    result: Option<IndexDefinition>,
}

impl RavenCommand for GetIndexCommand {
    type Result = Option<IndexDefinition>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/indexes?name={}",
            node.url,
            node.database,
            escape_data_string(&self.index_name)
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        if response.is_none() {
            return Ok(());
        }
        let results: Results<IndexDefinition> = read(response, "the index definition")?;
        self.result = results.results.into_iter().next();
        Ok(())
    }

    fn into_result(self) -> Option<IndexDefinition> {
        self.result
    }
}

/// Gets a page of index definitions, in name order (C#'s `GetIndexesOperation`).
#[derive(Debug, Clone)]
pub struct GetIndexesOperation {
    start: i32,
    page_size: i32,
}

impl GetIndexesOperation {
    /// An operation getting `page_size` definitions, skipping the first `start`.
    pub fn new(start: i32, page_size: i32) -> Self {
        Self { start, page_size }
    }
}

impl MaintenanceOperation for GetIndexesOperation {
    type Command = GetIndexesCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetIndexesCommand {
            start: self.start,
            page_size: self.page_size,
            result: None,
        })
    }
}

/// `GET /databases/{database}/indexes?start=…&pageSize=…` (C#'s
/// `GetIndexesOperation.GetIndexesCommand`).
#[derive(Debug, Clone)]
pub struct GetIndexesCommand {
    start: i32,
    page_size: i32,
    result: Option<Vec<IndexDefinition>>,
}

impl RavenCommand for GetIndexesCommand {
    type Result = Vec<IndexDefinition>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/indexes?start={}&pageSize={}",
            node.url, node.database, self.start, self.page_size
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let results: Results<IndexDefinition> = read(response, "the index definitions")?;
        self.result = Some(results.results);
        Ok(())
    }

    fn into_result(self) -> Vec<IndexDefinition> {
        take_result(self.result, "GetIndexesCommand")
    }
}

/// Gets a page of index names, in order (C#'s `GetIndexNamesOperation`).
#[derive(Debug, Clone)]
pub struct GetIndexNamesOperation {
    start: i32,
    page_size: i32,
}

impl GetIndexNamesOperation {
    /// An operation getting `page_size` names, skipping the first `start`.
    pub fn new(start: i32, page_size: i32) -> Self {
        Self { start, page_size }
    }
}

impl MaintenanceOperation for GetIndexNamesOperation {
    type Command = GetIndexNamesCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetIndexNamesCommand {
            start: self.start,
            page_size: self.page_size,
            result: None,
        })
    }
}

/// `GET /databases/{database}/indexes?start=…&pageSize=…&namesOnly=true` (C#'s
/// `GetIndexNamesOperation.GetIndexNamesCommand`).
#[derive(Debug, Clone)]
pub struct GetIndexNamesCommand {
    start: i32,
    page_size: i32,
    result: Option<Vec<String>>,
}

impl RavenCommand for GetIndexNamesCommand {
    type Result = Vec<String>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/indexes?start={}&pageSize={}&namesOnly=true",
            node.url, node.database, self.start, self.page_size
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let results: Results<String> = read(response, "the index names")?;
        self.result = Some(results.results);
        Ok(())
    }

    fn into_result(self) -> Vec<String> {
        take_result(self.result, "GetIndexNamesCommand")
    }
}
