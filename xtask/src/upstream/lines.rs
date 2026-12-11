//! Each supported line's pin (PLAN §3). The current checkout's line comes from the working
//! tree's `upstream.toml`; another line's from `git show <branch>:upstream/upstream.toml` when
//! that branch has one, and otherwise from the newest stable upstream tag of the line.

use std::fmt;

use anyhow::Result;

use super::config::{Line, LinesToml, UPSTREAM_TOML, UpstreamToml};
use super::version::Version;
use super::{Ctx, git, repo};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinSource {
    WorkingTree,
    Branch(String),
    NewestTag,
    Unknown,
}

impl fmt::Display for PinSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PinSource::WorkingTree => f.write_str("working tree upstream.toml"),
            PinSource::Branch(b) => write!(f, "{b}:upstream/upstream.toml"),
            PinSource::NewestTag => {
                f.write_str("newest stable tag of the line (branch has no upstream.toml)")
            }
            PinSource::Unknown => f.write_str("unknown"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LinePin {
    pub line: Line,
    pub version: Option<Version>,
    /// Known for working-tree and branch pins; resolve from the tag otherwise.
    pub commit: Option<String>,
    pub source: PinSource,
}

/// The `upstream.toml` committed on a branch (local, else `origin/<branch>`), if any.
pub fn branch_upstream_toml(ctx: &Ctx, branch: &str) -> Result<Option<(String, UpstreamToml)>> {
    if !git::is_repo(&ctx.root) {
        return Ok(None);
    }
    for rev in [branch.to_owned(), format!("origin/{branch}")] {
        if let Some(text) = git::show_file(&ctx.root, &rev, UPSTREAM_TOML)?
            && let Ok(parsed) = UpstreamToml::parse(&text)
        {
            return Ok(Some((rev, parsed)));
        }
    }
    Ok(None)
}

/// Resolves every line's pin. `tags` is consulted only for lines whose branch has no pin.
pub fn resolve(ctx: &Ctx, upstream: &UpstreamToml, lines: &LinesToml) -> Result<Vec<LinePin>> {
    let mut tags: Option<Vec<Version>> = None;
    let mut out = Vec::new();
    for line in &lines.lines {
        if line.line == upstream.ravendb.line {
            out.push(LinePin {
                line: line.clone(),
                version: Some(Version::parse(&upstream.ravendb.version)),
                commit: Some(upstream.ravendb.commit.clone()),
                source: PinSource::WorkingTree,
            });
            continue;
        }
        if let Some((rev, other)) = branch_upstream_toml(ctx, &line.branch)? {
            out.push(LinePin {
                line: line.clone(),
                version: Some(Version::parse(&other.ravendb.version)),
                commit: Some(other.ravendb.commit.clone()),
                source: PinSource::Branch(rev),
            });
            continue;
        }
        if tags.is_none() {
            tags = Some(repo::stable_tags(ctx)?);
        }
        let newest = tags
            .as_deref()
            .and_then(|t| repo::newest_in_line(t, &line.line))
            .cloned();
        out.push(LinePin {
            line: line.clone(),
            source: if newest.is_some() {
                PinSource::NewestTag
            } else {
                PinSource::Unknown
            },
            version: newest,
            commit: None,
        });
    }
    Ok(out)
}
