//! Port of `Raven.Client/Documents/Commands/DropSubscriptionConnectionCommand.cs`.

use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ResponseType, ServerNode};
use crate::util::escape_data_string;

/// `POST /databases/{db}/subscriptions/drop?name=…[&id=…][&workerId=…]`: closes the
/// connections of a subscription, or of one worker.
#[derive(Debug, Clone)]
pub struct DropSubscriptionConnectionCommand {
    name: Option<String>,
    subscription_task_id: Option<i64>,
    worker_id: Option<String>,
}

impl DropSubscriptionConnectionCommand {
    /// Port of `DropSubscriptionConnectionCommand(name)`: closes every connection of the
    /// subscription.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            subscription_task_id: None,
            worker_id: None,
        }
    }

    /// Port of `DropSubscriptionConnectionCommand(name, workerId)` (internal in C#): closes
    /// the connection of one worker. Fails like C# when `worker_id` is empty.
    pub fn for_worker(name: impl Into<String>, worker_id: impl Into<String>) -> Result<Self> {
        let worker_id = worker_id.into();
        if worker_id.is_empty() {
            return Err(Error::invalid_argument("workerId can't be null or empty"));
        }
        Ok(Self {
            worker_id: Some(worker_id),
            ..Self::new(name)
        })
    }

    /// Port of `DropSubscriptionConnectionCommand(name, subscriptionTaskId, workerId)`
    /// (internal in C#).
    pub fn for_task(
        name: Option<&str>,
        subscription_task_id: Option<i64>,
        worker_id: impl Into<String>,
    ) -> Result<Self> {
        let worker_id = worker_id.into();
        if worker_id.is_empty() {
            return Err(Error::invalid_argument("workerId can't be null or empty"));
        }
        Ok(Self {
            name: name.map(str::to_owned),
            subscription_task_id,
            worker_id: Some(worker_id),
        })
    }
}

impl RavenCommand for DropSubscriptionConnectionCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/subscriptions/drop",
            node.url, node.database
        );
        let id = self
            .subscription_task_id
            .map(|id| id.to_string())
            .unwrap_or_default();
        match self.name.as_deref().filter(|n| !n.is_empty()) {
            Some(name) if self.subscription_task_id.is_some() => {
                url.push_str(&format!("?name={}&id={id}", escape_data_string(name)));
            }
            Some(name) => url.push_str(&format!("?name={}", escape_data_string(name))),
            None => url.push_str(&format!("?id={id}")),
        }
        if let Some(worker_id) = self.worker_id.as_deref().filter(|w| !w.is_empty()) {
            url.push_str(&format!("&workerId={}", escape_data_string(worker_id)));
        }
        Ok(RavenRequest::post(url))
    }

    fn into_result(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_like_csharp() {
        let node = ServerNode::new("http://a:8080", "db");
        let base = "http://a:8080/databases/db/subscriptions/drop";
        assert_eq!(
            DropSubscriptionConnectionCommand::new("my sub")
                .create_request(&node)
                .unwrap()
                .url,
            format!("{base}?name=my%20sub")
        );
        assert_eq!(
            DropSubscriptionConnectionCommand::for_worker("s", "w-1")
                .unwrap()
                .create_request(&node)
                .unwrap()
                .url,
            format!("{base}?name=s&workerId=w-1")
        );
        assert_eq!(
            DropSubscriptionConnectionCommand::for_task(Some("s"), Some(4), "w")
                .unwrap()
                .create_request(&node)
                .unwrap()
                .url,
            format!("{base}?name=s&id=4&workerId=w")
        );
        assert_eq!(
            DropSubscriptionConnectionCommand::for_task(None, Some(4), "w")
                .unwrap()
                .create_request(&node)
                .unwrap()
                .url,
            format!("{base}?id=4&workerId=w")
        );
        assert!(DropSubscriptionConnectionCommand::for_worker("s", "").is_err());
    }
}
