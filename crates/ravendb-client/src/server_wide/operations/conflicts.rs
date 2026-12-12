//! Port of `Raven.Client/ServerWide/Operations/ModifyConflictSolverOperation.cs` (with
//! `ModifySolverResult.cs`) and `ConfigureRevisionsForConflictsOperation.cs` (with
//! `ConfigureRevisionsForConflictsResult.cs`).

use super::ServerOperation;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::revisions::RevisionsCollectionConfiguration;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::server_wide::support::parse;
use crate::server_wide::{ConflictSolver, ScriptResolver};
use crate::util::{RaftIdGenerator, ResourceNameValidator};
use serde::Deserialize;
use std::collections::HashMap;

/// Port of `ModifySolverResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ModifySolverResult {
    /// Port of `Key`: the database name.
    #[serde(default)]
    pub key: Option<String>,
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: Option<i64>,
    /// Port of `Solver`: the solver now in place.
    #[serde(default)]
    pub solver: Option<ConflictSolver>,
}

/// Sets how a database resolves replication conflicts (C#'s
/// `ModifyConflictSolverOperation`).
#[derive(Debug, Clone)]
pub struct ModifyConflictSolverOperation {
    database_name: String,
    solver: ConflictSolver,
}

impl ModifyConflictSolverOperation {
    /// Port of `ModifyConflictSolverOperation(database, collectionByScript,
    /// resolveToLatest)`.
    pub fn new(
        database_name: impl Into<String>,
        collection_by_script: Option<HashMap<String, ScriptResolver>>,
        resolve_to_latest: bool,
    ) -> Result<Self> {
        let database_name = database_name.into();
        ResourceNameValidator::assert_valid_database_name(&database_name)?;
        Ok(Self {
            database_name,
            solver: ConflictSolver {
                resolve_by_collection: collection_by_script,
                resolve_to_latest,
            },
        })
    }
}

impl ServerOperation for ModifyConflictSolverOperation {
    type Command = ModifyConflictSolverCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ModifyConflictSolverCommand> {
        Ok(ModifyConflictSolverCommand {
            database_name: self.database_name.clone(),
            body: RequestBody::json(&self.solver)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /admin/replication/conflicts/solver?name=…` with the solver (C#'s private
/// `ModifyConflictSolverCommand`).
#[derive(Debug, Clone)]
pub struct ModifyConflictSolverCommand {
    database_name: String,
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ModifySolverResult>,
}

impl RavenCommand for ModifyConflictSolverCommand {
    type Result = ModifySolverResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/admin/replication/conflicts/solver?name={}",
            node.url, self.database_name
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the modify solver result")?);
        Ok(())
    }

    fn into_result(self) -> ModifySolverResult {
        take_result(self.result, "ModifyConflictSolverCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `ConfigureRevisionsForConflictsResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ConfigureRevisionsForConflictsResult {
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: Option<i64>,
}

/// Configures the revisions kept for conflicted documents (C#'s
/// `ConfigureRevisionsForConflictsOperation`).
#[derive(Debug, Clone)]
pub struct ConfigureRevisionsForConflictsOperation {
    database_name: String,
    configuration: RevisionsCollectionConfiguration,
}

impl ConfigureRevisionsForConflictsOperation {
    /// Port of `ConfigureRevisionsForConflictsOperation(database, configuration)`.
    pub fn new(
        database_name: impl Into<String>,
        configuration: RevisionsCollectionConfiguration,
    ) -> Result<Self> {
        let database_name = database_name.into();
        ResourceNameValidator::assert_valid_database_name(&database_name)?;
        Ok(Self {
            database_name,
            configuration,
        })
    }
}

impl ServerOperation for ConfigureRevisionsForConflictsOperation {
    type Command = ConfigureRevisionsForConflictsCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ConfigureRevisionsForConflictsCommand> {
        Ok(ConfigureRevisionsForConflictsCommand {
            database_name: self.database_name.clone(),
            body: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /databases/{db}/admin/revisions/conflicts/config` (C#'s private
/// `ConfigureRevisionsForConflictsCommand`).
#[derive(Debug, Clone)]
pub struct ConfigureRevisionsForConflictsCommand {
    database_name: String,
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ConfigureRevisionsForConflictsResult>,
}

impl RavenCommand for ConfigureRevisionsForConflictsCommand {
    type Result = ConfigureRevisionsForConflictsResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/revisions/conflicts/config",
            node.url, self.database_name
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(
            response,
            "the configure revisions for conflicts result",
        )?);
        Ok(())
    }

    fn into_result(self) -> ConfigureRevisionsForConflictsResult {
        take_result(self.result, "ConfigureRevisionsForConflictsCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_results() {
        let conventions = DocumentConventions::default();
        let mut command = ModifyConflictSolverOperation::new("db", None, true)
            .unwrap()
            .get_command(&conventions)
            .unwrap();
        command
            .set_response(
                Some(br#"{"Key":"db","RaftCommandIndex":3,"Solver":{"ResolveByCollection":null,"ResolveToLatest":true}}"#),
                false,
            )
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.raft_command_index, Some(3));
        assert!(result.solver.unwrap().resolve_to_latest);

        let mut command = ConfigureRevisionsForConflictsOperation::new(
            "db",
            RevisionsCollectionConfiguration::new().minimum_revisions_to_keep(5),
        )
        .unwrap()
        .get_command(&conventions)
        .unwrap();
        let RequestBody::Json(body) = &command.body else {
            panic!("a JSON body")
        };
        let body: serde_json::Value = serde_json::from_slice(body).unwrap();
        assert_eq!(body["MinimumRevisionsToKeep"], 5);
        command
            .set_response(Some(br#"{"RaftCommandIndex":null}"#), false)
            .unwrap();
        assert_eq!(command.into_result().raft_command_index, None);
        assert!(ModifyConflictSolverOperation::new("", None, false).is_err());
    }
}
