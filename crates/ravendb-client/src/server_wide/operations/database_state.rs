//! Port of `Raven.Client/ServerWide/Operations/ToggleDatabasesStateOperation.cs` (with
//! `DisableDatabaseToggleResult.cs`) and `SetDatabasesLockOperation.cs`.

use super::ServerOperation;
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::DatabaseLockMode;
use crate::server_wide::support::parse;
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Port of `DisableDatabaseToggleResult`: the outcome of disabling or enabling a database.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DisableDatabaseToggleResult {
    /// Port of `Disabled`: whether the database is now disabled.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `Name`: the database name.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `Success`.
    #[serde(default)]
    pub success: bool,
    /// Port of `Reason`: why it succeeded or failed.
    #[serde(default)]
    pub reason: Option<String>,
}

/// Port of `ToggleDatabasesStateOperation.Parameters`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ToggleDatabasesStateParameters {
    /// Port of `DatabaseNames`.
    pub database_names: Vec<String>,
}

/// Disables or enables databases (C#'s `ToggleDatabasesStateOperation`). The result is the
/// first database's.
#[derive(Debug, Clone)]
pub struct ToggleDatabasesStateOperation {
    parameters: ToggleDatabasesStateParameters,
    disable: bool,
}

impl ToggleDatabasesStateOperation {
    /// Port of `ToggleDatabasesStateOperation(databaseName, disable)`.
    pub fn new(database_name: impl Into<String>, disable: bool) -> Self {
        Self {
            parameters: ToggleDatabasesStateParameters {
                database_names: vec![database_name.into()],
            },
            disable,
        }
    }

    /// Port of `ToggleDatabasesStateOperation(databaseNames, disable)`. Fails if there are no
    /// names.
    pub fn many<I, S>(database_names: I, disable: bool) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let database_names: Vec<String> = database_names.into_iter().map(Into::into).collect();
        if database_names.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'DatabaseNames')",
            ));
        }
        Ok(Self {
            parameters: ToggleDatabasesStateParameters { database_names },
            disable,
        })
    }
}

impl ServerOperation for ToggleDatabasesStateOperation {
    type Command = ToggleDatabasesStateCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ToggleDatabasesStateCommand> {
        Ok(ToggleDatabasesStateCommand {
            disable: self.disable,
            body: RequestBody::json(&self.parameters)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /admin/databases/disable` or `/enable` (C#'s private `ToggleDatabaseStateCommand`).
#[derive(Debug, Clone)]
pub struct ToggleDatabasesStateCommand {
    disable: bool,
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<DisableDatabaseToggleResult>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ToggleResponse {
    status: Option<Vec<DisableDatabaseToggleResult>>,
}

impl RavenCommand for ToggleDatabasesStateCommand {
    type Result = DisableDatabaseToggleResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let toggle = if self.disable { "disable" } else { "enable" };
        Ok(
            RavenRequest::post(format!("{}/admin/databases/{toggle}", node.url))
                .with_body(self.body.clone()),
        )
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let response: ToggleResponse = parse(response, "the toggle databases state result")?;
        let Some(first) = response.status.and_then(|s| s.into_iter().next()) else {
            return Err(Error::invalid_response());
        };
        self.result = Some(first);
        Ok(())
    }

    fn into_result(self) -> DisableDatabaseToggleResult {
        take_result(self.result, "ToggleDatabasesStateCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `SetDatabasesLockOperation.Parameters`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SetDatabasesLockParameters {
    /// Port of `DatabaseNames`.
    pub database_names: Vec<String>,
    /// Port of `Mode`.
    pub mode: DatabaseLockMode,
}

impl SetDatabasesLockParameters {
    /// Parameters locking `database_names` with `mode`.
    pub fn new<I, S>(database_names: I, mode: DatabaseLockMode) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            database_names: database_names.into_iter().map(Into::into).collect(),
            mode,
        }
    }
}

/// Sets the deletion lock of databases (C#'s `SetDatabasesLockOperation`).
#[derive(Debug, Clone)]
pub struct SetDatabasesLockOperation {
    parameters: SetDatabasesLockParameters,
}

impl SetDatabasesLockOperation {
    /// Port of `SetDatabasesLockOperation(databaseName, mode)`.
    pub fn new(database_name: impl Into<String>, mode: DatabaseLockMode) -> Self {
        Self {
            parameters: SetDatabasesLockParameters::new([database_name.into()], mode),
        }
    }

    /// Port of `SetDatabasesLockOperation(Parameters)`. Fails if there are no names.
    pub fn with_parameters(parameters: SetDatabasesLockParameters) -> Result<Self> {
        if parameters.database_names.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'DatabaseNames')",
            ));
        }
        Ok(Self { parameters })
    }
}

impl ServerOperation for SetDatabasesLockOperation {
    type Command = SetDatabasesLockCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<SetDatabasesLockCommand> {
        Ok(SetDatabasesLockCommand {
            body: RequestBody::json(&self.parameters)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `POST /admin/databases/set-lock` (C#'s private `SetDatabasesLockCommand`).
#[derive(Debug, Clone)]
pub struct SetDatabasesLockCommand {
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for SetDatabasesLockCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(
            RavenRequest::post(format!("{}/admin/databases/set-lock", node.url))
                .with_body(self.body.clone()),
        )
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_first_status() {
        let mut command = ToggleDatabasesStateOperation::new("db", true)
            .get_command(&DocumentConventions::default())
            .unwrap();
        assert!(command.set_response(Some(b"{}"), false).is_err());
        command
            .set_response(
                Some(br#"{"Status":[{"Name":"db","Success":true,"Disabled":true,"Reason":"Disabled"},{"Name":"x"}]}"#),
                false,
            )
            .unwrap();
        let result = command.into_result();
        assert!(result.disabled && result.success);
        assert_eq!(result.name.as_deref(), Some("db"));
    }

    #[test]
    fn needs_names() {
        assert!(ToggleDatabasesStateOperation::many(Vec::<String>::new(), true).is_err());
        assert!(
            SetDatabasesLockOperation::with_parameters(SetDatabasesLockParameters::new(
                Vec::<String>::new(),
                DatabaseLockMode::Unlock
            ))
            .is_err()
        );
    }
}
