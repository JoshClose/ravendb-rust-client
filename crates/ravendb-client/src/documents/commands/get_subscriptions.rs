//! Port of `Raven.Client/Documents/Commands/GetSubscriptionsCommand.cs`.

use crate::documents::subscriptions::{GetSubscriptionsResult, SubscriptionState};
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};

/// `GET /databases/{db}/subscriptions?start={start}&pageSize={page_size}`: a page of the
/// database's subscriptions (`None` when the server sends nothing).
#[derive(Debug, Clone)]
pub struct GetSubscriptionsCommand {
    start: i32,
    page_size: i32,
    result: Option<Vec<SubscriptionState>>,
}

impl GetSubscriptionsCommand {
    /// Port of `GetSubscriptionsCommand(start, pageSize)`.
    pub fn new(start: i32, page_size: i32) -> Self {
        Self {
            start,
            page_size,
            result: None,
        }
    }
}

impl RavenCommand for GetSubscriptionsCommand {
    type Result = Option<Vec<SubscriptionState>>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/subscriptions?start={}&pageSize={}",
            node.url, node.database, self.start, self.page_size
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = match response {
            None => None,
            Some(response) => Some(
                serde_json::from_slice::<GetSubscriptionsResult>(response)
                    .map_err(|e| Error::deserialization("the subscriptions", e))?
                    .results,
            ),
        };
        Ok(())
    }

    fn into_result(self) -> Option<Vec<SubscriptionState>> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_and_reads_the_response() {
        let node = ServerNode::new("http://a:8080", "db");
        let mut command = GetSubscriptionsCommand::new(0, 10);
        assert_eq!(
            command.create_request(&node).unwrap().url,
            "http://a:8080/databases/db/subscriptions?start=0&pageSize=10"
        );
        command
            .set_response(Some(br#"{"Results":[{"SubscriptionName":"s"}]}"#), false)
            .unwrap();
        let states = command.into_result().unwrap();
        assert_eq!(states[0].subscription_name.as_deref(), Some("s"));
        let mut empty = GetSubscriptionsCommand::new(0, 1);
        empty.set_response(None, false).unwrap();
        assert!(empty.into_result().is_none());
    }
}
