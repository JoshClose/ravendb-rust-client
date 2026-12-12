//! Port of `Raven.Client/Documents/Commands/DeleteSubscriptionsCommand.cs`
//! (`DeleteSubscriptionCommand`).

use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, ResponseType, ServerNode};
use crate::util::RaftIdGenerator;

/// `DELETE /databases/{db}/subscriptions?taskName={name}`: deletes a subscription (a raft
/// command). C# puts the name in the URL without escaping it; so does this.
#[derive(Debug, Clone)]
pub struct DeleteSubscriptionCommand {
    name: String,
    raft_id: String,
}

impl DeleteSubscriptionCommand {
    /// Port of `DeleteSubscriptionCommand(name)`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            raft_id: RaftIdGenerator::new_id(),
        }
    }
}

impl RavenCommand for DeleteSubscriptionCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/databases/{}/subscriptions?taskName={}",
            node.url, node.database, self.name
        )))
    }

    fn into_result(self) {}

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
        let request = DeleteSubscriptionCommand::new("s1")
            .create_request(&node)
            .unwrap();
        assert_eq!(request.method, http::Method::DELETE);
        assert_eq!(
            request.url,
            "http://a:8080/databases/db/subscriptions?taskName=s1"
        );
    }
}
