//! `upstream fetch`: partial clones of `ravendb/ravendb` and the reference clients in
//! `.upstream/` (PLAN §5.4).

use std::path::Path;

use anyhow::{Context, Result, bail};

use super::config::{REFERENCE_CLIENT_REPOS, UPSTREAM_URL, UpstreamToml};
use super::{Ctx, git};

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Upstream version (git tag) to check out. Defaults to the pinned version.
    pub version: Option<String>,
    /// Leave the test paths out of the sparse checkout (their history is still available).
    #[arg(long)]
    pub no_tests: bool,
    /// Only fetch ravendb/ravendb, not the reference clients.
    #[arg(long)]
    pub skip_reference_clients: bool,
}

pub fn run(ctx: &Ctx, args: Args) -> Result<()> {
    let upstream = UpstreamToml::load(&ctx.upstream_toml())?;
    std::fs::create_dir_all(ctx.clones_dir())
        .with_context(|| format!("creating {}", ctx.clones_dir().display()))?;

    let version = args
        .version
        .clone()
        .unwrap_or_else(|| upstream.ravendb.version.clone());
    let sparse = if args.no_tests {
        upstream.tracked_paths.mapped()
    } else {
        upstream.tracked_paths.all()
    };
    let dir = ctx.upstream_clone();
    eprintln!("==> ravendb/ravendb → {}", dir.display());
    clone_or_fetch(&ctx.clones_dir(), &dir, UPSTREAM_URL, true)?;
    let tag = format!("refs/tags/{version}");
    let commit = git::resolve_commit(&dir, &tag)?
        .with_context(|| format!("upstream has no tag {version}"))?;
    if version == upstream.ravendb.version && commit != upstream.ravendb.commit {
        eprintln!(
            "warning: tag {version} is commit {commit}, but upstream.toml pins {}",
            upstream.ravendb.commit
        );
    }
    let mut set_args = vec!["sparse-checkout", "set", "--cone"];
    set_args.extend(sparse.iter().map(String::as_str));
    git::run_inherit(&dir, &set_args)?;
    git::run_inherit(&dir, &["checkout", "--detach", "--quiet", &commit])?;
    eprintln!(
        "    checked out {version} ({})",
        &commit[..12.min(commit.len())]
    );

    if args.skip_reference_clients {
        return Ok(());
    }
    for (name, url) in REFERENCE_CLIENT_REPOS {
        let Some(pinned) = upstream.reference_clients.get(*name) else {
            eprintln!("==> {name}: not pinned in [reference_clients], skipped");
            continue;
        };
        let dir = ctx.clones_dir().join(name);
        eprintln!("==> {name} {pinned} → {}", dir.display());
        clone_or_fetch(&ctx.clones_dir(), &dir, url, false)?;
        let tag = resolve_reference_tag(&dir, pinned)?
            .with_context(|| format!("{name}: no tag matching {pinned}"))?;
        git::run_inherit(&dir, &["checkout", "--detach", "--quiet", &tag])?;
        eprintln!("    checked out {tag}");
    }
    Ok(())
}

/// Clones `url` into `dir` (blobless, no checkout; sparse when asked), or fetches if it
/// already exists. Tags are always fetched.
fn clone_or_fetch(parent: &Path, dir: &Path, url: &str, sparse: bool) -> Result<()> {
    if git::is_repo(dir) {
        git::run_inherit(dir, &["fetch", "--tags", "--force", "--prune", "origin"])?;
        return Ok(());
    }
    if dir.exists() {
        bail!(
            "{} exists but is not a git repository; remove it and retry",
            dir.display()
        );
    }
    let dest = dir.to_str().context("non-UTF-8 path")?;
    let mut args = vec![
        "clone",
        "--filter=blob:none",
        "--no-checkout",
        "--config",
        "core.longpaths=true",
    ];
    if sparse {
        args.push("--sparse");
    }
    args.extend([url, dest]);
    git::run_inherit(parent, &args)?;
    git::run_inherit(dir, &["fetch", "--tags", "--force", "origin"])
}

/// Reference clients name tags inconsistently (`7.2.10`, `v7.2.7`): try the pinned name as is,
/// then with and without a `v` prefix. Returns the full ref.
pub fn resolve_reference_tag(dir: &Path, pinned: &str) -> Result<Option<String>> {
    let bare = pinned.trim_start_matches('v');
    for candidate in [pinned.to_owned(), format!("v{bare}"), bare.to_owned()] {
        let r = format!("refs/tags/{candidate}");
        if git::resolve_commit(dir, &r)?.is_some() {
            return Ok(Some(r));
        }
    }
    Ok(None)
}
