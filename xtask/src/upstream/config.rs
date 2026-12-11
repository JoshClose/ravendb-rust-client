//! `upstream/upstream.toml` (this branch's pin, PLAN §5.1) and `upstream/lines.toml` (the
//! supported lines, PLAN §3).

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use super::version::Version;

pub const UPSTREAM_TOML: &str = "upstream/upstream.toml";
pub const LINES_TOML: &str = "upstream/lines.toml";

/// The upstream repository and the reference clients, by the names used in
/// `[reference_clients]`.
pub const UPSTREAM_URL: &str = "https://github.com/ravendb/ravendb.git";
pub const REFERENCE_CLIENT_REPOS: &[(&str, &str)] = &[
    (
        "nodejs",
        "https://github.com/ravendb/ravendb-nodejs-client.git",
    ),
    (
        "python",
        "https://github.com/ravendb/ravendb-python-client.git",
    ),
    ("java", "https://github.com/ravendb/ravendb-jvm-client.git"),
];

#[derive(Debug, Clone, Deserialize)]
pub struct UpstreamToml {
    pub ravendb: Pin,
    pub tracked_paths: TrackedPaths,
    #[serde(default)]
    pub reference_clients: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Pin {
    pub line: String,
    pub version: String,
    pub commit: String,
    #[serde(default)]
    pub synced_on: String,
    #[serde(default)]
    pub test_image: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TrackedPaths {
    pub primary: Vec<String>,
    #[serde(default)]
    pub secondary: Vec<String>,
    #[serde(default)]
    pub tests: Vec<String>,
}

impl TrackedPaths {
    /// The paths mapped in the port map: primary, then secondary.
    pub fn mapped(&self) -> Vec<String> {
        self.primary
            .iter()
            .chain(&self.secondary)
            .cloned()
            .collect()
    }

    /// Every tracked path, tests included.
    pub fn all(&self) -> Vec<String> {
        self.mapped()
            .into_iter()
            .chain(self.tests.iter().cloned())
            .collect()
    }

    /// The tracked root a repository path lives under, if any.
    pub fn root_of<'a>(&'a self, path: &str) -> Option<&'a str> {
        self.primary
            .iter()
            .chain(&self.secondary)
            .chain(&self.tests)
            .map(String::as_str)
            .find(|root| is_under(path, root))
    }
}

/// `path` is `root` itself or lies below it.
pub fn is_under(path: &str, root: &str) -> bool {
    let root = root.trim_end_matches('/');
    path == root || (path.starts_with(root) && path.as_bytes().get(root.len()) == Some(&b'/'))
}

