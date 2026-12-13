//! Recording server transcripts as fixture files, for unit tests that check the client against
//! real server output.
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
