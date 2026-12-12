//! Port of `Raven.Client/Documents/Operations/Replication/GetReplicationHubAccessOperation.cs`.

use super::{DetailedReplicationHubAccess, ReplicationHubAccessResult};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;

/// Lists the accesses registered on a replication hub, a page at a time (C#'s
/// `GetReplicationHubAccessOperation`).
#[derive(Debug, Clone)]
pub struct GetReplicationHubAccessOperation {
    hub_name: String,
    start: i32,
    page_size: i32,
}

impl GetReplicationHubAccessOperation {
    /// Port of `GetReplicationHubAccessOperation(hubName)`: the first 25 accesses.
    pub fn new(hub_name: impl Into<String>) -> Self {
        Self {
            hub_name: hub_name.into(),
            start: 0,
            page_size: 25,
        }
    }

    /// Port of the `start` and `pageSize` parameters.
    #[must_use]
    pub fn paging(mut self, start: i32, page_size: i32) -> Self {
        self.start = start;
        self.page_size = page_size;
        self
    }
}

impl MaintenanceOperation for GetReplicationHubAccessOperation {
    type Command = GetReplicationHubAccessCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        if self.hub_name.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null or whitespace. (Parameter 'hubName')",
            ));
        }
        Ok(GetReplicationHubAccessCommand {
            hub_name: self.hub_name.clone(),
            start: self.start,
            page_size: self.page_size,
            result: None,
        })
    }
}

/// `GET /databases/{database}/admin/tasks/pull-replication/hub/access?name=…&start=…&pageSize=…`
/// (C#'s private `GetReplicationHubAccessOperation.GetReplicationHubAccessCommand`).
#[derive(Debug, Clone)]
pub struct GetReplicationHubAccessCommand {
    hub_name: String,
    start: i32,
    page_size: i32,
    result: Option<Vec<DetailedReplicationHubAccess>>,
}

impl RavenCommand for GetReplicationHubAccessCommand {
    type Result = Vec<DetailedReplicationHubAccess>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/admin/tasks/pull-replication/hub/access?name={}&start={}&pageSize={}",
            node.url,
            node.database,
            escape_data_string(&self.hub_name),
            self.start,
            self.page_size
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        let result: ReplicationHubAccessResult = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the replication hub accesses", e))?;
        self.result = Some(result.results);
        Ok(())
    }

    fn into_result(self) -> Vec<DetailedReplicationHubAccess> {
        take_result(self.result, "GetReplicationHubAccessCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::task_fixtures::maintenance;
    use chrono::{TimeZone, Utc};

    /// What a 6.2.24 server sent for a hub with one access (the certificate shortened).
    const RESPONSE: &str = r#"{"Results":[{"AllowedHubToSinkPaths":[],"AllowedSinkToHubPaths":[],"Certificate":"MIIBwDCCAWWgAwIBAgIU","HubName":"hub","Issuer":"CN=ravendb-rust-test-client","Name":"acc","NotAfter":"2126-11-17T22:30:33.0000000","NotBefore":"2026-12-11T22:30:33.0000000","Subject":"CN=ravendb-rust-test-client","Thumbprint":"755b0a98423537a207deaf0dead8627def10a493"}]}"#;

    #[test]
    fn reads_the_accesses_of_a_hub() {
        let mut command = maintenance(GetReplicationHubAccessOperation::new("hub"));
        command
            .set_response(Some(RESPONSE.as_bytes()), false)
            .unwrap();
        let accesses = command.into_result();
        assert_eq!(accesses.len(), 1);
        let access = &accesses[0];
        assert_eq!(access.name.as_deref(), Some("acc"));
        assert_eq!(
            access.thumbprint.as_deref(),
            Some("755b0a98423537a207deaf0dead8627def10a493")
        );
        assert_eq!(
            access.subject.as_deref(),
            Some("CN=ravendb-rust-test-client")
        );
        assert_eq!(
            access.issuer.as_deref(),
            Some("CN=ravendb-rust-test-client")
        );
        assert_eq!(
            access.not_before,
            Utc.with_ymd_and_hms(2026, 12, 11, 22, 30, 33).unwrap()
        );
        assert_eq!(
            access.not_after,
            Utc.with_ymd_and_hms(2126, 11, 17, 22, 30, 33).unwrap()
        );
        assert_eq!(access.allowed_hub_to_sink_paths, Some(Vec::new()));
    }

    #[test]
    fn reads_an_empty_page() {
        let mut command = maintenance(GetReplicationHubAccessOperation::new("hub"));
        command
            .set_response(Some(br#"{"Results":[]}"#), false)
            .unwrap();
        assert!(command.into_result().is_empty());
        let mut command = maintenance(GetReplicationHubAccessOperation::new("hub"));
        assert!(command.set_response(None, false).is_err());
    }
}
