//! `upstream verify`: the CI guard (PLAN §5.6). The port map must describe exactly the files
//! at the pinned commit, and every entry claiming to be synced must carry the pinned blob.

use std::collections::BTreeMap;
use std::fmt;

use anyhow::{Result, bail};

use super::Ctx;
use super::config::UpstreamToml;
use super::portmap::{PortMap, Status, format_counts};
use super::repo::Upstream;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Problem {
    Unmapped(String),
    Vanished(String),
    StaleBlob {
        path: String,
        status: Status,
        blob: String,
        pinned: String,
    },
    MissingNote {
        path: String,
        status: Status,
    },
    NoRustPaths(String),
    MissingRust {
        path: String,
        rust: String,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Unmapped(p) => {
                write!(f, "unmapped upstream file (run `upstream init-map`): {p}")
            }
            Problem::Vanished(p) => {
                write!(f, "entry for a file that no longer exists upstream: {p}")
            }
            Problem::StaleBlob {
                path,
                status,
                blob,
                pinned,
            } => write!(
                f,
                "{status} entry synced against blob {} but the pin has {}: {path}",
                short(blob),
                short(pinned)
            ),
            Problem::MissingNote { path, status } => {
                write!(f, "{status} entry without a note: {path}")
            }
            Problem::NoRustPaths(p) => write!(f, "ported entry without Rust paths: {p}"),
            Problem::MissingRust { path, rust } => {
                write!(f, "Rust path {rust} does not exist (entry {path})")
            }
        }
    }
}

fn short(sha: &str) -> &str {
    if sha.is_empty() {
        "(none)"
    } else {
        &sha[..sha.len().min(10)]
    }
}

/// Checks `map` against `tree` (path → blob at the pin). `rust_exists` answers whether a Rust
/// path (relative to the workspace root) exists. Pure apart from that callback.
pub fn check(
    map: &PortMap,
    tree: &BTreeMap<String, String>,
    rust_exists: impl Fn(&str) -> bool,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    for path in tree.keys() {
        if !map.entries.contains_key(path) {
            problems.push(Problem::Unmapped(path.clone()));
        }
    }
    for (path, e) in &map.entries {
        let Some(pinned) = tree.get(path) else {
            problems.push(Problem::Vanished(path.clone()));
            continue;
        };
        if e.status.must_match_blob() && &e.blob != pinned {
            problems.push(Problem::StaleBlob {
                path: path.clone(),
                status: e.status,
                blob: e.blob.clone(),
                pinned: pinned.clone(),
            });
        }
        if e.status.needs_note() && !e.has_note() {
            problems.push(Problem::MissingNote {
                path: path.clone(),
                status: e.status,
            });
        }
        if e.status == Status::Ported && e.rust.is_empty() {
            problems.push(Problem::NoRustPaths(path.clone()));
        }
        if matches!(e.status, Status::Ported | Status::Partial | Status::Merged) {
            for r in &e.rust {
                if !rust_exists(r) {
                    problems.push(Problem::MissingRust {
                        path: path.clone(),
                        rust: r.clone(),
                    });
                }
            }
        }
    }
    problems.sort();
    problems
}

/// Runs the check for the working tree and returns the problems (used by `merge-forward`).
pub fn verify_tree(ctx: &Ctx) -> Result<(PortMap, Vec<Problem>, BTreeMap<String, String>)> {
    let upstream = UpstreamToml::load(&ctx.upstream_toml())?;
    let repo = Upstream::open(ctx)?;
    let commit = repo.require_commit(&upstream.ravendb.commit)?;
    let tree = repo.tree(&commit, &upstream.tracked_paths.mapped())?;
    let map = PortMap::load(&ctx.port_map())?;
    let problems = check(&map, &tree, |r| ctx.root.join(r).exists());
    Ok((map, problems, tree))
}

pub fn run(ctx: &Ctx) -> Result<()> {
    let upstream = UpstreamToml::load(&ctx.upstream_toml())?;
    let (map, problems, tree) = verify_tree(ctx)?;
    let stale_other = map
        .entries
        .iter()
        .filter(|(p, e)| {
            !e.status.must_match_blob()
                && e.status != Status::Todo
                && tree.get(*p).is_some_and(|b| *b != e.blob)
        })
        .count();
    println!(
        "port map vs {} ({} files): {}",
        upstream.ravendb.version,
        tree.len(),
        format_counts(&map.counts())
    );
    if stale_other > 0 {
        println!(
            "note: {stale_other} n/a or deferred entries were stamped against an older blob (allowed)"
        );
    }
    if problems.is_empty() {
        println!("verify: OK");
        return Ok(());
    }
    for p in &problems {
        println!("  {p}");
    }
    bail!("verify: {} problem(s)", problems.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::portmap::Entry;

    fn entry(status: Status, blob: &str, rust: &[&str], note: Option<&str>) -> Entry {
        Entry {
            rust: rust.iter().map(|r| (*r).to_owned()).collect(),
            status,
            blob: blob.to_owned(),
            note: note.map(str::to_owned),
        }
    }

    #[test]
    fn finds_every_kind_of_problem() {
        let tree: BTreeMap<String, String> = ["a", "b", "c", "d", "e", "f", "g", "h"]
            .iter()
            .map(|p| ((*p).to_owned(), format!("{p}1")))
            .collect();
        let mut map = PortMap::default();
        let mut put = |p: &str, e: Entry| {
            map.entries.insert(p.to_owned(), e);
        };
        put("b", entry(Status::Ported, "b0", &["exists.rs"], None)); // stale
        put("c", entry(Status::NotApplicable, "c0", &[], None)); // no note (stale blob allowed)
        put("d", entry(Status::Ported, "d1", &[], None)); // no rust paths
        put(
            "e",
            entry(Status::Partial, "e1", &["missing.rs"], Some("half")),
        ); // missing rust
        put("f", entry(Status::Todo, "old", &["missing.rs"], None)); // fine
        put("g", entry(Status::Merged, "g1", &[], Some("sync"))); // fine
        put("h", entry(Status::Deferred, "h0", &[], Some("later"))); // fine
        put("z", entry(Status::Todo, "z1", &[], None)); // vanished
        let problems = check(&map, &tree, |r| r == "exists.rs");
        assert_eq!(
            problems,
            vec![
                Problem::Unmapped("a".into()),
                Problem::Vanished("z".into()),
                Problem::StaleBlob {
                    path: "b".into(),
                    status: Status::Ported,
                    blob: "b0".into(),
                    pinned: "b1".into()
                },
                Problem::MissingNote {
                    path: "c".into(),
                    status: Status::NotApplicable
                },
                Problem::NoRustPaths("d".into()),
                Problem::MissingRust {
                    path: "e".into(),
                    rust: "missing.rs".into()
                },
            ]
        );
    }
}
