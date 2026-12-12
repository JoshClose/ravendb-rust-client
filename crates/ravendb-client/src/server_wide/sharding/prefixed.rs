//! Port of `Raven.Client/ServerWide/Sharding/PrefixedShardingCommand.cs`,
//! `AddPrefixedShardingSettingOperation.cs`, `UpdatePrefixedShardingSettingOperation.cs` and
//! `DeletePrefixedShardingSettingOperation.cs`.

use super::PrefixedShardingSetting;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::util::RaftIdGenerator;

/// Adds a prefixed sharding setting to the database (C#'s
/// `AddPrefixedShardingSettingOperation`); send it with `store.maintenance()`.
#[derive(Debug, Clone)]
pub struct AddPrefixedShardingSettingOperation {
    setting: PrefixedShardingSetting,
}

impl AddPrefixedShardingSettingOperation {
    /// Port of `AddPrefixedShardingSettingOperation(setting)`.
    pub fn new(setting: PrefixedShardingSetting) -> Self {
        Self { setting }
    }
}

impl MaintenanceOperation for AddPrefixedShardingSettingOperation {
    type Command = PrefixedShardingCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<PrefixedShardingCommand> {
        PrefixedShardingCommand::new(http::Method::PUT, &self.setting)
    }
}

/// Changes the shards of a prefixed sharding setting (C#'s
/// `UpdatePrefixedShardingSettingOperation`); send it with `store.maintenance()`.
#[derive(Debug, Clone)]
pub struct UpdatePrefixedShardingSettingOperation {
    setting: PrefixedShardingSetting,
}

impl UpdatePrefixedShardingSettingOperation {
    /// Port of `UpdatePrefixedShardingSettingOperation(setting)`.
    pub fn new(setting: PrefixedShardingSetting) -> Self {
        Self { setting }
    }
}

impl MaintenanceOperation for UpdatePrefixedShardingSettingOperation {
    type Command = PrefixedShardingCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<PrefixedShardingCommand> {
        PrefixedShardingCommand::new(http::Method::POST, &self.setting)
    }
}

/// Removes a prefixed sharding setting (C#'s `DeletePrefixedShardingSettingOperation`); send
/// it with `store.maintenance()`.
#[derive(Debug, Clone)]
pub struct DeletePrefixedShardingSettingOperation {
    prefix: String,
}

impl DeletePrefixedShardingSettingOperation {
    /// Port of `DeletePrefixedShardingSettingOperation(prefix)`. Fails if `prefix` is empty.
    pub fn new(prefix: impl Into<String>) -> Result<Self> {
        let prefix = prefix.into();
        if prefix.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'prefix')",
            ));
        }
        Ok(Self { prefix })
    }
}

impl MaintenanceOperation for DeletePrefixedShardingSettingOperation {
    type Command = PrefixedShardingCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<PrefixedShardingCommand> {
        PrefixedShardingCommand::new(
            http::Method::DELETE,
            &PrefixedShardingSetting::with_prefix(self.prefix.clone()),
        )
    }
}

/// `PUT`, `POST` or `DELETE /databases/{db}/admin/sharding/prefixed` with the setting (C#'s
/// internal `PrefixedShardingCommand`).
#[derive(Debug, Clone)]
pub struct PrefixedShardingCommand {
    method: http::Method,
    body: RequestBody,
    raft_unique_request_id: String,
}

impl PrefixedShardingCommand {
    fn new(method: http::Method, setting: &PrefixedShardingSetting) -> Result<Self> {
        Ok(Self {
            method,
            body: RequestBody::json(setting)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

impl RavenCommand for PrefixedShardingCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::new(
            self.method.clone(),
            format!(
                "{}/databases/{}/admin/sharding/prefixed",
                node.url, node.database
            ),
        )
        .with_body(self.body.clone()))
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
    fn validates_the_prefix() {
        assert!(DeletePrefixedShardingSettingOperation::new("").is_err());
    }
}
