//! Port of `Raven.Client/ServerWide/Operations/GetBuildNumberOperation.cs`.

use super::{BuildNumber, ServerOperation};
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};

/// Reads the server's version.
#[derive(Debug, Clone, Copy, Default)]
pub struct GetBuildNumberOperation;

impl GetBuildNumberOperation {
    /// Port of `GetBuildNumberOperation()`.
    pub fn new() -> Self {
        Self
    }
}

impl ServerOperation for GetBuildNumberOperation {
    type Command = GetBuildNumberCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<GetBuildNumberCommand> {
        Ok(GetBuildNumberCommand { result: None })
    }
}

/// `GET /build/version` (C#'s private `GetBuildNumberOperation.GetBuildNumberCommand`).
#[derive(Debug, Clone)]
pub struct GetBuildNumberCommand {
    result: Option<BuildNumber>,
}

impl RavenCommand for GetBuildNumberCommand {
    type Result = BuildNumber;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!("{}/build/version", node.url)))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the build number", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> BuildNumber {
        take_result(self.result, "GetBuildNumberCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_and_reads_the_version() {
        let mut command = GetBuildNumberOperation::new()
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command
            .create_request(&ServerNode::new("http://127.0.0.1:8080", ""))
            .unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(request.url, "http://127.0.0.1:8080/build/version");
        assert!(command.is_read_request());
        assert!(command.set_response(None, false).is_err());
        command
            .set_response(
                Some(include_bytes!(
                    "../../../tests/fixtures/commands/responses/build_version.json"
                )),
                false,
            )
            .unwrap();
        let build = command.into_result();
        assert_eq!(build.full_version.as_deref(), Some("6.2.24"));
        assert_eq!(build.product_version.as_deref(), Some("6.2"));
        assert_eq!(build.build_version, 62114);
    }
}
