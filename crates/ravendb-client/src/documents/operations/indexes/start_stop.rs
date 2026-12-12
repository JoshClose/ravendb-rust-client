//! Ports of `Raven.Client/Documents/Operations/Indexes/StartIndexOperation.cs`,
//! `StopIndexOperation.cs`, `StartIndexingOperation.cs` and `StopIndexingOperation.cs`.

use super::void_command;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;
use crate::util::escape_data_string;

/// Resumes a paused index on the node that gets the request (C#'s `StartIndexOperation`).
#[derive(Debug, Clone)]
pub struct StartIndexOperation {
    index_name: String,
}

impl StartIndexOperation {
    /// An operation starting the index named `index_name`.
    pub fn new(index_name: impl Into<String>) -> Self {
        Self {
            index_name: index_name.into(),
        }
    }
}

impl MaintenanceOperation for StartIndexOperation {
    type Command = StartIndexCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(StartIndexCommand::new(format!(
            "/admin/indexes/start?name={}",
            escape_data_string(&self.index_name)
        )))
    }
}

void_command! {
    /// `POST /databases/{database}/admin/indexes/start?name=…` (C#'s
    /// `StartIndexOperation.StartIndexCommand`).
    StartIndexCommand, http::Method::POST, raft = false
}

/// Pauses an index on the node that gets the request, until it is started again or the
/// database restarts (C#'s `StopIndexOperation`).
#[derive(Debug, Clone)]
pub struct StopIndexOperation {
    index_name: String,
}

impl StopIndexOperation {
    /// An operation stopping the index named `index_name`.
    pub fn new(index_name: impl Into<String>) -> Self {
        Self {
            index_name: index_name.into(),
        }
    }
}

impl MaintenanceOperation for StopIndexOperation {
    type Command = StopIndexCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(StopIndexCommand::new(format!(
            "/admin/indexes/stop?name={}",
            escape_data_string(&self.index_name)
        )))
    }
}

void_command! {
    /// `POST /databases/{database}/admin/indexes/stop?name=…` (C#'s
    /// `StopIndexOperation.StopIndexCommand`).
    StopIndexCommand, http::Method::POST, raft = false
}

/// Resumes indexing in the database on the node that gets the request (C#'s
/// `StartIndexingOperation`).
#[derive(Debug, Clone, Default)]
pub struct StartIndexingOperation;

impl StartIndexingOperation {
    /// The operation.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for StartIndexingOperation {
    type Command = StartIndexingCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(StartIndexingCommand::new("/admin/indexes/start".to_owned()))
    }
}

void_command! {
    /// `POST /databases/{database}/admin/indexes/start` (C#'s
    /// `StartIndexingOperation.StartIndexingCommand`).
    StartIndexingCommand, http::Method::POST, raft = false
}

/// Pauses indexing in the database on the node that gets the request (C#'s
/// `StopIndexingOperation`).
#[derive(Debug, Clone, Default)]
pub struct StopIndexingOperation;

impl StopIndexingOperation {
    /// The operation.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for StopIndexingOperation {
    type Command = StopIndexingCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(StopIndexingCommand::new("/admin/indexes/stop".to_owned()))
    }
}

void_command! {
    /// `POST /databases/{database}/admin/indexes/stop` (C#'s
    /// `StopIndexingOperation.StopIndexingCommand`).
    StopIndexingCommand, http::Method::POST, raft = false
}
