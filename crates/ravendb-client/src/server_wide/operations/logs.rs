//! Port of `Raven.Client.ServerWide.Operations.Logs`: `GetLogsConfigurationOperation.cs`
//! (with `GetLogsConfigurationResult`) and `SetLogsConfigurationOperation.cs`, plus
//! `Sparrow.Logging.LogMode`.
//!
//! This is the RavenDB 6.2 logging configuration; servers of other versions report a
//! different shape.

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::parse;
use crate::util::macros::server_enum;
use serde::{Deserialize, Serialize};
use std::time::Duration;

server_enum! {
    /// Port of `Sparrow.Logging.LogMode`: what the server logs.
    pub enum LogMode {
        /// `None`: nothing.
        None,
        /// `Operations`: high-level information for operators.
        Operations,
        /// `Information`: everything, including low-level debug information.
        Information,
    }
}

/// Port of `GetLogsConfigurationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GetLogsConfigurationResult {
    /// Port of `CurrentMode`: the mode in effect.
    #[serde(default)]
    pub current_mode: LogMode,
    /// Port of `Mode`: the configured mode.
    #[serde(default)]
    pub mode: LogMode,
    /// Port of `Path`: the logs directory.
    #[serde(default)]
    pub path: Option<String>,
    /// Port of `UseUtcTime`.
    #[serde(default)]
    pub use_utc_time: bool,
    /// Port of `RetentionTime`: how long log files are kept.
    #[serde(default, with = "crate::serde::time_span")]
    pub retention_time: Duration,
    /// Port of `RetentionSize`: the total size of the kept log files, in bytes.
    #[serde(default)]
    pub retention_size: Option<i64>,
    /// Port of `Compress`: whether old log files are compressed.
    #[serde(default)]
    pub compress: bool,
}

/// Gets the logging configuration of the server (C#'s `GetLogsConfigurationOperation`).
#[derive(Debug, Clone, Default)]
pub struct GetLogsConfigurationOperation;

impl GetLogsConfigurationOperation {
    /// Port of `GetLogsConfigurationOperation()`.
    pub fn new() -> Self {
        Self
    }
}

impl ServerOperation for GetLogsConfigurationOperation {
    type Command = GetLogsConfigurationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<GetLogsConfigurationCommand> {
        Ok(GetLogsConfigurationCommand { result: None })
    }
}

/// `GET /admin/logs/configuration` (C#'s private `GetLogsConfigurationCommand`).
#[derive(Debug, Clone)]
pub struct GetLogsConfigurationCommand {
    result: Option<GetLogsConfigurationResult>,
}

impl RavenCommand for GetLogsConfigurationCommand {
    type Result = GetLogsConfigurationResult;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/admin/logs/configuration",
            node.url
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the logs configuration")?);
        Ok(())
    }

    fn into_result(self) -> GetLogsConfigurationResult {
        take_result(self.result, "GetLogsConfigurationCommand")
    }
}

/// Port of `SetLogsConfigurationOperation.Parameters`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SetLogsConfigurationParameters {
    /// Port of `Mode`.
    pub mode: LogMode,
    /// Port of `RetentionTime`.
    #[serde(with = "crate::serde::time_span::option")]
    pub retention_time: Option<Duration>,
    /// Port of `RetentionSize`, in bytes.
    pub retention_size: Option<i64>,
    /// Port of `Compress`.
    pub compress: bool,
    /// Port of `Persist`: also write the configuration to `settings.json`.
    pub persist: bool,
}

impl SetLogsConfigurationParameters {
    /// Parameters setting `mode` (and nothing else).
    pub fn new(mode: LogMode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }

    /// Port of `Parameters(GetLogsConfigurationResult)`: the current configuration.
    pub fn from_current(current: &GetLogsConfigurationResult) -> Self {
        Self {
            mode: current.mode.clone(),
            retention_time: Some(current.retention_time),
            retention_size: current.retention_size,
            compress: current.compress,
            persist: false,
        }
    }
}

/// Changes the logging configuration of the server (C#'s `SetLogsConfigurationOperation`).
#[derive(Debug, Clone)]
pub struct SetLogsConfigurationOperation {
    parameters: SetLogsConfigurationParameters,
}

impl SetLogsConfigurationOperation {
    /// Port of `SetLogsConfigurationOperation(parameters)`.
    pub fn new(parameters: SetLogsConfigurationParameters) -> Self {
        Self { parameters }
    }
}

impl ServerOperation for SetLogsConfigurationOperation {
    type Command = SetLogsConfigurationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<SetLogsConfigurationCommand> {
        Ok(SetLogsConfigurationCommand {
            body: RequestBody::json(&self.parameters)?,
        })
    }
}

/// `POST /admin/logs/configuration` (C#'s private `SetLogsConfigurationCommand`).
#[derive(Debug, Clone)]
pub struct SetLogsConfigurationCommand {
    body: RequestBody,
}

impl RavenCommand for SetLogsConfigurationCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(
            RavenRequest::post(format!("{}/admin/logs/configuration", node.url))
                .with_body(self.body.clone()),
        )
    }

    fn into_result(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_configuration() {
        let mut command = GetLogsConfigurationOperation::new()
            .get_command(&DocumentConventions::default())
            .unwrap();
        command
            .set_response(
                Some(br#"{"CurrentMode":"Operations","Mode":"Operations","Path":"/logs","UseUtcTime":false,"RetentionTime":"3.00:00:00","RetentionSize":null,"Compress":false}"#),
                false,
            )
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.mode, LogMode::Operations);
        assert_eq!(result.retention_time, Duration::from_secs(3 * 86_400));
        let parameters = SetLogsConfigurationParameters::from_current(&result);
        assert_eq!(parameters.retention_time, Some(result.retention_time));
        assert!(!parameters.persist);
    }
}
