//! Port of `Raven.Client/Documents/Commands/HiLoReturnCommand.cs` (returns the unused part
//! of a HiLo range when the store closes).

use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ResponseType, ServerNode};

/// `PUT /databases/{db}/hilo/return?tag=…&end=…&last=…`: gives back the ids of a HiLo range
/// that were not used, so the next range for the tag can start after the last used one. The
/// server only takes them back if no other client reserved a range since.
///
/// [`HiLoIdGenerator::return_unused_range`](crate::documents::identity::HiLoIdGenerator::return_unused_range)
/// sends it, and the store does so for every generator when it closes.
#[derive(Debug, Clone)]
pub struct HiLoReturnCommand {
    tag: String,
    last: i64,
    end: i64,
}

impl HiLoReturnCommand {
    /// Port of `HiLoReturnCommand(tag, last, end)`: `last` is the last id used and `end` the
    /// end of the range. Both must be zero or more ([`Error::InvalidArgument`] otherwise, C#'s
    /// `ArgumentOutOfRangeException`).
    pub fn new(tag: impl Into<String>, last: i64, end: i64) -> Result<Self> {
        let out_of_range = |parameter: &str| {
            Error::invalid_argument(format!(
                "Specified argument was out of the range of valid values. (Parameter '{parameter}')"
            ))
        };
        if last < 0 {
            return Err(out_of_range("last"));
        }
        if end < 0 {
            return Err(out_of_range("end"));
        }
        Ok(Self {
            tag: tag.into(),
            last,
            end,
        })
    }
}

impl RavenCommand for HiLoReturnCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        // C# appends the tag without escaping it.
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/hilo/return?tag={}&end={}&last={}",
            node.url, node.database, self.tag, self.end, self.last
        )))
    }

    fn into_result(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    // The URLs and errors come from RavenDB.Client 6.2.24 (tools/fixture-generator).
    #[test]
    fn builds_the_url_like_csharp() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/conventions/hilo_commands.json"
        );
        let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let node = ServerNode::new(
            fixture["node_url"].as_str().unwrap(),
            fixture["database"].as_str().unwrap(),
        );
        let cases = fixture["return"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let command = HiLoReturnCommand::new(
                case["tag"].as_str().unwrap(),
                case["last"].as_i64().unwrap(),
                case["end"].as_i64().unwrap(),
            );
            if let Some(error) = case["error"].as_str() {
                let message = error
                    .strip_prefix("System.ArgumentOutOfRangeException: ")
                    .unwrap();
                assert!(matches!(
                    command,
                    Err(Error::InvalidArgument { message: ref m }) if m == message
                ));
                continue;
            }
            let command = command.unwrap();
            assert!(!command.is_read_request());
            let request = command.create_request(&node).unwrap();
            assert_eq!(request.method.as_str(), case["method"].as_str().unwrap());
            assert_eq!(request.url, case["url"].as_str().unwrap());
        }
    }
}
