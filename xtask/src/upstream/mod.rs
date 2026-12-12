//! `cargo xtask upstream …` and `cargo xtask parity`. See PLAN.md §3 and §5.
//!
//! Layout:
//! - [`config`]: `upstream.toml` and `lines.toml`
//! - [`portmap`]: the port map model and its one-entry-per-line writer
//! - [`git`], [`repo`]: the `git` CLI and the `.upstream/` clones
//! - [`lines`]: resolving every line's pin (working tree, branch, or newest tag)
//! - one module per command

use std::path::PathBuf;

use anyhow::Result;
use clap::{Args, Subcommand};

mod bump;
mod check;
mod config;
mod drift;
mod fetch;
mod git;
mod http;
mod init_map;
mod lines;
mod mark;
mod merge_forward;
mod parity;
mod portmap;
mod repo;
mod route;
mod verify;
mod version;

#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// Report new releases on any supported line, new lines, and upcoming end of support.
    ///
    /// Exit status: 0 = nothing due, 3 = something due, anything else = failure.
    Check(check::Args),
    /// Partial-clone upstream and the reference clients into .upstream/.
    Fetch(fetch::Args),
    /// Create or refresh upstream/port-map.toml for the pinned version.
    InitMap(init_map::Args),
    /// Write the sync report upstream/sync/<version>.md.
    Drift(drift::Args),
    /// Stamp port-map entries as synced to the pinned version.
    Mark(mark::Args),
    /// Move this branch's pin to a new upstream version.
    Bump(bump::Args),
    /// CI guard: the port map is consistent with the pin.
    Verify,
    /// Say which branch work on a C# file starts on.
    Route(route::Args),
    /// Merge the next older line's branch into the current branch.
    MergeForward(merge_forward::Args),
}

#[derive(Debug, Args)]
pub struct ParityArgs {
    /// Fail if PARITY.md is not up to date instead of rewriting it.
    #[arg(long)]
    pub check: bool,
}

pub fn run(cmd: Cmd) -> Result<()> {
    let ctx = Ctx::from_env();
    match cmd {
        Cmd::Check(args) => check::run(&ctx, args),
        Cmd::Fetch(args) => fetch::run(&ctx, args),
        Cmd::InitMap(args) => init_map::run(&ctx, args),
        Cmd::Drift(args) => drift::run(&ctx, args),
        Cmd::Mark(args) => mark::run(&ctx, args),
        Cmd::Bump(args) => bump::run(&ctx, args),
        Cmd::Verify => verify::run(&ctx),
        Cmd::Route(args) => route::run(&ctx, args),
        Cmd::MergeForward(args) => merge_forward::run(&ctx, args),
    }
}

pub fn parity(args: ParityArgs) -> Result<()> {
    parity::run(&Ctx::from_env(), args)
}

/// Where a command runs: the workspace root and the paths derived from it.
///
/// `XTASK_WORKSPACE_ROOT` overrides the root, so commands can be exercised on a copy of the
/// tree or on a throwaway repository.
#[derive(Debug, Clone)]
pub struct Ctx {
    pub root: PathBuf,
}

impl Ctx {
    pub fn from_env() -> Self {
        let root = std::env::var_os("XTASK_WORKSPACE_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(crate::util::workspace_root);
        Self { root }
    }

    /// A workspace-relative path written with `/`, as a native path.
    pub fn path(&self, rel: &str) -> PathBuf {
        rel.split('/')
            .fold(self.root.clone(), |p, part| p.join(part))
    }

    pub fn upstream_toml(&self) -> PathBuf {
        self.path(config::UPSTREAM_TOML)
    }

    pub fn lines_toml(&self) -> PathBuf {
        self.path(config::LINES_TOML)
    }

    pub fn port_map(&self) -> PathBuf {
        self.path(portmap::PORT_MAP)
    }

    pub fn parity_md(&self) -> PathBuf {
        self.root.join("PARITY.md")
    }

    pub fn sync_dir(&self) -> PathBuf {
        self.root.join("upstream").join("sync")
    }

    pub fn api_dir(&self) -> PathBuf {
        self.root.join("upstream").join("api")
    }

    /// `.upstream/`, the gitignored home of the upstream and reference-client clones.
    pub fn clones_dir(&self) -> PathBuf {
        self.root.join(".upstream")
    }

    /// The partial clone of `ravendb/ravendb`.
    pub fn upstream_clone(&self) -> PathBuf {
        self.clones_dir().join("ravendb")
    }
}
