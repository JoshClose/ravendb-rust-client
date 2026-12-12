//! Port of `Raven.Client.ServerWide.Operations.Logs`: `GetLogsConfigurationOperation.cs`
//! (with `GetLogsConfigurationResult`, `LogsConfiguration`, `AuditLogsConfiguration`,
//! `MicrosoftLogsConfiguration` and `AdminLogsConfiguration`) and
//! `SetLogsConfigurationOperation.cs`, plus `Sparrow.Logging`'s `LogLevel`, `LogFilterAction`
//! and `LogFilter`.
//!
//! This is the logging configuration of RavenDB 7.x (NLog based); RavenDB 6.2 servers report a
//! different shape.
//!
//! C# nests the parameters of [`SetLogsConfigurationOperation`] in the operation class with the
//! same names as the result types (`SetLogsConfigurationOperation.LogsConfiguration`, …); here
//! they are [`SetLogsParameters`], [`SetMicrosoftLogsParameters`] and [`SetAdminLogsParameters`].

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::parse;
use crate::util::macros::server_enum;
use serde::{Deserialize, Serialize};

server_enum! {
    /// Port of `Sparrow.Logging.LogLevel`: the severity of a log entry, from `Trace` up to
    /// `Fatal`, and `Off`.
    pub enum LogLevel {
        /// `Trace`: everything.
        Trace,
        /// `Debug`.
        Debug,
        /// `Info`.
        Info,
        /// `Warn`.
        Warn,
        /// `Error`.
        Error,
        /// `Fatal`.
        Fatal,
        /// `Off`: nothing.
        Off,
    }
}

server_enum! {
    /// Port of `Sparrow.Logging.LogFilterAction`: what a log filter does with the entries it
    /// matches.
    pub enum LogFilterAction {
        /// `Neutral`: leaves the decision to the next filter.
        Neutral,
        /// `Log`.
        Log,
        /// `Ignore`.
        Ignore,
        /// `LogFinal`: logs the entry and stops processing the filters.
        LogFinal,
        /// `IgnoreFinal`: drops the entry and stops processing the filters.
        IgnoreFinal,
    }
}

/// Port of `Sparrow.Logging.LogFilter`: a condition on log entries between two levels, and
/// what to do with the entries that match it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct LogFilter {
    /// Port of `MinLevel`.
    #[serde(default)]
    pub min_level: LogLevel,
    /// Port of `MaxLevel`.
    #[serde(default)]
    pub max_level: LogLevel,
    /// Port of `Condition`: an NLog condition, such as `logger == 'Raven.Server'`.
    #[serde(default)]
    pub condition: String,
    /// Port of `Action`.
    #[serde(default)]
    pub action: LogFilterAction,
}

impl LogFilter {
    /// Port of `LogFilter(minLevel, maxLevel, condition, action)`.
    pub fn new(
        min_level: LogLevel,
        max_level: LogLevel,
        condition: impl Into<String>,
        action: LogFilterAction,
    ) -> Self {
        Self {
            min_level,
            max_level,
            condition: condition.into(),
            action,
        }
    }
}

/// Port of `GetLogsConfigurationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GetLogsConfigurationResult {
    /// Port of `Logs`: the server logs.
    #[serde(default)]
    pub logs: Option<LogsConfiguration>,
    /// Port of `AuditLogs`: the audit log, when the server has one.
    #[serde(default)]
    pub audit_logs: Option<AuditLogsConfiguration>,
    /// Port of `MicrosoftLogs`: the logs of the Microsoft libraries the server uses.
    #[serde(default)]
    pub microsoft_logs: Option<MicrosoftLogsConfiguration>,
    /// Port of `AdminLogs`: the logs streamed to the Studio's admin logs view.
    #[serde(default)]
    pub admin_logs: Option<AdminLogsConfiguration>,
}