impl UpstreamToml {
    pub fn load(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Self::parse(&text).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Self> {
        Ok(toml::from_str(text)?)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct LinesToml {
    #[serde(rename = "line", default)]
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Line {
    pub line: String,
    pub branch: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub end_of_support: String,
}

impl Line {
    pub fn version(&self) -> Version {
        Version::parse(&self.line)
    }
}

impl LinesToml {
    /// Loads the file and sorts the lines oldest first.
    pub fn load(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut parsed: Self =
            toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        parsed.lines.sort_by_key(Line::version);
        Ok(parsed)
    }

    pub fn find(&self, line: &str) -> Option<&Line> {
        self.lines.iter().find(|l| l.line == line)
    }
}

/// Replaces the string value of `key` inside `[section]` of a TOML document, keeping the rest
/// of the line (alignment, trailing comment) and the rest of the file untouched.
pub fn set_toml_string(text: &str, section: &str, key: &str, value: &str) -> Result<String> {
    let mut out = String::with_capacity(text.len() + value.len());
    let mut in_section = false;
    let mut done = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            let header = trimmed
                .split(']')
                .next()
                .unwrap_or("")
                .trim_start_matches('[')
                .trim();
            in_section = header == section;
        } else if in_section
            && !done
            && let Some(rest) = trimmed.strip_prefix(key)
            && let Some(after_eq) = rest.trim_start().strip_prefix('=')
            && let Some(new_line) = replace_first_string(line, after_eq, value)
        {
            out.push_str(&new_line);
            done = true;
            continue;
        }
        out.push_str(line);
    }
    anyhow::ensure!(done, "no string key `{key}` in section [{section}]");
    Ok(out)
}

/// Reads the string value of `key` inside `[section]`.
pub fn get_toml_string(text: &str, section: &str, key: &str) -> Option<String> {
    let doc: toml::Table = toml::from_str(text).ok()?;
    let mut node = toml::Value::Table(doc);
    for part in section.split('.') {
        node = node.get(part)?.clone();
    }
    node.get(key)?.as_str().map(str::to_owned)
}

/// Replaces the string literal of `pub const NAME: &str = "...";` in Rust source.
pub fn set_rust_const(text: &str, name: &str, value: &str) -> Result<String> {
    let needle = format!("const {name}: &str");
    let mut out = String::with_capacity(text.len() + value.len());
    let mut done = false;
    for line in text.split_inclusive('\n') {
        if !done
            && line.contains(&needle)
            && let Some(eq) = line.find('=')
            && let Some(new_line) = replace_first_string(line, &line[eq + 1..], value)
        {
            out.push_str(&new_line);
            done = true;
            continue;
        }
        out.push_str(line);
    }
    anyhow::ensure!(done, "no `const {name}: &str = \"…\"` found");
    Ok(out)
}

/// Reads the string literal of `const NAME: &str = "...";`.
pub fn get_rust_const(text: &str, name: &str) -> Option<String> {
    let needle = format!("const {name}: &str");
    let line = text.lines().find(|l| l.contains(&needle))?;
    let after = &line[line.find('=')? + 1..];
    let start = after.find('"')? + 1;
    let len = after[start..].find('"')?;
    Some(after[start..start + len].to_owned())
}

/// In `line`, replaces the first `"…"` literal found in its suffix `tail` with `value`.
fn replace_first_string(line: &str, tail: &str, value: &str) -> Option<String> {
    let tail_start = line.len() - tail.len();
    let open = tail_start + tail.find('"')?;
    let close = open + 1 + line[open + 1..].find('"')?;
    Some(format!(
        "{}\"{}\"{}",
        &line[..open],
        value,
        &line[close + 1..]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const UPSTREAM: &str = r#"# header
[ravendb]
line       = "6.2"
version    = "6.2.24"                                    # NuGet version
commit     = "b9a8"  # the tag's commit

[tracked_paths]
primary = ["src/Raven.Client"]
"#;

    #[test]
    fn set_toml_string_keeps_layout() {
        let out = set_toml_string(UPSTREAM, "ravendb", "version", "6.2.25").unwrap();
        assert!(out.contains(
            "version    = \"6.2.25\"                                    # NuGet version\n"
        ));
        assert!(out.contains("line       = \"6.2\"\n"));
        assert_eq!(
            get_toml_string(&out, "ravendb", "version").as_deref(),
            Some("6.2.25")
        );
        assert!(set_toml_string(UPSTREAM, "ravendb", "missing", "x").is_err());
        assert!(set_toml_string(UPSTREAM, "tracked_paths", "version", "x").is_err());
    }

    #[test]
    fn set_toml_string_dotted_section() {
        let text = "[package]\nname = \"x\"\n\n[package.metadata.ravendb]\n# c\nupstream-version = \"6.2.24\"\n";
        let out = set_toml_string(
            text,
            "package.metadata.ravendb",
            "upstream-version",
            "6.2.25",
        )
        .unwrap();
        assert!(out.ends_with("upstream-version = \"6.2.25\"\n"));
        assert_eq!(
            get_toml_string(&out, "package.metadata.ravendb", "upstream-version").as_deref(),
            Some("6.2.25")
        );
    }

    #[test]
    fn rust_const_roundtrip() {
        let text = "/// doc\npub const RAVENDB_CLIENT_VERSION: &str = \"6.2.24\";\n";
        let out = set_rust_const(text, "RAVENDB_CLIENT_VERSION", "6.2.25").unwrap();
        assert_eq!(
            out,
            "/// doc\npub const RAVENDB_CLIENT_VERSION: &str = \"6.2.25\";\n"
        );
        assert_eq!(
            get_rust_const(&out, "RAVENDB_CLIENT_VERSION").as_deref(),
            Some("6.2.25")
        );
        assert!(set_rust_const(text, "OTHER", "x").is_err());
    }

    #[test]
    fn under() {
        assert!(is_under("src/Raven.Client/A.cs", "src/Raven.Client"));
        assert!(is_under("src/Raven.Client", "src/Raven.Client/"));
        assert!(!is_under("src/Raven.ClientX/A.cs", "src/Raven.Client"));
    }
}
