//! Port of `Raven.Client/Documents/Operations/ETL/ResetEtlOperation.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::util::{RaftIdGenerator, escape_data_string};
use bytes::Bytes;
use http::Method;

/// Restarts a transformation of an ETL task from the first document (C#'s
/// `ResetEtlOperation`).
#[derive(Debug, Clone)]
pub struct ResetEtlOperation {
    configuration_name: String,
    transformation_name: String,
}

impl ResetEtlOperation {
    /// Port of `ResetEtlOperation(configurationName, transformationName)`: resets the
    /// transformation `transformation_name` of the ETL task `configuration_name`.
    pub fn new(
        configuration_name: impl Into<String>,
        transformation_name: impl Into<String>,
    ) -> Self {
        Self {
            configuration_name: configuration_name.into(),
            transformation_name: transformation_name.into(),
        }
    }
}

impl MaintenanceOperation for ResetEtlOperation {
    type Command = ResetEtlCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(ResetEtlCommand {
            configuration_name: self.configuration_name.clone(),
            transformation_name: self.transformation_name.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `RESET /databases/{database}/admin/etl?configurationName=…&transformationName=…` (C#'s
/// private `ResetEtlOperation.ResetEtlCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct ResetEtlCommand {
    configuration_name: String,
    transformation_name: String,
    raft_unique_request_id: String,
}

impl RavenCommand for ResetEtlCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let method = Method::from_bytes(b"RESET")
            .map_err(|_| Error::invalid_operation("RESET is not a valid HTTP method"))?;
        // C# sends `new StringContent("{}")`: text/plain, not JSON.
        let mut request = RavenRequest::new(
            method,
            format!(
                "{}/databases/{}/admin/etl?configurationName={}&transformationName={}",
                node.url,
                node.database,
                escape_data_string(&self.configuration_name),
                escape_data_string(&self.transformation_name)
            ),
        )
        .with_body(RequestBody::Bytes(Bytes::from_static(b"{}")));
        request.add_header("Content-Type", "text/plain; charset=utf-8")?;
        Ok(request)
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
