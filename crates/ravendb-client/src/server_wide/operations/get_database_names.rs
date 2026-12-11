//! Port of `Raven.Client/ServerWide/Operations/GetDatabaseNamesOperation.cs`.

use super::ServerOperation;
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use serde_json::Value;

/// Lists the names of the server's databases, a page at a time.
#[derive(Debug, Clone, Copy)]
pub struct GetDatabaseNamesOperation {
    start: i32,
    page_size: i32,
}

impl GetDatabaseNamesOperation {
    /// Port of `GetDatabaseNamesOperation(start, pageSize)`.
    pub fn new(start: i32, page_size: i32) -> Self {
        Self { start, page_size }
    }
}

impl ServerOperation for GetDatabaseNamesOperation {
    type Command = GetDatabaseNamesCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<GetDatabaseNamesCommand> {
        Ok(GetDatabaseNamesCommand {
            start: self.start,
            page_size: self.page_size,
            result: None,
        })
    }
}

/// `GET /databases?start=…&pageSize=…&namesOnly=true`.
#[derive(Debug, Clone)]
pub struct GetDatabaseNamesCommand {
    start: i32,
    page_size: i32,
    result: Option<Vec<String>>,
}

impl RavenCommand for GetDatabaseNamesCommand {
    type Result = Vec<String>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases?start={}&pageSize={}&namesOnly=true",
            node.url, self.start, self.page_size
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        let json: Value = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the database names", e))?;
        let Some(names) = json.get("Databases").and_then(Value::as_array) else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            names
                .iter()
                .map(|name| match name {
                    Value::String(name) => name.clone(),
                    other => other.to_string(),
                })
                .collect(),
        );
        Ok(())
    }

    fn into_result(self) -> Vec<String> {
        take_result(self.result, "GetDatabaseNamesCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_and_reads_names() {
        let mut command = GetDatabaseNamesOperation::new(0, 20)
            .get_command(&DocumentConventions::default())
            .unwrap();
        assert_eq!(
            command
                .create_request(&ServerNode::new("http://a:8080", ""))
                .unwrap()
                .url,
            "http://a:8080/databases?start=0&pageSize=20&namesOnly=true"
        );
        assert!(matches!(
            command.set_response(Some(b"{}"), false),
            Err(Error::InvalidData { .. })
        ));
        command
            .set_response(Some(br#"{"Databases":["a","b"]}"#), false)
            .unwrap();
        assert_eq!(command.into_result(), ["a", "b"]);
    }
}
