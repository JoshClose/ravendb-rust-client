//! Port of `Raven.Client/Documents/Commands/NextIdentityForCommand.cs`.

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::{RaftIdGenerator, url_encode};
use serde_json::Value;

/// `POST /databases/{db}/identity/next?name=…`: increments the identity `name` and returns
/// its new value. A Raft command, broadcast to the other nodes if the chosen one is down.
#[derive(Debug, Clone)]
pub struct NextIdentityForCommand {
    id: String,
    raft_unique_request_id: String,
    result: Option<i64>,
}

impl NextIdentityForCommand {
    /// Port of `NextIdentityForCommand(id)`; `id` is the identity name, such as `users`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        }
    }
}

/// Port of `RavenCommand.EnsureIsNotNullOrEmpty`.
pub(crate) fn ensure_is_not_null_or_empty(value: &str, name: &str) -> Result<()> {
    if value.is_empty() {
        return Err(Error::invalid_argument(format!(
            "{name} cannot be null or empty"
        )));
    }
    Ok(())
}

/// Reads a `long` property of an object response, failing like C#'s `ThrowInvalidResponse`.
pub(crate) fn read_long(response: Option<&[u8]>, property: &str) -> Result<i64> {
    let Some(response) = response else {
        return Err(Error::invalid_response());
    };
    let json: Value =
        serde_json::from_slice(response).map_err(|e| Error::deserialization("the response", e))?;
    json.get(property)
        .and_then(Value::as_i64)
        .ok_or_else(Error::invalid_response)
}

impl RavenCommand for NextIdentityForCommand {
    type Result = i64;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        ensure_is_not_null_or_empty(&self.id, "_id")?;
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/identity/next?name={}",
            node.url,
            node.database,
            url_encode(&self.id)
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_long(response, "NewIdentityValue")?);
        Ok(())
    }

    fn into_result(self) -> i64 {
        take_result(self.result, "NextIdentityForCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }

    /// Port of `IBroadcast.PrepareToBroadcast`: a copy with the same Raft request id.
    fn prepare_to_broadcast(&self) -> Option<Self> {
        Some(Self {
            id: self.id.clone(),
            raft_unique_request_id: self.raft_unique_request_id.clone(),
            result: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_like_csharp() {
        let command = NextIdentityForCommand::new("users|/ é");
        let request = command
            .create_request(&ServerNode::new("http://127.0.0.1:8080", "db"))
            .unwrap();
        assert_eq!(request.method, http::Method::POST);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/identity/next?name=users%7C%2F+%C3%A9"
        );
        assert!(request.body.is_none());
        let copy = command.prepare_to_broadcast().unwrap();
        assert_eq!(
            copy.raft_unique_request_id(),
            command.raft_unique_request_id()
        );
        assert!(
            NextIdentityForCommand::new("")
                .create_request(&ServerNode::new("http://a", "db"))
                .is_err()
        );
    }

    #[test]
    fn reads_the_new_value() {
        let mut command = NextIdentityForCommand::new("users");
        command
            .set_response(Some(br#"{"NewIdentityValue":3}"#), false)
            .unwrap();
        assert_eq!(command.into_result(), 3);
        let mut command = NextIdentityForCommand::new("users");
        assert!(command.set_response(Some(b"{}"), false).is_err());
        assert!(command.set_response(None, false).is_err());
    }
}
