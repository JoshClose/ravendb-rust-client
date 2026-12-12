//! `upstream/port-map.toml`: one entry per upstream file under the mapped tracked paths
//! (PLAN §5.2). Each entry is a single line and the file is sorted by path, so merges between
//! line branches stay clean.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

pub const PORT_MAP: &str = "upstream/port-map.toml";

const HEADER: &str = "\
# The port map: every upstream file under the mapped tracked paths (PLAN.md §5.2).
# Created and refreshed by `cargo xtask upstream init-map`; blobs are stamped by
# `cargo xtask upstream mark`. Edit `rust`, `status` and `note` by hand; never edit `blob`.
#
# status: todo | ported | partial | merged | n/a | deferred
#         (partial, deferred and n/a need a note; merged = covered by another file's port,
#          usually the async counterpart)
# blob:   git blob SHA this entry was last synced against
";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
pub enum Status {
    #[serde(rename = "todo")]
    Todo,
    #[serde(rename = "ported")]
    Ported,
    #[serde(rename = "partial")]
    Partial,
    #[serde(rename = "merged")]
    Merged,
    #[serde(rename = "n/a")]
    NotApplicable,
    #[serde(rename = "deferred")]
    Deferred,
}

impl Status {
    pub const ALL: [Status; 6] = [
        Status::Todo,
        Status::Ported,
        Status::Partial,
        Status::Merged,
        Status::NotApplicable,
        Status::Deferred,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Todo => "todo",
            Status::Ported => "ported",
            Status::Partial => "partial",
            Status::Merged => "merged",
            Status::NotApplicable => "n/a",
            Status::Deferred => "deferred",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|st| st.as_str() == s)
    }

    /// Counts toward parity: (ported + merged + n/a) / total.
    pub fn is_done(self) -> bool {
        matches!(
            self,
            Status::Ported | Status::Merged | Status::NotApplicable
        )
    }

    /// Must carry the pinned blob (`upstream verify`).
    pub fn must_match_blob(self) -> bool {
        matches!(self, Status::Ported | Status::Partial | Status::Merged)
    }

    /// Must carry a note.
    pub fn needs_note(self) -> bool {
        matches!(
            self,
            Status::Partial | Status::Deferred | Status::NotApplicable
        )
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Status {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        Self::parse(s).ok_or_else(|| {
            let all: Vec<&str> = Self::ALL.iter().map(|s| s.as_str()).collect();
            format!("unknown status `{s}` (expected one of {})", all.join(", "))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    #[serde(default)]
    pub rust: Vec<String>,
    pub status: Status,
    #[serde(default)]
    pub blob: String,
    #[serde(default)]
    pub note: Option<String>,
}

impl Entry {
    pub fn todo(blob: &str) -> Self {
        Self {
            rust: Vec::new(),
            status: Status::Todo,
            blob: blob.to_owned(),
            note: None,
        }
    }

    pub fn has_note(&self) -> bool {
        self.note.as_deref().is_some_and(|n| !n.trim().is_empty())
    }
}

/// The whole map, keyed (and therefore sorted) by upstream path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PortMap {
    pub entries: BTreeMap<String, Entry>,
}

impl PortMap {
    pub fn parse(text: &str) -> Result<Self> {
        let entries: BTreeMap<String, Entry> = toml::from_str(text)?;
        Ok(Self { entries })
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| {
            format!(
                "reading {} (run `cargo xtask upstream init-map` to create it)",
                path.display()
            )
        })?;
        Self::parse(&text).with_context(|| format!("parsing {}", path.display()))
    }

    /// Loads the map, or an empty one if the file doesn't exist yet.
    pub fn load_or_default(path: &Path) -> Result<Self> {
        if path.exists() {
            Self::load(path)
        } else {
            Ok(Self::default())
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.render()).with_context(|| format!("writing {}", path.display()))
    }

    /// The canonical text: a fixed header, then one inline table per line, sorted by path.
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(HEADER.len() + self.entries.len() * 160);
        out.push_str(HEADER);
        out.push('\n');
        for (path, e) in &self.entries {
            let rust: Vec<String> = e.rust.iter().map(|r| quote(r)).collect();
            let _ = write!(
                out,
                "{} = {{ rust = [{}], status = {}, blob = {}",
                quote(path),
                rust.join(", "),
                quote(e.status.as_str()),
                quote(&e.blob)
            );
            if let Some(note) = &e.note {
                let _ = write!(out, ", note = {}", quote(note));
            }
            out.push_str(" }\n");
        }
        out
    }

    pub fn counts(&self) -> BTreeMap<Status, usize> {
        let mut counts: BTreeMap<Status, usize> = Status::ALL.iter().map(|s| (*s, 0)).collect();
        for e in self.entries.values() {
            *counts.entry(e.status).or_default() += 1;
        }
        counts
    }
}

/// A TOML basic string.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One-line status counts, e.g. `todo 900 · n/a 120 · merged 40`.
pub fn format_counts(counts: &BTreeMap<Status, usize>) -> String {
    Status::ALL
        .iter()
        .filter_map(|s| {
            counts
                .get(s)
                .filter(|n| **n > 0)
                .map(|n| format!("{s} {n}"))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_and_parse_roundtrip() {
        let mut map = PortMap::default();
        map.entries.insert("src/B.cs".into(), Entry::todo("bbb"));
        map.entries.insert(
            "src/A \"q\".cs".into(),
            Entry {
                rust: vec!["crates/x/src/a.rs".into(), "crates/x/src/b.rs".into()],
                status: Status::NotApplicable,
                blob: "aaa".into(),
                note: Some("LINQ provider\\with \"quotes\"".into()),
            },
        );
        let text = map.render();
        let body: Vec<&str> = text.lines().filter(|l| l.starts_with('"')).collect();
        assert_eq!(body.len(), 2);
        assert!(body[0].starts_with("\"src/A \\\"q\\\".cs\" = { rust = [\"crates/x/src/a.rs\", \"crates/x/src/b.rs\"], status = \"n/a\""));
        assert_eq!(
            body[1],
            "\"src/B.cs\" = { rust = [], status = \"todo\", blob = \"bbb\" }"
        );
        assert_eq!(PortMap::parse(&text).unwrap(), map);
    }

    #[test]
    fn rejects_unknown_status_and_fields() {
        assert!(PortMap::parse("\"a\" = { status = \"done\" }").is_err());
        assert!(PortMap::parse("\"a\" = { status = \"todo\", extra = 1 }").is_err());
        let m = PortMap::parse("\"a\" = { status = \"todo\" }").unwrap();
        assert_eq!(m.entries["a"], Entry::todo(""));
    }

    #[test]
    fn status_rules() {
        assert!(
            Status::NotApplicable.is_done() && Status::Merged.is_done() && Status::Ported.is_done()
        );
        assert!(
            !Status::Partial.is_done() && !Status::Todo.is_done() && !Status::Deferred.is_done()
        );
        assert_eq!("n/a".parse::<Status>().unwrap(), Status::NotApplicable);
        assert!("na".parse::<Status>().is_err());
    }
}
