//! Port of `Raven.Client/Documents/Operations/Replication/UpdatePullReplicationAsSinkOperation.cs`.
//!
//! Partial: C# loads `CertificateWithPrivateKey` with the .NET certificate loader and fails
//! with an `AuthorizationException` when it has no private key. This client has no PKCS#12
//! parser, so it only checks that the value is valid base64 (C#'s first step); the server
//! rejects a certificate it can't use.

use super::PullReplicationAsSink;
use super::path_filter::normalize_and_validate;
use super::update_external_replication::parse_modify_result;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::ongoing_tasks::ModifyOngoingTaskResult;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

/// Adds or updates a pull replication sink task (C#'s `UpdatePullReplicationAsSinkOperation`).
/// A `task_id` of 0 adds a task; the task's id updates it.
#[derive(Debug, Clone)]
pub struct UpdatePullReplicationAsSinkOperation {
    pull_replication: PullReplicationAsSink,
    use_server_certificate: bool,
}

impl UpdatePullReplicationAsSinkOperation {
    /// Port of `UpdatePullReplicationAsSinkOperation(pullReplication)`: the sink connects with
    /// its own certificate (`certificate_with_private_key`), if any. Fails when that
    /// certificate isn't valid base64.
    pub fn new(pull_replication: PullReplicationAsSink) -> Result<Self> {
        Self::create(pull_replication, false)
    }

    /// Port of `UpdatePullReplicationAsSinkOperation(pullReplication, useServerCertificate:
    /// true)`: the sink connects with the server's certificate. Fails when the sink has a
    /// certificate of its own.
    pub fn with_server_certificate(pull_replication: PullReplicationAsSink) -> Result<Self> {
        Self::create(pull_replication, true)
    }

    fn create(
        pull_replication: PullReplicationAsSink,
        use_server_certificate: bool,
    ) -> Result<Self> {
        if let Some(certificate) = &pull_replication.certificate_with_private_key {
            if use_server_certificate {
                return Err(Error::invalid_argument(
                    "When useServerCertificate is set to true, CertificateWithPrivateKey should be null to use server certificate.",
                ));
            }
            if !is_base64(certificate) {
                return Err(Error::invalid_argument(
                    "The input is not a valid Base-64 string as it contains a non-base 64 character, more than two padding characters, or an illegal character among the padding characters.",
                ));
            }
        }
        Ok(Self {
            pull_replication,
            use_server_certificate,
        })
    }
}

impl MaintenanceOperation for UpdatePullReplicationAsSinkOperation {
    type Command = UpdatePullEdgeReplicationCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        // Port of UpdatePullEdgeReplication.CreateRequest: normalize the paths, then ToJson.
        let mut pull_replication = self.pull_replication.clone();
        let name = pull_replication
            .name
            .clone()
            .or_else(|| pull_replication.hub_name.clone())
            .unwrap_or_default();
        pull_replication.allowed_hub_to_sink_paths =
            normalize_and_validate(pull_replication.allowed_hub_to_sink_paths.as_deref(), &name)?;
        pull_replication.allowed_sink_to_hub_paths =
            normalize_and_validate(pull_replication.allowed_sink_to_hub_paths.as_deref(), &name)?;
        if pull_replication
            .hub_name
            .as_deref()
            .unwrap_or_default()
            .is_empty()
        {
            return Err(Error::invalid_argument(
                "Must be not empty (Parameter 'HubName')",
            ));
        }
        // Aligned with the server: without a certificate of its own, a sink that uses the
        // server's certificate sends no CertificateWithPrivateKey at all.
        let with_certificate = !(pull_replication.certificate_with_private_key.is_none()
            && self.use_server_certificate);
        Ok(UpdatePullEdgeReplicationCommand {
            body: RequestBody::json(&Body {
                sink: &pull_replication,
                with_certificate,
            })?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `{"PullReplicationAsSink": …}`.
struct Body<'a> {
    sink: &'a PullReplicationAsSink,
    with_certificate: bool,
}

struct SinkJson<'a>(&'a Body<'a>);

impl Serialize for Body<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("Body", 1)?;
        s.serialize_field("PullReplicationAsSink", &SinkJson(self))?;
        s.end()
    }
}

impl Serialize for SinkJson<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        self.0
            .sink
            .serialize_with(serializer, self.0.with_certificate)
    }
}

/// Port of the check `Convert.FromBase64String` makes: base64 characters, at most two `=` at
/// the end, a length that is a multiple of four once white space is removed.
fn is_base64(text: &str) -> bool {
    let chars: Vec<u8> = text
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .collect();
    if !chars.len().is_multiple_of(4) {
        return false;
    }
    let padding = chars.iter().rev().take_while(|&&b| b == b'=').count();
    if padding > 2 {
        return false;
    }
    chars[..chars.len() - padding]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/')
}

/// `POST /databases/{database}/admin/tasks/sink-pull-replication` (C#'s private
/// `UpdatePullReplicationAsSinkOperation.UpdatePullEdgeReplication`, a Raft command).
#[derive(Debug, Clone)]
pub struct UpdatePullEdgeReplicationCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ModifyOngoingTaskResult>,
}

impl RavenCommand for UpdatePullEdgeReplicationCommand {
    type Result = ModifyOngoingTaskResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/tasks/sink-pull-replication",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse_modify_result(
            response,
            "the pull replication sink result",
        )?);
        Ok(())
    }

    fn into_result(self) -> ModifyOngoingTaskResult {
        take_result(self.result, "UpdatePullEdgeReplicationCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    // The operation tests are ported from the Node.js client (MIT):
    // test/Ported/Server/Replication/UpdatePullReplicationAsSinkOperationTest.ts
    use super::*;

    fn sink() -> PullReplicationAsSink {
        let mut sink = PullReplicationAsSink::default();
        sink.connection_string_name = Some("test".into());
        sink.task_id = 1;
        sink.name = Some("test-replication".into());
        sink.hub_name = Some("hub1".into());
        sink
    }

    #[test]
    fn accepts_the_server_certificate_flag() {
        assert!(UpdatePullReplicationAsSinkOperation::new(sink()).is_ok());
        assert!(UpdatePullReplicationAsSinkOperation::with_server_certificate(sink()).is_ok());
    }

    #[test]
    fn rejects_a_certificate_together_with_the_server_certificate() {
        let mut sink = sink();
        sink.certificate_with_private_key = Some("Y2VydA==".into());
        let error = UpdatePullReplicationAsSinkOperation::with_server_certificate(sink.clone())
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("useServerCertificate is set to true"),
            "{error}"
        );
        assert!(
            error.contains("CertificateWithPrivateKey should be null"),
            "{error}"
        );
        assert!(UpdatePullReplicationAsSinkOperation::new(sink).is_ok());
    }

    #[test]
    fn checks_base64_like_dotnet() {
        assert!(is_base64(""));
        assert!(is_base64("Y2VydA=="));
        assert!(is_base64("Y2Vy\r\ndA=="));
        assert!(!is_base64("Y2VydA="));
        assert!(!is_base64("Y2V===="));
        assert!(!is_base64("fake-certificate-data"));
        assert!(!is_base64("Y2=ydA=="));
    }
}
