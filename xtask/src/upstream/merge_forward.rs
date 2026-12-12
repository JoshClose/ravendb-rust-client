//! `merge-forward`: merge the next older line's branch into the current one and resolve the
//! per-line files by fixed rules (PLAN §3, §5.8).
//!
//! 1. `git merge --no-ff --no-commit <older branch>`.
//! 2. Files that belong to one line keep the target's version: [`KEEP_OURS`] whole, and the
//!    values in [`super::bump::PIN_FILES`], which include the crate version and the internal
//!    dependency versions (conflicts limited to those lines are resolved to ours; the values
//!    are then restored).
//! 3. The port map is merged by [`merge_port_maps`].
//! 4. PARITY.md is regenerated, then `upstream verify` and the tests run.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail};

use super::bump::{PIN_FILES, Slot, read_slot, write_slot};
use super::config::{LinesToml, UPSTREAM_TOML, UpstreamToml};
use super::portmap::{PORT_MAP, PortMap, Status};
use super::repo::Upstream;
use super::version::Version;
use super::{Ctx, ParityArgs, git, parity, verify};

#[derive(Debug, clap::Args)]
pub struct Args {
    /// The branch to merge (default: the next older line's branch in lines.toml).
    #[arg(long)]
    pub from: Option<String>,
    /// Commit the merge when no conflicts remain (default: leave it staged for review).
    #[arg(long)]
    pub commit: bool,
    /// Don't run `cargo test --workspace` after the merge.
    #[arg(long)]
    pub skip_tests: bool,
}

/// Files kept whole from the target branch.
pub const KEEP_OURS: &[&str] = &[UPSTREAM_TOML, "CHANGELOG.md"];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct MergeStats {
    /// Incoming entries taken (the file is identical in both lines).
    pub taken: usize,
    /// Target entries kept.
    pub kept: usize,
    /// Incoming entries that would regress a synced target entry to `todo`, kept as ours.
    pub kept_over_todo: usize,
    /// Incoming-only entries for files that differ or don't exist at the target pin.
    pub dropped: Vec<String>,
}

/// The port-map merge rule (PLAN §5.8): take the incoming entry only when its blob equals the
/// file's blob at the target's pinned commit (the file is identical in both lines); otherwise
/// keep the target's entry. One refinement: an incoming `todo` never replaces a target entry
/// that is further along, so a merge can't un-port anything.
pub fn merge_port_maps(
    ours: &PortMap,
    theirs: &PortMap,
    target_tree: &BTreeMap<String, String>,
) -> (PortMap, MergeStats) {
    let mut merged = PortMap::default();
    let mut stats = MergeStats::default();
    let keys: BTreeSet<&String> = ours.entries.keys().chain(theirs.entries.keys()).collect();
    for key in keys {
        let identical = |blob: &str| target_tree.get(key).is_some_and(|t| t == blob);
        match (ours.entries.get(key), theirs.entries.get(key)) {
            (Some(o), Some(t)) => {
                if identical(&t.blob) && !(t.status == Status::Todo && o.status != Status::Todo) {
                    if o != t {
                        stats.taken += 1;
                    } else {
                        stats.kept += 1;
                    }
                    merged.entries.insert(key.clone(), t.clone());
                } else {
                    if identical(&t.blob) {
                        stats.kept_over_todo += 1;
                    } else {
                        stats.kept += 1;
                    }
                    merged.entries.insert(key.clone(), o.clone());
                }
            }
            (Some(o), None) => {
                stats.kept += 1;
                merged.entries.insert(key.clone(), o.clone());
            }
            (None, Some(t)) => {
                if identical(&t.blob) {
                    stats.taken += 1;
                    merged.entries.insert(key.clone(), t.clone());
                } else {
                    stats.dropped.push(key.clone());
                }
            }
            (None, None) => unreachable!("key comes from one of the maps"),
        }
    }
    (merged, stats)
}

