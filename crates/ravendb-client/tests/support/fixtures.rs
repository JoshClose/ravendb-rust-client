//! Recording server transcripts as fixture files, for tests that check the client against
//! real server output, and reading recorded multipart bodies back.
//!
//! Nothing is written unless `RAVENDB_RECORD_FIXTURES=1` ([`RECORD_ENV`]) is set, so normal
//! test runs (and CI) leave the files alone. Files go under
//! `crates/ravendb-client/tests/fixtures/<area>/<scenario>/`.

#![allow(dead_code)] // each test binary uses a different part of the support module

use serde_json::Value;
use std::path::PathBuf;

/// Set to `1` to (re)write fixture files while the tests run.
pub const RECORD_ENV: &str = "RAVENDB_RECORD_FIXTURES";

/// Whether fixture files are being recorded.
pub fn recording() -> bool {
    std::env::var(RECORD_ENV).is_ok_and(|v| matches!(v.trim(), "1" | "true" | "yes"))
}

/// A scenario's fixture folder, written only when [`recording`].
pub struct Recorder {
    dir: PathBuf,
    enabled: bool,
}

impl Recorder {
    /// The folder `tests/fixtures/<area>/<scenario>`, emptied first when recording, so files of
    /// a previous recording that this one doesn't write don't linger.
    pub fn new(area: &str, scenario: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(area)
            .join(scenario);
        let enabled = recording();
        if enabled {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir)
                .unwrap_or_else(|e| panic!("creating {}: {e}", dir.display()));
        }
        Self { dir, enabled }
    }

    /// Writes `bytes` as they are.
    pub fn bytes(&self, file: &str, bytes: &[u8]) {
        if self.enabled {
            let path = self.dir.join(file);
            std::fs::write(&path, bytes)
                .unwrap_or_else(|e| panic!("writing {}: {e}", path.display()));
        }
    }

    /// Writes `value` as indented JSON with a final newline.
    pub fn json(&self, file: &str, value: &Value) {
        let mut text = serde_json::to_string_pretty(value).expect("JSON");
        text.push('\n');
        self.bytes(file, text.as_bytes());
    }
}

/// One part of a multipart body: its header lines (name and value) and its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// The boundary of a `multipart/…; boundary="…"` content type.
pub fn multipart_boundary(content_type: &str) -> Option<&str> {
    let (_, boundary) = content_type.split_once("boundary=")?;
    let boundary = boundary.split(';').next()?.trim();
    Some(boundary.trim_matches('"'))
}

/// Splits a multipart body as .NET's `MultipartContent` writes it (`--boundary`, the part's
/// header lines, a blank line, the content, and `\r\n--boundary--` at the end). Panics on a
/// body that isn't one.
pub fn parse_multipart(body: &[u8], boundary: &str) -> Vec<Part> {
    // With a line break in front, every part starts after the same delimiter.
    let mut data = b"\r\n".to_vec();
    data.extend_from_slice(body);
    let delimiter = format!("\r\n--{boundary}").into_bytes();
    let mut segments = Vec::new();
    let mut rest = &data[..];
    while let Some(at) = rest.windows(delimiter.len()).position(|w| w == delimiter) {
        segments.push(&rest[..at]);
        rest = &rest[at + delimiter.len()..];
    }
    assert!(
        rest.starts_with(b"--"),
        "the multipart body doesn't end with its closing delimiter"
    );
    assert!(
        segments.first().is_some_and(|preamble| preamble.is_empty()),
        "the multipart body doesn't start with its boundary"
    );
    segments[1..]
        .iter()
        .map(|segment| {
            let segment = segment
                .strip_prefix(b"\r\n")
                .expect("a line break after the boundary");
            let (head, body) = if let Some(body) = segment.strip_prefix(b"\r\n") {
                (&[][..], body)
            } else {
                let end = segment
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .expect("the end of the part's headers");
                (&segment[..end], &segment[end + 4..])
            };
            let headers = String::from_utf8(head.to_vec())
                .expect("UTF-8 headers")
                .split("\r\n")
                .filter(|line| !line.is_empty())
                .map(|line| {
                    let (name, value) = line.split_once(':').expect("a header line");
                    (name.trim().to_owned(), value.trim().to_owned())
                })
                .collect();
            Part {
                headers,
                body: body.to_vec(),
            }
        })
        .collect()
}