/// Port of `LogsConfiguration`: the server logs, as [`GetLogsConfigurationOperation`]
/// reports them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct LogsConfiguration {
    /// Port of `Path`: the logs directory.
    #[serde(default)]
    pub path: Option<String>,
    /// Port of `CurrentMinLevel`: the level in effect.
    #[serde(default)]
    pub current_min_level: LogLevel,
    /// Port of `CurrentFilters`: the filters in effect.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub current_filters: Vec<LogFilter>,
    /// Port of `CurrentLogFilterDefaultAction`: what happens to entries no filter decides.
    #[serde(default)]
    pub current_log_filter_default_action: LogFilterAction,
    /// Port of `MinLevel`: the configured level, used after a restart.
    #[serde(default)]
    pub min_level: LogLevel,
    /// Port of `ArchiveAboveSizeInMb`: the size at which a log file is archived.
    #[serde(default)]
    pub archive_above_size_in_mb: i64,
    /// Port of `MaxArchiveDays`.
    #[serde(default)]
    pub max_archive_days: Option<i32>,
    /// Port of `MaxArchiveFiles`.
    #[serde(default)]
    pub max_archive_files: Option<i32>,
    /// Port of `EnableArchiveFileCompression`.
    #[serde(default)]
    pub enable_archive_file_compression: bool,
}

/// Port of `AuditLogsConfiguration`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AuditLogsConfiguration {
    /// Port of `Path`.
    #[serde(default)]
    pub path: Option<String>,
    /// Port of `Level`.
    #[serde(default)]
    pub level: LogLevel,
    /// Port of `ArchiveAboveSizeInMb`.
    #[serde(default)]
    pub archive_above_size_in_mb: i64,
    /// Port of `MaxArchiveDays`.
    #[serde(default)]
    pub max_archive_days: Option<i32>,
    /// Port of `MaxArchiveFiles`.
    #[serde(default)]
    pub max_archive_files: Option<i32>,
    /// Port of `EnableArchiveFileCompression`.
    #[serde(default)]
    pub enable_archive_file_compression: bool,
}

/// Port of `MicrosoftLogsConfiguration`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct MicrosoftLogsConfiguration {
    /// Port of `CurrentMinLevel`.
    #[serde(default)]
    pub current_min_level: LogLevel,
    /// Port of `MinLevel`.
    #[serde(default)]
    pub min_level: LogLevel,
}

/// Port of `AdminLogsConfiguration`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AdminLogsConfiguration {
    /// Port of `CurrentMinLevel`.
    #[serde(default)]
    pub current_min_level: LogLevel,
    /// Port of `CurrentFilters`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub current_filters: Vec<LogFilter>,
    /// Port of `CurrentLogFilterDefaultAction`.
    #[serde(default)]
    pub current_log_filter_default_action: LogFilterAction,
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

/// Port of `SetLogsConfigurationOperation.LogsConfiguration`: the new configuration of the
/// server logs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SetLogsParameters {
    /// Port of `MinLevel`.
    pub min_level: LogLevel,
    /// Port of `Filters`.
    pub filters: Vec<LogFilter>,
    /// Port of `LogFilterDefaultAction`.
    pub log_filter_default_action: LogFilterAction,
}

impl SetLogsParameters {
    /// Port of `LogsConfiguration(minLevel)`.
    pub fn new(min_level: LogLevel) -> Self {
        Self {
            min_level,
            ..Self::default()
        }
    }

    /// Adds a filter.
    pub fn filter(mut self, filter: LogFilter) -> Self {
        self.filters.push(filter);
        self
    }

    /// Sets what happens to entries no filter decides.
    pub fn default_action(mut self, action: LogFilterAction) -> Self {
        self.log_filter_default_action = action;
        self
    }
}

/// Port of `SetLogsConfigurationOperation.MicrosoftLogsConfiguration`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SetMicrosoftLogsParameters {
    /// Port of `MinLevel`.
    pub min_level: LogLevel,
}

impl SetMicrosoftLogsParameters {
    /// Port of `MicrosoftLogsConfiguration(minLevel)`.
    pub fn new(min_level: LogLevel) -> Self {
        Self { min_level }
    }
}

/// Port of `SetLogsConfigurationOperation.AdminLogsConfiguration`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SetAdminLogsParameters {
    /// Port of `MinLevel`.
    pub min_level: LogLevel,
    /// Port of `Filters`.
    pub filters: Vec<LogFilter>,
    /// Port of `LogFilterDefaultAction`.
    pub log_filter_default_action: LogFilterAction,
}

impl SetAdminLogsParameters {
    /// Port of `AdminLogsConfiguration(minLevel)`.
    pub fn new(min_level: LogLevel) -> Self {
        Self {
            min_level,
            ..Self::default()
        }
    }

