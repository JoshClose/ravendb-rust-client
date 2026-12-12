//! Port of `Raven.Client/Documents/Commands/UpdateSubscriptionCommand.cs`.

use crate::documents::subscriptions::{SubscriptionUpdateOptions, UpdateSubscriptionResult};
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;

/// `POST /databases/{db}/subscriptions/update`: changes a subscription (a raft command).
#[derive(Debug, Clone)]
pub struct UpdateSubscriptionCommand {
    options: SubscriptionUpdateOptions,
    raft_id: String,
    result: Option<UpdateSubscriptionResult>,
}

impl UpdateSubscriptionCommand {
    /// Port of `UpdateSubscriptionCommand(conventions, options)`.
    pub fn new(options: SubscriptionUpdateOptions) -> Self {
        Self {
            options,
            raft_id: RaftIdGenerator::new_id(),
            result: None,
        }
    }
}

impl RavenCommand for UpdateSubscriptionCommand {
    type Result = UpdateSubscriptionResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/subscriptions/update",
            node.url, node.database
        ))
        .with_body(RequestBody::json(&self.options)?))
    }

    fn set_response(&mut self, response: Option<&[u8]>, from_cache: bool) -> Result<()> {
        if from_cache {
            self.result = Some(UpdateSubscriptionResult {
                name: self.options.name.clone().unwrap_or_default(),
                raft_command_index: 0,
            });
            return Ok(());
        }
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the subscription update result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> UpdateSubscriptionResult {
        take_result(self.result, "UpdateSubscriptionCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_like_csharp() {
        let node = ServerNode::new("http://a:8080", "db");
        let mut command = UpdateSubscriptionCommand::new(SubscriptionUpdateOptions::new("s"));
        let request = command.create_request(&node).unwrap();
        assert_eq!(request.method, http::Method::POST);
        assert_eq!(
            request.url,
            "http://a:8080/databases/db/subscriptions/update"
        );
        assert!(command.set_response(None, false).is_err());
        command.set_response(None, true).unwrap();
        assert_eq!(command.into_result().name, "s");
    }
}
