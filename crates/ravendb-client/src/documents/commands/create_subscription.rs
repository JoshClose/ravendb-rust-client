//! Port of `Raven.Client/Documents/Commands/CreateSubscriptionCommand.cs`.

use crate::documents::subscriptions::{CreateSubscriptionResult, SubscriptionCreationOptions};
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::{RaftIdGenerator, escape_data_string};

/// `PUT /databases/{db}/subscriptions[?id=…]` with the creation options: creates a
/// subscription (a raft command).
#[derive(Debug, Clone)]
pub struct CreateSubscriptionCommand {
    options: SubscriptionCreationOptions,
    id: Option<String>,
    raft_id: String,
    result: Option<CreateSubscriptionResult>,
}

impl CreateSubscriptionCommand {
    /// Port of `CreateSubscriptionCommand(conventions, options, id)`. `id` is the raft id of
    /// the subscription task, when it has one already (C# passes it internally).
    pub fn new(options: SubscriptionCreationOptions, id: Option<&str>) -> Self {
        Self {
            options,
            id: id.map(str::to_owned),
            raft_id: RaftIdGenerator::new_id(),
            result: None,
        }
    }
}

impl RavenCommand for CreateSubscriptionCommand {
    type Result = CreateSubscriptionResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/subscriptions", node.url, node.database);
        if let Some(id) = &self.id {
            url.push_str("?id=");
            url.push_str(&escape_data_string(id));
        }
        Ok(RavenRequest::put(url).with_body(RequestBody::json(&self.options)?))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the subscription creation result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> CreateSubscriptionResult {
        take_result(self.result, "CreateSubscriptionCommand")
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
        let options = SubscriptionCreationOptions::new().query("from Users");
        let mut command = CreateSubscriptionCommand::new(options.clone(), None);
        let request = command.create_request(&node).unwrap();
        assert_eq!(request.method, http::Method::PUT);
        assert_eq!(request.url, "http://a:8080/databases/db/subscriptions");
        match request.body {
            Some(RequestBody::Json(body)) => {
                assert!(body.starts_with(br#"{"Name":null,"Query":"from Users""#))
            }
            other => panic!("{other:?}"),
        }
        assert!(command.raft_unique_request_id().is_some());
        let with_id = CreateSubscriptionCommand::new(options, Some("a b"));
        assert_eq!(
            with_id.create_request(&node).unwrap().url,
            "http://a:8080/databases/db/subscriptions?id=a%20b"
        );
        command
            .set_response(Some(br#"{"Name":"s","RaftCommandIndex":3}"#), false)
            .unwrap();
        assert_eq!(command.into_result().name, "s");
    }
}