/// Resolves conflict hunks to ours when they only conflict in per-line values: either every line
/// on both sides satisfies `line_owned` (or is blank), or the sides have the same lines apart
/// from pairs that both satisfy it. The second case matters because git joins conflicts that
/// are a few lines apart into one hunk, taking the unchanged lines between them along.
/// Returns the new text and the number of hunks left unresolved. Handles diff3 markers.
pub fn resolve_hunks(text: &str, line_owned: impl Fn(&str) -> bool) -> (String, usize) {
    #[derive(PartialEq)]
    enum State {
        Normal,
        Ours,
        Base,
        Theirs,
    }
    let mut out = String::with_capacity(text.len());
    let mut unresolved = 0;
    let mut state = State::Normal;
    let (mut raw, mut ours, mut sides_owned) = (String::new(), String::new(), true);
    let (mut ours_lines, mut theirs_lines): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let same_but_owned = |o: &[String], t: &[String]| {
        o.len() == t.len()
            && o.iter()
                .zip(t)
                .all(|(a, b)| a == b || (line_owned(a) && line_owned(b)))
    };
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        match state {
            State::Normal if bare.starts_with("<<<<<<<") => {
                state = State::Ours;
                raw = line.to_owned();
                ours.clear();
                ours_lines.clear();
                theirs_lines.clear();
                sides_owned = true;
            }
            State::Normal => out.push_str(line),
            State::Ours | State::Base | State::Theirs => {
                raw.push_str(line);
                if state == State::Ours && bare.starts_with("|||||||") {
                    state = State::Base;
                } else if (state == State::Ours || state == State::Base) && bare == "=======" {
                    state = State::Theirs;
                } else if state == State::Theirs && bare.starts_with(">>>>>>>") {
                    if sides_owned || same_but_owned(&ours_lines, &theirs_lines) {
                        out.push_str(&ours);
                    } else {
                        out.push_str(&raw);
                        unresolved += 1;
                    }
                    state = State::Normal;
                } else if state != State::Base {
                    if !(bare.trim().is_empty() || line_owned(bare)) {
                        sides_owned = false;
                    }
                    if state == State::Ours {
                        ours.push_str(line);
                        ours_lines.push(bare.to_owned());
                    } else {
                        theirs_lines.push(bare.to_owned());
                    }
                }
            }
        }
    }
    if state != State::Normal {
        out.push_str(&raw);
        unresolved += 1;
    }
    (out, unresolved)
}

/// Does `line` hold the value of `slot`?
fn holds_slot(line: &str, slot: Slot) -> bool {
    match slot {
        Slot::Toml { key, .. } => line
            .trim_start()
            .strip_prefix(key)
            .is_some_and(|rest| rest.trim_start().starts_with('=')),
        Slot::RustConst { name } => line.contains(&format!("const {name}: &str")),
    }
}

/// Every per-line value slot, grouped by file.
fn line_owned_slots() -> BTreeMap<&'static str, Vec<Slot>> {
    let mut by_file: BTreeMap<&str, Vec<Slot>> = BTreeMap::new();
    for (file, slot, _) in PIN_FILES {
        by_file.entry(file).or_default().push(*slot);
    }
    by_file
}

fn unmerged(ctx: &Ctx) -> Result<Vec<String>> {
    Ok(
        git::run(&ctx.root, &["diff", "--name-only", "--diff-filter=U"])?
            .lines()
            .map(str::to_owned)
            .collect(),
    )
}

