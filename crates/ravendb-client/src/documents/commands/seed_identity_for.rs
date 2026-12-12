//! Port of `Raven.Client/Documents/Commands/SeedIdentityForCommand.cs`.

use super::next_identity_for::{ensure_is_not_null_or_empty, read_long};
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::{RaftIdGenerator, url_encode};

/// `POST /databases/{db}/identity/seed?name=…&value=…`: sets the identity `name` to `value`
/// if that is higher than its current value (or always, when forced), and returns the value
/// it now has. A Raft command.
#[derive(Debug, Clone)]
pub struct SeedIdentityForCommand {
    id: String,
    value: i64,
    forced: bool,
    raft_unique_request_id: String,
    result: Option<i64>,
}

impl SeedIdentityForCommand {
    /// Port of `SeedIdentityForCommand(id, value, forced)`.
    pub fn new(id: impl Into<String>, value: i64, forced: bool) -> Self {
        Self {
            id: id.into(),
            value,
            forced,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        }
    }
}

impl RavenCommand for SeedIdentityForCommand {
    type Result = i64;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        ensure_is_not_null_or_empty(&self.id, "_id")?;
        let mut url = format!(
            "{}/databases/{}/identity/seed?name={}&value={}",
            node.url,
            node.database,
            url_encode(&self.id),
            self.value
        );
        if self.forced {
            // C# interpolates the bool: `True`.
            url.push_str("&force=True");
        }
        Ok(RavenRequest::post(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_long(response, "NewSeedValue")?);
        Ok(())
    }

    fn into_result(self) -> i64 {
        take_result(self.result, "SeedIdentityForCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_like_csharp() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let request = SeedIdentityForCommand::new("users", 5, false)
            .create_request(&node)
            .unwrap();
        assert_eq!(request.method, http::Method::POST);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/identity/seed?name=users&value=5"
        );
        let request = SeedIdentityForCommand::new("users", 5, true)
            .create_request(&node)
            .unwrap();
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/identity/seed?name=users&value=5&force=True"
        );
    }

    #[test]
    fn reads_the_new_value() {
        let mut command = SeedIdentityForCommand::new("users", 50, false);
        command
            .set_response(Some(br#"{"NewSeedValue":50}"#), false)
            .unwrap();
        assert_eq!(command.into_result(), 50);
    }
}
