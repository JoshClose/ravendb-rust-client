//! Test support: checks Rust commands against requests captured from the C# client.
//!
//! Each area of the document operations has its own file of captured requests in
//! `tests/fixtures/commands/` (written by the generator next to it, one area per file, so
//! areas don't share a file). A test module loads its file with [`Fixtures::new`], checks
//! every case with [`Fixtures::check`] and ends with [`Fixtures::assert_all_checked`], so a
//! case added to the generator without a check fails.

use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::{MaintenanceOperation, Operation};
use crate::http::{HttpCache, RavenCommand, RequestBody, ResponseType, ServerNode};
use crate::serde::format_time_span;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::sync::Mutex;

/// The captured requests of one area.
pub(crate) struct Fixtures {
    cases: Map<String, Value>,
    checked: Mutex<BTreeSet<String>>,
}

impl Fixtures {
    /// Parses a captured file (`include_str!` of `tests/fixtures/commands/requests_*.json`).
    pub(crate) fn new(json: &str) -> Self {
        Self {
            cases: serde_json::from_str(json).expect("a captured requests file"),
            checked: Mutex::default(),
        }
    }

    /// The captured case, for tests that look at more than [`check`](Self::check) does.
    pub(crate) fn case(&self, case: &str) -> &Value {
        self.cases
            .get(case)
            .unwrap_or_else(|| panic!("no fixture named {case}"))
    }

    /// Marks a case as checked without building a request: for cases where C# fails before
    /// sending (the fixture holds the error) and the Rust check is elsewhere.
    #[allow(dead_code)] // Not every area has such cases.
    pub(crate) fn mark_checked(&self, case: &str) {
        let _ = self.case(case);
        self.checked.lock().unwrap().insert(case.to_owned());
    }

    /// Builds `command`'s request for `node` and compares it with the captured case: method,
    /// URL, headers, body (a multipart boundary becomes `BOUNDARY`), `is_read_request`,
    /// `response_type`, `selected_node_tag`, `timeout` and whether it is a Raft command.
    pub(crate) fn check(&self, case: &str, command: &impl RavenCommand, node: &ServerNode) {
        let expected = self.case(case);
        assert!(
            expected.get("error").is_none(),
            "{case}: C# failed to build the request: {}",
            expected["error"]
        );
        let request = command
            .create_request(node)
            .unwrap_or_else(|e| panic!("{case}: {e}"));

        let boundary = request
            .headers
            .get("Content-Type")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split("boundary=").nth(1))
            .map(|v| v.trim_matches('"').to_owned());
        let fix = |text: String| match &boundary {
            Some(boundary) => text.replace(boundary.as_str(), "BOUNDARY"),
            None => text,
        };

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
                    Value::String(fix(value.to_str().unwrap().to_owned())),
                )
            })
            .collect();
        // .NET computes `Content-Length` for multipart forms; reqwest sets it when sending.
        let mut expected_headers = expected["headers"].as_object().cloned().unwrap_or_default();
        expected_headers.remove("Content-Length");
        assert_eq!(
            Value::Object(headers),
            Value::Object(expected_headers),
            "{case}: headers"
        );
        let body = request.body.as_ref().map(|b| match b {
            RequestBody::Stream(_) => "<stream>".to_owned(),
            _ => fix(String::from_utf8_lossy(b.as_bytes()).into_owned()),
        });
        let expected_body = expected["body"].as_str();
        if body.as_deref() != Some("<stream>") {
            assert_eq!(body.as_deref(), expected_body, "{case}: body");
        } else {
            assert!(expected_body.is_some(), "{case}: body");
        }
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
        self.checked.lock().unwrap().insert(case.to_owned());
    }

    /// Fails if a captured case was not checked.
    pub(crate) fn assert_all_checked(&self) {
        let checked = self.checked.lock().unwrap();
        let missing: Vec<_> = self
            .cases
            .keys()
            .filter(|case| !checked.contains(*case))
            .collect();
        assert!(missing.is_empty(), "fixtures without a check: {missing:?}");
    }
}

fn canonical_header(name: &str) -> String {
    match name {
        "if-match" => "If-Match".to_owned(),
        "if-none-match" => "If-None-Match".to_owned(),
        "content-type" => "Content-Type".to_owned(),
        "range" => "Range".to_owned(),
        other => other.to_owned(),
    }
}

/// The node the fixtures were captured with (`http://127.0.0.1:8080`, database `db`).
pub(crate) fn node() -> ServerNode {
    ServerNode::new("http://127.0.0.1:8080", "db")
}

/// The default conventions (the generator turns HTTP compression off, which only affects
/// how the executor sends bodies).
pub(crate) fn conventions() -> DocumentConventions {
    DocumentConventions::default()
}

/// The command of a maintenance operation.
pub(crate) fn maintenance<O: MaintenanceOperation>(operation: O) -> O::Command {
    operation.get_command(&conventions()).unwrap()
}

/// The command of a document operation.
pub(crate) fn operation<O: Operation>(operation: O) -> O::Command {
    let store = DocumentStore::builder()
        .urls(["http://127.0.0.1:8080"])
        .database("db")
        .initialize()
        .unwrap();
    operation
        .get_command(&store, &conventions(), &HttpCache::new(1024 * 1024))
        .unwrap()
}
