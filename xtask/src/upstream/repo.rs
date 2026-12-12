//! The partial clone of `ravendb/ravendb` in `.upstream/ravendb`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::config::UPSTREAM_URL;
use super::version::Version;
use super::{Ctx, git};

pub struct Upstream {
    pub dir: PathBuf,
}

impl Upstream {
    /// The clone, or an error telling the user to run `fetch`.
    pub fn open(ctx: &Ctx) -> Result<Self> {
        let dir = ctx.upstream_clone();
        if !git::is_repo(&dir) {
            bail!(
                "no upstream clone at {}; run `cargo xtask upstream fetch` first",
                dir.display()
            );
        }
        Ok(Self { dir })
    }

    /// The clone if it exists.
    pub fn try_open(ctx: &Ctx) -> Option<Self> {
        Self::open(ctx).ok()
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// The commit of a release tag (tags are named exactly like the version).
    pub fn tag_commit(&self, version: &str) -> Result<String> {
        git::resolve_commit(&self.dir, &format!("refs/tags/{version}"))?.with_context(|| {
            format!(
                "tag {version} is not in {}; run `cargo xtask upstream fetch` (or check the version)",
                self.dir.display()
            )
        })
    }

    /// Checks that `commit` is present (it is after a fetch of the pinned tag).
    pub fn require_commit(&self, commit: &str) -> Result<String> {
        git::resolve_commit(&self.dir, commit)?.with_context(|| {
            format!(
                "commit {commit} is not in {}; run `cargo xtask upstream fetch`",
                self.dir.display()
            )
        })
    }

    /// path → blob for every file under `paths` at `rev`.
    pub fn tree(&self, rev: &str, paths: &[String]) -> Result<BTreeMap<String, String>> {
        git::ls_tree(&self.dir, rev, paths)
    }

    /// Every stable release tag in the clone.
    pub fn stable_tags(&self) -> Result<Vec<Version>> {
        let out = git::run(&self.dir, &["tag", "--list"])?;
        Ok(stable_versions(out.lines()))
    }
}

/// Stable release tags, from the clone when there is one, otherwise from `git ls-remote`.
pub fn stable_tags(ctx: &Ctx) -> Result<Vec<Version>> {
    if let Some(up) = Upstream::try_open(ctx) {
        return up.stable_tags();
    }
    let out = git::run(&ctx.root, &["ls-remote", "--tags", "--refs", UPSTREAM_URL])?;
    Ok(stable_versions(out.lines().filter_map(|l| {
        l.split('\t').nth(1)?.strip_prefix("refs/tags/")
    })))
}

/// The commit a release tag points to, from the clone or else `git ls-remote`.
pub fn tag_commit(ctx: &Ctx, version: &str) -> Result<String> {
    if let Some(up) = Upstream::try_open(ctx)
        && let Ok(commit) = up.tag_commit(version)
    {
        return Ok(commit);
    }
    let tag = format!("refs/tags/{version}");
    let peeled = format!("{tag}^{{}}");
    let out = git::run(&ctx.root, &["ls-remote", UPSTREAM_URL, &tag, &peeled])?;
    let mut direct = None;
    for line in out.lines() {
        let Some((sha, name)) = line.split_once('\t') else {
            continue;
        };
        if name == peeled {
            return Ok(sha.to_owned());
        }
        if name == tag {
            direct = Some(sha.to_owned());
        }
    }
    direct.with_context(|| format!("upstream has no tag {version}"))
}

/// Tag names that are stable versions (`6.2.24`), parsed, sorted ascending.
fn stable_versions<'a>(names: impl Iterator<Item = &'a str>) -> Vec<Version> {
    let mut v: Vec<Version> = names
        .map(str::trim)
        .filter(|n| {
            n.split('.').count() == 3
                && n.split('.')
                    .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(Version::parse)
        .collect();
    v.sort();
    v.dedup();
    v
}

/// The newest stable release of a line (`7.2` → `7.2.11`).
pub fn newest_in_line<'a>(tags: &'a [Version], line: &str) -> Option<&'a Version> {
    tags.iter().filter(|v| v.line() == line).max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_tag_filter() {
        let tags = stable_versions(
            [
                "6.2.24",
                "7.2.11",
                "7.2.9",
                "v7.2.7",
                "7.2.11-rc-1",
                "4.0.0.0",
                "nightly",
                "6.2.3",
            ]
            .into_iter(),
        );
        let names: Vec<String> = tags.iter().map(ToString::to_string).collect();
        assert_eq!(names, ["6.2.3", "6.2.24", "7.2.9", "7.2.11"]);
        assert_eq!(newest_in_line(&tags, "7.2").unwrap().to_string(), "7.2.11");
        assert!(newest_in_line(&tags, "8.0").is_none());
    }
}
