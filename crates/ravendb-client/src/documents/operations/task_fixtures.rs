//! Test helpers for the ongoing-task areas (Phase 7): checks Rust commands and DTOs against
//! the fixtures in `tests/fixtures/ongoing_tasks/<area>.json`, captured from `RavenDB.Client`
//! 6.2.24 by the generator next to them.
//!
//! Each file has two sections:
//!
//! - `requests`: per case, the method, URL, headers, body and command properties of the C#
//!   command (the same format as `tests/fixtures/commands/requests.json`);
//! - `json`: per case, a DTO exactly as C# writes it (`ToJson()` or the default serializer).
//!
//! ```ignore
//! const FIXTURES: &str = include_str!("../../../../tests/fixtures/ongoing_tasks/backups.json");
//!
//! #[test]
//! fn requests_match_csharp() {
//!     let fixtures = Fixtures::new(FIXTURES);
//!     fixtures.check("delay_backup", &maintenance(DelayBackupOperation::new(5, duration)));
//!     assert_eq!(serde_json::to_string(&settings).unwrap(), fixtures.json("local_settings"));
//!     fixtures.assert_all_checked();
//! }
//! ```

#![allow(dead_code)] // Some helpers serve only some areas.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::http::{RavenCommand, ResponseType, ServerNode};
use crate::serde::format_time_span;
use crate::server_wide::operations::ServerOperation;
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::collections::BTreeSet;

/// The fixtures of one area.
pub(crate) struct Fixtures {
    requests: Map<String, Value>,
    json: Map<String, Value>,
    checked: RefCell<BTreeSet<String>>,
}

impl Fixtures {
    /// Parses a fixture file (pass its `include_str!` contents).
    pub(crate) fn new(text: &str) -> Self {
        let mut root: Map<String, Value> = serde_json::from_str(text).expect("a fixture file");
        let mut section = |name: &str| match root.remove(name) {
            Some(Value::Object(map)) => map,
            _ => Map::new(),
        };
        Self {
            requests: section("requests"),
            json: section("json"),
            checked: RefCell::default(),
        }
    }

    /// The node C# built the requests for: `http://127.0.0.1:8080`, database `db`.
    pub(crate) fn node() -> ServerNode {
        ServerNode::new("http://127.0.0.1:8080", "db")
    }

    /// Checks `command`'s request (built for [`Fixtures::node`]) against the `requests` case
    /// `case`: method, URL, headers, body, `is_read_request`, response type, selected node,
    /// timeout and whether it is a Raft command.
    pub(crate) fn check(&self, case: &str, command: &impl RavenCommand) {
        self.check_on(case, command, &Self::node());
    }

    /// [`Fixtures::check`] for a request built for another node.
    pub(crate) fn check_on(&self, case: &str, command: &impl RavenCommand, node: &ServerNode) {
        let expected = self
            .requests
            .get(case)
            .unwrap_or_else(|| panic!("no request fixture named {case}"));
        if let Some(error) = expected.get("error") {
            panic!("{case}: the C# command failed when the fixture was captured: {error}");
        }
        let request = command
            .create_request(node)
            .unwrap_or_else(|e| panic!("{case}: create_request failed: {e}"));
        assert_eq!(
            request.method.as_str(),
            expected["method"],
            "{case}: method"
        );
        assert_eq!(
            request.url,
            expected["url"].as_str().unwrap(),
            "{case}: url"
        );
        let headers: Map<String, Value> = request
            .headers
            .iter()
            .map(|(name, value)| {
                (
                    canonical_header(name.as_str()),
                    Value::String(value.to_str().unwrap().to_owned()),
                )
            })
            .collect();
        assert_eq!(
            Value::Object(headers),
            expected["headers"],
            "{case}: headers"
        );
        let body = request
            .body
            .as_ref()
            .map(|b| String::from_utf8(b.as_bytes().to_vec()).unwrap());
        assert_eq!(body.as_deref(), expected["body"].as_str(), "{case}: body");
        assert_eq!(
            command.is_read_request(),
            expected["is_read_request"],
            "{case}: is_read_request"
        );
        let response_type = match command.response_type() {
            ResponseType::Empty => "Empty",
            ResponseType::Object => "Object",
            ResponseType::Raw => "Raw",
        };
        assert_eq!(
            response_type, expected["response_type"],
            "{case}: response_type"
        );
        assert_eq!(
            command.selected_node_tag(),
            expected["selected_node_tag"].as_str(),
            "{case}: selected_node_tag"
        );
        assert_eq!(
            command.timeout().map(|t| format_time_span(&t)).as_deref(),
            expected["timeout"].as_str(),
            "{case}: timeout"
        );
        assert_eq!(
            command.raft_unique_request_id().is_some(),
            expected["raft"],
            "{case}: raft"
        );
        self.checked.borrow_mut().insert(format!("requests/{case}"));
    }

    /// The `json` case `case`: a DTO exactly as C# writes it.
    pub(crate) fn json(&self, case: &str) -> &str {
        let text = self
            .json
            .get(case)
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("no json fixture named {case}"));
        self.checked.borrow_mut().insert(format!("json/{case}"));
        text
    }

    /// Asserts that `value` serializes exactly as the `json` case `case`.
    pub(crate) fn assert_json<T: serde::Serialize>(&self, case: &str, value: &T) {
        assert_eq!(
            serde_json::to_string(value).unwrap(),
            self.json(case),
            "{case}: json"
        );
    }

    /// The C# error message recorded for a case whose command threw (for argument checks).
    pub(crate) fn error(&self, case: &str) -> &str {
        let text = self
            .requests
            .get(case)
            .and_then(|e| e.get("error"))
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("no error fixture named {case}"));
        self.checked.borrow_mut().insert(format!("requests/{case}"));
        text
    }

    /// Asserts that every case of the file was checked, so none is skipped by accident.
    pub(crate) fn assert_all_checked(&self) {
        let checked = self.checked.borrow();
        let missing: Vec<String> = self
            .requests
            .keys()
            .map(|k| format!("requests/{k}"))
            .chain(self.json.keys().map(|k| format!("json/{k}")))
            .filter(|k| !checked.contains(k))
            .collect();
        assert!(missing.is_empty(), "fixtures never checked: {missing:?}");
    }
}

fn canonical_header(name: &str) -> String {
    match name {
        "if-match" => "If-Match".to_owned(),
        "if-none-match" => "If-None-Match".to_owned(),
        "content-type" => "Content-Type".to_owned(),
        other => other.to_owned(),
    }
}

/// The command of a maintenance operation, built with the default conventions.
pub(crate) fn maintenance<O: MaintenanceOperation>(operation: O) -> O::Command {
    operation
        .get_command(&DocumentConventions::default())
        .unwrap_or_else(|e| panic!("get_command failed: {e}"))
}

/// The command of a server operation, built with the default conventions.
pub(crate) fn server<O: ServerOperation>(operation: O) -> O::Command {
    operation
        .get_command(&DocumentConventions::default())
        .unwrap_or_else(|e| panic!("get_command failed: {e}"))
}
