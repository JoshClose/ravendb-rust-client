//! Port of `Raven.Client/Documents/Commands/GetSubscriptionStateCommand.cs`.

use crate::documents::subscriptions::SubscriptionState;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;

/// `GET /databases/{db}/subscriptions/state?name={name}`: one subscription's state.
#[derive(Debug, Clone)]
pub struct GetSubscriptionStateCommand {
    subscription_name: String,
    result: Option<SubscriptionState>,
}

impl GetSubscriptionStateCommand {
    /// Port of `GetSubscriptionStateCommand(subscriptionName)`.
    pub fn new(subscription_name: impl Into<String>) -> Self {
        Self {
            subscription_name: subscription_name.into(),
            result: None,
        }
    }
}

impl RavenCommand for GetSubscriptionStateCommand {
    type Result = SubscriptionState;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/subscriptions/state?name={}",
            node.url,
            node.database,
            escape_data_string(&self.subscription_name)
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the subscription state", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> SubscriptionState {
        take_result(self.result, "GetSubscriptionStateCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_like_csharp() {
        let node = ServerNode::new("http://a:8080", "db");
        let command = GetSubscriptionStateCommand::new("a/b");
        assert_eq!(
            command.create_request(&node).unwrap().url,
            "http://a:8080/databases/db/subscriptions/state?name=a%2Fb"
        );
        assert!(command.is_read_request());
    }
}