pub fn run(ctx: &Ctx, args: Args) -> Result<()> {
    let root = &ctx.root;
    if !git::is_repo(root) {
        bail!("{} is not a git repository", root.display());
    }
    let dirty = git::run(root, &["status", "--porcelain", "--untracked-files=no"])?;
    if !dirty.trim().is_empty() {
        bail!("the working tree has uncommitted changes; commit or stash them first:\n{dirty}");
    }
    if git::resolve_commit(root, "MERGE_HEAD")?.is_some() {
        bail!("a merge is already in progress");
    }
    let upstream = UpstreamToml::load(&ctx.upstream_toml())?;
    let lines_toml = LinesToml::load(&ctx.lines_toml())?;
    let current = Version::parse(&upstream.ravendb.line);
    let from = match args.from.clone() {
        Some(b) => b,
        None => lines_toml
            .lines
            .iter()
            .filter(|l| l.version() < current)
            .max_by_key(|l| l.version())
            .map(|l| l.branch.clone())
            .with_context(|| {
                format!(
                    "no line older than {} in lines.toml; nothing to merge forward",
                    upstream.ravendb.line
                )
            })?,
    };
    git::resolve_commit(root, &from)?.with_context(|| format!("branch {from} does not exist"))?;
    let head = git::run(root, &["rev-parse", "--abbrev-ref", "HEAD"])?
        .trim()
        .to_owned();
    println!(
        "merging {from} into {head} (line {})",
        upstream.ravendb.line
    );

    // The target's per-line values, before the merge touches anything.
    let slots = line_owned_slots();
    let mut ours_values: BTreeMap<&str, Vec<(Slot, String)>> = BTreeMap::new();
    for (file, file_slots) in &slots {
        if let Some(text) = git::show_file(root, "HEAD", file)? {
            let vals = file_slots
                .iter()
                .filter_map(|s| read_slot(&text, *s).map(|v| (*s, v)))
                .collect();
            ours_values.insert(file, vals);
        }
    }

    let merge = git::output(root, &["merge", "--no-ff", "--no-commit", &from])?;
    let merge_out = String::from_utf8_lossy(&merge.stdout);
    if merge_out.contains("Already up to date") {
        println!("{from} is already merged; nothing to do");
        return Ok(());
    }
    if git::resolve_commit(root, "MERGE_HEAD")?.is_none() {
        bail!(
            "git merge failed:\n{}{}",
            merge_out,
            String::from_utf8_lossy(&merge.stderr)
        );
    }

    // 1. Whole files that belong to the target line.
    for file in KEEP_OURS {
        if git::show_file(root, "HEAD", file)?.is_some() {
            git::run(root, &["checkout", "HEAD", "--", file])?;
            println!("  kept {head}'s {file}");
        }
    }

    // 2. Per-line values inside shared files.
    for (file, file_slots) in &slots {
        if KEEP_OURS.contains(file) {
            continue;
        }
        let path = root.join(file);
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let (mut text, left) =
            resolve_hunks(&text, |l| file_slots.iter().any(|s| holds_slot(l, *s)));
        for (slot, value) in ours_values.get(file).into_iter().flatten() {
            if let Ok(t) = write_slot(&text, *slot, value) {
                text = t;
            }
        }
        std::fs::write(&path, &text)?;
        if left == 0 {
            git::run(root, &["add", "--", file])?;
            println!("  kept {head}'s per-line values in {file}");
        } else {
            println!("  {file}: {left} conflict(s) outside the per-line values; resolve by hand");
        }
    }

    // 3. The port map.
    let ours_map = git::show_file(root, "HEAD", PORT_MAP)?;
    let theirs_map = git::show_file(root, &from, PORT_MAP)?;
    if let (Some(o), Some(t)) = (&ours_map, &theirs_map) {
        let repo = Upstream::open(ctx)?;
        let commit = repo.require_commit(&upstream.ravendb.commit)?;
        let tree = repo.tree(&commit, &upstream.tracked_paths.mapped())?;
        let (merged, stats) = merge_port_maps(&PortMap::parse(o)?, &PortMap::parse(t)?, &tree);
        merged.save(&ctx.port_map())?;
        git::run(root, &["add", "--", PORT_MAP])?;
        println!(
            "  port map: {} incoming entries taken (identical files), {} kept, {} incoming todo kept as ours, {} incoming-only dropped",
            stats.taken,
            stats.kept,
            stats.kept_over_todo,
            stats.dropped.len()
        );
    } else if ours_map.is_some() {
        git::run(root, &["checkout", "HEAD", "--", PORT_MAP])?;
    }

    // 4. PARITY.md, then verify and tests.
    if ctx.port_map().exists() {
        parity::run(ctx, ParityArgs { check: false })?;
        git::run(root, &["add", "--", "PARITY.md"])?;
    }
    let conflicts = unmerged(ctx)?;
    let verify_ok = match verify::verify_tree(ctx) {
        Ok((_, problems, _)) if problems.is_empty() => {
            println!("upstream verify: OK");
            true
        }
        Ok((_, problems, _)) => {
            println!("upstream verify: {} problem(s)", problems.len());
            for p in problems.iter().take(50) {
                println!("  {p}");
            }
            false
        }
        Err(e) => {
            println!("upstream verify could not run: {e:#}");
            false
        }
    };
    let tests_ok = if args.skip_tests || !conflicts.is_empty() {
        true
    } else {
        println!("running cargo test --workspace");
        std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
            .args(["test", "--workspace"])
            .current_dir(root)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };

    if !conflicts.is_empty() {
        println!("unresolved conflicts (fix, `git add`, then `git commit --no-edit`):");
        for c in &conflicts {
            println!("  {c}");
        }
        bail!("merge-forward left {} conflict(s)", conflicts.len());
    }
    if args.commit && verify_ok && tests_ok {
        git::run(root, &["commit", "--no-edit"])?;
        println!("committed the merge of {from} into {head}");
    } else {
        println!("merge staged; review it, then `git commit --no-edit` (or `git merge --abort`)");
    }
    if !verify_ok || !tests_ok {
        bail!(
            "merge-forward finished with failing checks (verify ok: {verify_ok}, tests ok: {tests_ok})"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::portmap::Entry;
    use std::path::Path;

    fn e(status: Status, blob: &str, rust: &[&str]) -> Entry {
        Entry {
            rust: rust.iter().map(|r| (*r).to_owned()).collect(),
            status,
            blob: blob.into(),
            note: (status == Status::NotApplicable).then(|| "n".into()),
        }
    }

    fn map(entries: &[(&str, Entry)]) -> PortMap {
        PortMap {
            entries: entries
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        }
    }

    #[test]
    fn port_map_merge_rule() {
        let tree: BTreeMap<String, String> = [
            ("same", "s"),
            ("differs", "d72"),
            ("new72", "n"),
            ("both_ported", "b"),
            ("their_todo", "t"),
        ]
        .iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect();
        let ours = map(&[
            ("same", e(Status::Todo, "s", &[])),
            ("differs", e(Status::Todo, "d72", &[])),
            ("new72", e(Status::Todo, "n", &[])),
            ("both_ported", e(Status::Ported, "b", &["a.rs"])),
            ("their_todo", e(Status::Ported, "t", &["t.rs"])),
        ]);
        let theirs = map(&[
            ("same", e(Status::Ported, "s", &["same.rs"])),
            ("differs", e(Status::Ported, "d62", &["d.rs"])),
            ("both_ported", e(Status::Ported, "b", &["b.rs"])),
            ("their_todo", e(Status::Todo, "t", &[])),
            ("gone_in_72", e(Status::Ported, "g", &["g.rs"])),
        ]);
        let (m, stats) = merge_port_maps(&ours, &theirs, &tree);
        assert_eq!(
            m.entries["same"], theirs.entries["same"],
            "identical file: incoming entry"
        );
        assert_eq!(
            m.entries["differs"], ours.entries["differs"],
            "different file: target entry"
        );
        assert_eq!(
            m.entries["new72"], ours.entries["new72"],
            "target-only entry stays"
        );
        assert_eq!(
            m.entries["both_ported"].rust,
            ["b.rs"],
            "identical file: incoming wins"
        );
        assert_eq!(
            m.entries["their_todo"], ours.entries["their_todo"],
            "never regress to todo"
        );
        assert!(!m.entries.contains_key("gone_in_72"));
        assert_eq!(
            stats,
            MergeStats {
                taken: 2,
                kept: 2,
                kept_over_todo: 1,
                dropped: vec!["gone_in_72".into()]
            }
        );
        // Merging a map with itself changes nothing.
        let (same, _) = merge_port_maps(&ours, &ours, &tree);
        assert_eq!(same, ours);
    }

    #[test]
    fn resolves_only_line_owned_hunks() {
        let text = "[workspace.package]\n<<<<<<< HEAD\nversion = \"7.2.0-alpha.0\"\n=======\nversion = \"6.2.0-alpha.1\"\n>>>>>>> v6.2\nedition = \"2024\"\n<<<<<<< HEAD\nmembers = [\"a\"]\n||||||| base\nmembers = []\n=======\nmembers = [\"b\"]\n>>>>>>> v6.2\n";
        let slot = Slot::Toml {
            section: "workspace.package",
            key: "version",
        };
        let (out, left) = resolve_hunks(text, |l| holds_slot(l, slot));
        assert_eq!(left, 1);
        assert!(out.starts_with("[workspace.package]\nversion = \"7.2.0-alpha.0\"\nedition = \"2024\"\n<<<<<<< HEAD\nmembers = [\"a\"]\n||||||| base\n"));
        assert!(out.ends_with(">>>>>>> v6.2\n"));
        let (clean, none) = resolve_hunks("a\nb\n", |_| false);
        assert_eq!((clean.as_str(), none), ("a\nb\n", 0));

        // Two version conflicts git joined into one hunk, with shared lines between them.
        let joined = "[a]\n<<<<<<< HEAD\nversion = \"7.2.0\"\n\n[b]\npath = \"b\"\nversion = \"7.2.0\"\n=======\nversion = \"6.2.1\"\n\n[b]\npath = \"b\"\nversion = \"6.2.1\"\n>>>>>>> v6.2\nend\n";
        let (out, left) = resolve_hunks(joined, |l| holds_slot(l, slot));
        assert_eq!(left, 0);
        assert_eq!(
            out,
            "[a]\nversion = \"7.2.0\"\n\n[b]\npath = \"b\"\nversion = \"7.2.0\"\nend\n"
        );
        // A shared line that differs too is left for a person.
        let differs = joined.replacen("path = \"b\"", "path = \"c\"", 1);
        assert_eq!(resolve_hunks(&differs, |l| holds_slot(l, slot)).1, 1);
    }

    fn sh(dir: &Path, args: &[&str]) -> String {
        git::run(dir, args).unwrap_or_else(|e| panic!("{e:#}"))
    }

    fn write(dir: &Path, file: &str, text: &str) {
        let p = dir.join(file);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn init_repo(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        sh(dir, &["init", "-q", "-b", "main"]);
        for (k, v) in [
            ("user.name", "t"),
            ("user.email", "t@example.invalid"),
            ("core.autocrlf", "false"),
            ("commit.gpgsign", "false"),
        ] {
            sh(dir, &["config", k, v]);
        }
    }

    /// A root manifest whose crate version and internal dependency versions are `version`, and
    /// a shared setting (`lint`) a few lines away from them.
    fn root_manifest(version: &str, lint: &str) -> String {
        format!(
            "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"{version}\"\nedition = \"2024\"\n\n[workspace.dependencies.ravendb-client]\npath = \"crates/ravendb-client\"\nversion = \"{version}\"\n\n[workspace.dependencies.ravendb-client-derive]\npath = \"crates/ravendb-client-derive\"\nversion = \"{version}\"\n\n[workspace.lints.clippy]\n# Shared between the lines.\n#\nlint = \"{lint}\"\n"
        )
    }

    fn upstream_toml(line: &str, version: &str, commit: &str) -> String {
        format!(
            "[ravendb]\nline       = \"{line}\"\nversion    = \"{version}\"\ncommit     = \"{commit}\"\nsynced_on  = \"2026-12-11\"\ntest_image = \"img:{version}\"\n\n[tracked_paths]\nprimary   = [\"src/Raven.Client\"]\nsecondary = []\ntests     = []\n"
        )
    }

    /// End to end in throwaway repositories: a fake upstream with tags 6.2.1 and 7.2.1, and a
    /// project with branches v6.2 and v7.2.
    #[test]
    fn merge_forward_end_to_end() {
        let base = std::env::temp_dir().join(format!("xtask-merge-forward-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("project");
        let up = root.join(".upstream").join("ravendb");

        // Fake upstream.
        init_repo(&up);
        write(&up, "src/Raven.Client/Shared.cs", "class Shared {}\n");
        write(
            &up,
            "src/Raven.Client/Diff.cs",
            "class Diff { /* 6.2 */ }\n",
        );
        sh(&up, &["add", "-A"]);
        sh(&up, &["commit", "-q", "-m", "6.2.1"]);
        sh(&up, &["tag", "6.2.1"]);
        write(
            &up,
            "src/Raven.Client/Diff.cs",
            "class Diff { /* 7.2 */ }\n",
        );
        write(&up, "src/Raven.Client/AI/New.cs", "class New {}\n");
        sh(&up, &["add", "-A"]);
        sh(&up, &["commit", "-q", "-m", "7.2.1"]);
        sh(&up, &["tag", "7.2.1"]);
        let c62 = sh(&up, &["rev-parse", "6.2.1^{commit}"]).trim().to_owned();
        let c72 = sh(&up, &["rev-parse", "7.2.1^{commit}"]).trim().to_owned();
        let blob = |rev: &str, p: &str| git::blob_at(&up, rev, p).unwrap().unwrap();
        let (shared, diff62, diff72, new72) = (
            blob("6.2.1", "src/Raven.Client/Shared.cs"),
            blob("6.2.1", "src/Raven.Client/Diff.cs"),
            blob("7.2.1", "src/Raven.Client/Diff.cs"),
            blob("7.2.1", "src/Raven.Client/AI/New.cs"),
        );
        assert_eq!(shared, blob("7.2.1", "src/Raven.Client/Shared.cs"));

        // Project, branch v6.2.
        init_repo(&root);
        let ctx = Ctx { root: root.clone() };
        let lines = "[[line]]\nline = \"6.2\"\nbranch = \"v6.2\"\n\n[[line]]\nline = \"7.2\"\nbranch = \"v7.2\"\n";
        let entry = |p: &str, e: Entry| (p.to_owned(), e);
        let save_map = |entries: Vec<(String, Entry)>| {
            PortMap {
                entries: entries.into_iter().collect(),
            }
            .save(&ctx.port_map())
            .unwrap();
        };
        write(&root, ".gitignore", "/.upstream\n");
        write(&root, "upstream/lines.toml", lines);
        write(
            &root,
            "upstream/upstream.toml",
            &upstream_toml("6.2", "6.2.1", &c62),
        );
        write(&root, "Cargo.toml", &root_manifest("6.2.0-alpha.0", "a"));
        write(
            &root,
            "crates/ravendb-client/Cargo.toml",
            "[package]\nname = \"ravendb-client\"\n\n[package.metadata.ravendb]\nupstream-version = \"6.2.1\"\n",
        );
        write(
            &root,
            "crates/ravendb-client/src/lib.rs",
            "pub const RAVENDB_CLIENT_VERSION: &str = \"6.2.1\";\n",
        );
        write(&root, "CHANGELOG.md", "# Changelog\n");
        save_map(vec![
            entry("src/Raven.Client/Shared.cs", Entry::todo(&shared)),
            entry("src/Raven.Client/Diff.cs", Entry::todo(&diff62)),
        ]);
        sh(&root, &["checkout", "-q", "-b", "v6.2"]);
        sh(&root, &["add", "-A"]);
        sh(&root, &["commit", "-q", "-m", "skeleton"]);

        // Branch v7.2 from it, pinned to 7.2.1.
        sh(&root, &["checkout", "-q", "-b", "v7.2"]);
        write(
            &root,
            "upstream/upstream.toml",
            &upstream_toml("7.2", "7.2.1", &c72),
        );
        write(&root, "Cargo.toml", &root_manifest("7.2.0-alpha.0", "a"));
        write(
            &root,
            "crates/ravendb-client/Cargo.toml",
            "[package]\nname = \"ravendb-client\"\n\n[package.metadata.ravendb]\nupstream-version = \"7.2.1\"\n",
        );
        write(
            &root,
            "crates/ravendb-client/src/lib.rs",
            "pub const RAVENDB_CLIENT_VERSION: &str = \"7.2.1\";\n",
        );
        write(&root, "CHANGELOG.md", "# Changelog\n\n## 7.2.0-alpha.0\n");
        save_map(vec![
            entry("src/Raven.Client/AI/New.cs", Entry::todo(&new72)),
            entry("src/Raven.Client/Diff.cs", Entry::todo(&diff72)),
            entry("src/Raven.Client/Shared.cs", Entry::todo(&shared)),
        ]);
        sh(&root, &["add", "-A"]);
        sh(&root, &["commit", "-q", "-m", "pin 7.2.1"]);

        // Port two files on v6.2 and bump its crate version.
        sh(&root, &["checkout", "-q", "v6.2"]);
        write(&root, "crates/ravendb-client/src/shared.rs", "// shared\n");
        write(
            &root,
            "crates/ravendb-client/src/diff.rs",
            "// diff, 6.2 form\n",
        );
        // A shared change beside the per-line version changes.
        write(&root, "Cargo.toml", &root_manifest("6.2.0-alpha.1", "b"));
        write(&root, "CHANGELOG.md", "# Changelog\n\n## 6.2.0-alpha.1\n");
        let ported = |blob: &str, rust: &str| Entry {
            rust: vec![rust.to_owned()],
            status: Status::Ported,
            blob: blob.to_owned(),
            note: None,
        };
        save_map(vec![
            entry(
                "src/Raven.Client/Shared.cs",
                ported(&shared, "crates/ravendb-client/src/shared.rs"),
            ),
            entry(
                "src/Raven.Client/Diff.cs",
                ported(&diff62, "crates/ravendb-client/src/diff.rs"),
            ),
        ]);
        sh(&root, &["add", "-A"]);
        sh(&root, &["commit", "-q", "-m", "port Shared and Diff"]);

        // Merge forward.
        sh(&root, &["checkout", "-q", "v7.2"]);
        run(
            &ctx,
            Args {
                from: None,
                commit: true,
                skip_tests: true,
            },
        )
        .unwrap();

        assert!(
            git::resolve_commit(&root, "MERGE_HEAD").unwrap().is_none(),
            "merge committed"
        );
        let parents = sh(&root, &["rev-list", "--parents", "-n", "1", "HEAD"]);
        assert_eq!(parents.split_whitespace().count(), 3, "a merge commit");
        let m = PortMap::load(&ctx.port_map()).unwrap();
        assert_eq!(
            m.entries["src/Raven.Client/Shared.cs"].status,
            Status::Ported
        );
        assert_eq!(m.entries["src/Raven.Client/Diff.cs"], Entry::todo(&diff72));
        assert_eq!(m.entries["src/Raven.Client/AI/New.cs"], Entry::todo(&new72));
        let read = |f: &str| std::fs::read_to_string(root.join(f)).unwrap();
        assert_eq!(
            read("Cargo.toml"),
            root_manifest("7.2.0-alpha.0", "b"),
            "v7.2's crate and internal dependency versions, v6.2's shared change"
        );
        assert_eq!(read("CHANGELOG.md"), "# Changelog\n\n## 7.2.0-alpha.0\n");
        assert_eq!(
            UpstreamToml::load(&ctx.upstream_toml())
                .unwrap()
                .ravendb
                .version,
            "7.2.1"
        );
        assert!(read("crates/ravendb-client/src/lib.rs").contains("\"7.2.1\""));
        assert!(root.join("crates/ravendb-client/src/shared.rs").exists());
        assert!(read("PARITY.md").contains("**1 of 3 files done (33.3 %).**"));
        assert!(
            sh(&root, &["status", "--porcelain", "--untracked-files=no"])
                .trim()
                .is_empty()
        );

        // A second run has nothing to do.
        run(
            &ctx,
            Args {
                from: None,
                commit: true,
                skip_tests: true,
            },
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }
}
