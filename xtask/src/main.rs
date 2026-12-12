//! `cargo xtask <command>`: project automation. See PLAN.md §5.4 and §8.
//!
//! Each command family lives in its own module, which owns its arguments:
//! `upstream` (sync tooling), `api` (API snapshots), `docs` (docs site),
//! `test_server` (Docker test servers). Shared helpers live in `util`.

use anyhow::Result;
use clap::{Parser, Subcommand};

mod api;
mod docs;
mod test_server;
mod upstream;
mod util;

#[derive(Debug, Parser)]
#[command(name = "xtask", about = "Project automation for ravendb-rust-client")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Upstream sync tooling (PLAN.md §5).
    #[command(subcommand)]
    Upstream(upstream::Cmd),
    /// Regenerate PARITY.md from the port map.
    Parity(upstream::ParityArgs),
    /// Extract the public API of a RavenDB.Client NuGet version to upstream/api/<version>.json.
    ApiDump(api::DumpArgs),
    /// Compare two API snapshots.
    ApiDiff(api::DiffArgs),
    /// Documentation site (PLAN.md §7).
    #[command(subcommand)]
    Docs(docs::Cmd),
    /// RavenDB test servers in Docker (PLAN.md §6).
    #[command(subcommand)]
    TestServer(test_server::Cmd),
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Upstream(cmd) => upstream::run(cmd),
        Cmd::Parity(args) => upstream::parity(args),
        Cmd::ApiDump(args) => api::dump(args),
        Cmd::ApiDiff(args) => api::diff(args),
        Cmd::Docs(cmd) => docs::run(cmd),
        Cmd::TestServer(cmd) => test_server::run(cmd),
    }
}
