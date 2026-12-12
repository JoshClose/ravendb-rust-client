//! Port of `Raven.Client/ServerWide/Commands/IsDatabaseLoadedCommand.cs`.

use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::server_wide::support::parse;
use serde::Deserialize;

/// Port of `IsDatabaseLoadedCommand.CommandResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IsDatabaseLoadedResult {
    /// Port of `DatabaseName`.
    #[serde(default)]
    pub database_name: Option<String>,
    /// Port of `IsLoaded`: whether the database is loaded on the node.
    #[serde(default)]
    pub is_loaded: bool,
}

/// Whether the request executor's database is loaded on a node: `GET
/// /debug/is-loaded?name={db}`.
#[derive(Debug, Clone, Default)]
pub struct IsDatabaseLoadedCommand {
    result: Option<IsDatabaseLoadedResult>,
}

impl IsDatabaseLoadedCommand {
    /// Port of `IsDatabaseLoadedCommand()`.
    pub fn new() -> Self {
        Self::default()
    }
}

impl RavenCommand for IsDatabaseLoadedCommand {
    type Result = IsDatabaseLoadedResult;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        // C# doesn't escape the database name either.
        Ok(RavenRequest::get(format!(
            "{}/debug/is-loaded?name={}",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the is-loaded result")?);
        Ok(())
    }

    fn into_result(self) -> IsDatabaseLoadedResult {
        take_result(self.result, "IsDatabaseLoadedCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_result() {
        let mut command = IsDatabaseLoadedCommand::new();
        assert!(command.set_response(None, false).is_err());
        command
            .set_response(Some(br#"{"DatabaseName":"db","IsLoaded":true}"#), false)
            .unwrap();
        assert!(command.into_result().is_loaded);
    }
}
