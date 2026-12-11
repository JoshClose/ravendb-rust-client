//! Port of `Raven.Client/Documents/Operations/DatabaseHealthCheckOperation.cs` (internal in
//! C#, so crate-private here): the command the request executor sends to a failed node until
//! it answers again (`RequestExecutor.PerformHealthCheck`).
//!
//! Servers older than the `/healthcheck` endpoint answer it with a `RouteNotFoundException`;
//! for them C# sends `GetStatisticsOperation` with the `failure=check` debug tag instead.
//! [`StatisticsHealthCheckCommand`] is that request, without reading the statistics.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, ResponseType, ServerNode};
use std::time::Duration;

/// Checks that a database answers.
#[derive(Debug, Clone, Copy, Default)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct DatabaseHealthCheckOperation;

impl MaintenanceOperation for DatabaseHealthCheckOperation {
    type Command = DatabaseHealthCheckCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(DatabaseHealthCheckCommand)
    }
}

/// `GET /databases/{database}/healthcheck`, with a 15 second timeout.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DatabaseHealthCheckCommand;

impl RavenCommand for DatabaseHealthCheckCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/healthcheck",
            node.url, node.database
        )))
    }

    fn into_result(self) {}

    fn timeout(&self) -> Option<Duration> {
        Some(Duration::from_secs(15))
    }
}

/// `GET /databases/{database}/stats?failure=check`: the request C#'s
/// `GetStatisticsOperation("failure=check")` sends, used as the health check of servers
/// without `/healthcheck`. The statistics are not read.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct StatisticsHealthCheckCommand;

impl RavenCommand for StatisticsHealthCheckCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        true
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/stats?failure=check",
            node.url, node.database
        )))
    }

    fn into_result(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_requests() {
        let node = ServerNode::new("http://a:8080", "db");
        let command = DatabaseHealthCheckOperation
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command.create_request(&node).unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(request.url, "http://a:8080/databases/db/healthcheck");
        assert_eq!(command.timeout(), Some(Duration::from_secs(15)));
        assert!(!command.is_read_request());
        assert_eq!(command.response_type(), ResponseType::Empty);
        assert_eq!(
            StatisticsHealthCheckCommand
                .create_request(&node)
                .unwrap()
                .url,
            "http://a:8080/databases/db/stats?failure=check"
        );
    }
}