    /// Adds a filter.
    pub fn filter(mut self, filter: LogFilter) -> Self {
        self.filters.push(filter);
        self
    }

    /// Sets what happens to entries no filter decides.
    pub fn default_action(mut self, action: LogFilterAction) -> Self {
        self.log_filter_default_action = action;
        self
    }
}

/// C#'s internal `SetLogsConfigurationOperation.Parameters`: one of the three configurations.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
struct SetLogsConfigurationBody {
    logs: Option<SetLogsParameters>,
    microsoft_logs: Option<SetMicrosoftLogsParameters>,
    admin_logs: Option<SetAdminLogsParameters>,
    persist: bool,
}

/// Changes the logging configuration of the server (C#'s `SetLogsConfigurationOperation`).
/// Each operation changes one of the server logs, the Microsoft logs or the admin logs.
#[derive(Debug, Clone)]
pub struct SetLogsConfigurationOperation {
    body: SetLogsConfigurationBody,
}

impl SetLogsConfigurationOperation {
    /// Port of `SetLogsConfigurationOperation(LogsConfiguration, persist)`: changes the server
    /// logs. With `persist`, the server also writes the change to `settings.json`.
    pub fn logs(configuration: SetLogsParameters, persist: bool) -> Self {
        Self {
            body: SetLogsConfigurationBody {
                logs: Some(configuration),
                persist,
                ..SetLogsConfigurationBody::default()
            },
        }
    }

    /// Port of `SetLogsConfigurationOperation(MicrosoftLogsConfiguration, persist)`.
    pub fn microsoft_logs(configuration: SetMicrosoftLogsParameters, persist: bool) -> Self {
        Self {
            body: SetLogsConfigurationBody {
                microsoft_logs: Some(configuration),
                persist,
                ..SetLogsConfigurationBody::default()
            },
        }
    }

    /// Port of `SetLogsConfigurationOperation(AdminLogsConfiguration, persist)`.
    pub fn admin_logs(configuration: SetAdminLogsParameters, persist: bool) -> Self {
        Self {
            body: SetLogsConfigurationBody {
                admin_logs: Some(configuration),
                persist,
                ..SetLogsConfigurationBody::default()
            },
        }
    }
}

impl ServerOperation for SetLogsConfigurationOperation {
    type Command = SetLogsConfigurationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<SetLogsConfigurationCommand> {
        Ok(SetLogsConfigurationCommand {
            body: RequestBody::json(&self.body)?,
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
        // The shape of C#'s ToJson of each part.
        command
            .set_response(
                Some(br#"{"Logs":{"Path":"/var/lib/ravendb/logs","CurrentMinLevel":"Info","MinLevel":"Info","ArchiveAboveSizeInMb":128,"MaxArchiveDays":3,"MaxArchiveFiles":null,"EnableArchiveFileCompression":false,"CurrentFilters":[{"MinLevel":"Debug","MaxLevel":"Error","Condition":"logger == 'Raven.Server'","Action":"Ignore"}],"CurrentLogFilterDefaultAction":"Neutral"},"AuditLogs":null,"MicrosoftLogs":{"CurrentMinLevel":"Error","MinLevel":"Error"},"AdminLogs":{"CurrentMinLevel":"Off","CurrentFilters":[],"CurrentLogFilterDefaultAction":"Neutral"}}"#),
                false,
            )
            .unwrap();
        let result = command.into_result();
        let logs = result.logs.unwrap();
        assert_eq!(logs.path.as_deref(), Some("/var/lib/ravendb/logs"));
        assert_eq!(logs.current_min_level, LogLevel::Info);
        assert_eq!(logs.archive_above_size_in_mb, 128);
        assert_eq!(logs.max_archive_days, Some(3));
        assert_eq!(
            logs.current_filters,
            [LogFilter::new(
                LogLevel::Debug,
                LogLevel::Error,
                "logger == 'Raven.Server'",
                LogFilterAction::Ignore
            )]
        );
        assert!(result.audit_logs.is_none());
        assert_eq!(result.microsoft_logs.unwrap().min_level, LogLevel::Error);
        assert_eq!(result.admin_logs.unwrap().current_min_level, LogLevel::Off);
    }
}
