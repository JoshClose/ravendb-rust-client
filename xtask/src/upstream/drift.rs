//! `upstream drift <version>`: the sync report `upstream/sync/<version>.md` (PLAN §5.4), comparing
//! the pinned version with `<version>`.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Context, Result};
use globset::{GlobBuilder, GlobMatcher};

use super::config::{LinesToml, UpstreamToml};
use super::fetch::resolve_reference_tag;
use super::portmap::{Entry, PortMap, Status};
use super::repo::Upstream;
use super::version::{Date, Version};
use super::{Ctx, git, http, lines};

#[derive(Debug, clap::Args)]
pub struct Args {
    /// The upstream version to compare the pin with, e.g. 6.2.25.
    pub version: String,
    /// Write the report here instead of upstream/sync/<version>.md.
    #[arg(long)]
    pub output: Option<PathBuf>,
    /// Diffs longer than this many lines are collapsed in <details>.
    #[arg(long, default_value_t = 40)]
    pub collapse_after: usize,
    /// Diffs longer than this many lines are truncated.
    #[arg(long, default_value_t = 400)]
    pub max_diff_lines: usize,
    /// Don't query Docker Hub for the matching test image.
    #[arg(long)]
    pub offline: bool,
}

/// Files whose changes deserve a closer look (PLAN §5.4).
const SENSITIVE: &[(&str, &str)] = &[
    (
        "**/Constants.cs",
        "constants shared with the server: headers, metadata keys, defaults",
    ),
    (
        "**/ServerWide/Tcp/**",
        "TCP protocol versions and negotiation (subscriptions, replication)",
    ),
    (
        "**/Exceptions/**",
        "exception types: check the ExceptionDispatcher mapping and the Error enum",
    ),
    (
        "**/Documents/Conventions/**",
        "convention defaults: ids, collection names, interop with .NET apps",
    ),
];

fn sensitive_matchers() -> Result<Vec<(GlobMatcher, &'static str, &'static str)>> {
    SENSITIVE
        .iter()
        .map(|(p, why)| {
            Ok((
                GlobBuilder::new(p)
                    .literal_separator(true)
                    .build()?
                    .compile_matcher(),
                *p,
                *why,
            ))
        })
        .collect()
}

/// Splits `git diff` output into per-file chunks keyed by path.
pub fn split_diff(diff: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut current: Option<(String, String)> = None;
    for line in diff.split_inclusive('\n') {
        if let Some(rest) = line.strip_prefix("diff --git a/") {
            if let Some((p, body)) = current.take() {
                out.insert(p, body);
            }
            // "<P> b/<P>": without renames both halves are the same path.
            let rest = rest.trim_end_matches(['\n', '\r']);
            let path = if rest.len() >= 3 && (rest.len() - 3) % 2 == 0 {
                rest[..(rest.len() - 3) / 2].to_owned()
            } else {
                rest.split(" b/").next().unwrap_or(rest).to_owned()
            };
            current = Some((path, String::new()));
        }
        if let Some((_, body)) = current.as_mut() {
            body.push_str(line);
        }
    }
    if let Some((p, body)) = current {
        out.insert(p, body);
    }
    out
}

/// A fenced diff, collapsed when long and truncated when very long.
pub fn render_diff(diff: &str, collapse_after: usize, max_lines: usize, hint: &str) -> String {
    let lines: Vec<&str> = diff.lines().collect();
    let shown = &lines[..lines.len().min(max_lines)];
    let mut longest_ticks = 0;
    for l in shown {
        let mut run = 0;
        for c in l.chars() {
            run = if c == '`' { run + 1 } else { 0 };
            longest_ticks = longest_ticks.max(run);
        }
    }
    let fence = "`".repeat((longest_ticks + 1).max(3));
    let mut body = format!("{fence}diff\n{}\n{fence}\n", shown.join("\n"));
    if lines.len() > max_lines {
        let _ = writeln!(
            body,
            "\n… {} more lines; full diff: `{hint}`",
            lines.len() - max_lines
        );
    }
    if lines.len() > collapse_after {
        format!(
            "<details><summary>diff ({} lines)</summary>\n\n{body}\n</details>\n",
            lines.len()
        )
    } else {
        body
    }
}

fn entry_line(e: Option<&Entry>) -> String {
    match e {
        None => "not in the port map".to_owned(),
        Some(e) => {
            let rust = if e.rust.is_empty() {
                "no Rust files yet".to_owned()
            } else {
                e.rust
                    .iter()
                    .map(|r| format!("`{r}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let note = e
                .note
                .as_deref()
                .map(|n| format!(" · note: {n}"))
                .unwrap_or_default();
            format!("status **{}** · {rust}{note}", e.status)
        }
    }
}

fn kind(status: char) -> &'static str {
    match status {
        'A' => "added",
        'D' => "deleted",
        'M' => "modified",
        'T' => "type changed",
        _ => "changed",
    }
}

/// Commits in `range` touching `paths`, newest first: (sha, subject, files).
fn commits_with_files(
    dir: &std::path::Path,
    range: &str,
    paths: &[String],
) -> Result<Vec<(String, String, Vec<String>)>> {
    let mut args = vec![
        "log",
        "--no-merges",
        "--name-only",
        "--format=%x01%H%x09%s",
        range,
        "--",
    ];
    args.extend(paths.iter().map(String::as_str));
    let out = git::run_lossy(dir, &args)?;
    let mut commits = Vec::new();
    for chunk in out.split('\u{1}').filter(|c| !c.trim().is_empty()) {
        let mut it = chunk.lines();
        let Some(head) = it.next() else { continue };
        let (sha, subject) = head.split_once('\t').unwrap_or((head, ""));
        let files = it
            .filter(|l| !l.trim().is_empty())
            .map(str::to_owned)
            .collect();
        commits.push((sha.to_owned(), subject.to_owned(), files));
    }
    Ok(commits)
}

pub fn run(ctx: &Ctx, args: Args) -> Result<()> {
    let upstream = UpstreamToml::load(&ctx.upstream_toml())?;
    let lines_toml = LinesToml::load(&ctx.lines_toml())?;
    let map = PortMap::load_or_default(&ctx.port_map())?;
    let repo = Upstream::open(ctx)?;
    let pin = upstream.ravendb.version.clone();
    let from = repo.require_commit(&upstream.ravendb.commit)?;
    let to = repo.tag_commit(&args.version)?;
    let mapped = upstream.tracked_paths.mapped();
    let dir = repo.path();

    let changes = git::diff_name_status(dir, &from, &to, &mapped)?;
    let tests = git::diff_name_status(dir, &from, &to, &upstream.tracked_paths.tests)?;
    let mut diff_args = vec![
        "diff",
        "--no-renames",
        "--no-color",
        from.as_str(),
        to.as_str(),
        "--",
    ];
    diff_args.extend(mapped.iter().map(String::as_str));
    let diffs = split_diff(&git::run_lossy(dir, &diff_args)?);
    let range = format!("{from}..{to}");
    let mut count_args = vec!["rev-list", "--count", range.as_str(), "--"];
    count_args.extend(mapped.iter().map(String::as_str));
    let commit_count = git::run(dir, &count_args)?.trim().to_owned();

    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Sync report: RavenDB.Client {pin} → {}\n",
        args.version
    );
    let _ = writeln!(
        out,
        "Generated by `cargo xtask upstream drift {}` on {}, for line {} (branch `{}`).",
        args.version,
        Date::today(),
        upstream.ravendb.line,
        lines_toml
            .find(&upstream.ravendb.line)
            .map(|l| l.branch.as_str())
            .unwrap_or("?")
    );
    let _ = writeln!(
        out,
        "Pinned: {pin} (synced on {}, test image `{}`).",
        upstream.ravendb.synced_on, upstream.ravendb.test_image
    );
    let _ = writeln!(
        out,
        "Upstream range: `{}` ({pin}) → `{}` ({}), {commit_count} commits touching the mapped paths.\n",
        &from[..10],
        &to[..10],
        args.version
    );
    if Version::parse(&args.version).line() != upstream.ravendb.line {
        let _ = writeln!(
            out,
            "> **Cross-line comparison**: {} is not on line {}. Use this for planning only; a line's sync stays within its line.\n",
            args.version, upstream.ravendb.line
        );
    }

    let count = |c: char| changes.iter().filter(|(s, _)| *s == c).count();
    let modified = changes
        .iter()
        .filter(|(s, _)| *s != 'A' && *s != 'D')
        .count();
    let mut touched_status: BTreeMap<Status, usize> = BTreeMap::new();
    for (s, p) in &changes {
        if *s != 'A'
            && let Some(e) = map.entries.get(p)
        {
            *touched_status.entry(e.status).or_default() += 1;
        }
    }
    out.push_str("## Summary\n\n| What | Files |\n|---|---:|\n");
    let _ = writeln!(
        out,
        "| Changed | {modified} |\n| Added | {} |\n| Deleted | {} |\n| Changed tests | {} |\n",
        count('A'),
        count('D'),
        tests.len()
    );
    if !touched_status.is_empty() {
        let parts: Vec<String> = touched_status
            .iter()
            .map(|(s, n)| format!("{s} {n}"))
            .collect();
        let _ = writeln!(
            out,
            "Port-map status of the changed and deleted files: {}.\n",
            parts.join(", ")
        );
    }
    if changes.is_empty() {
        out.push_str(
            "No mapped upstream file changed: this release only needs `upstream bump`.\n\n",
        );
    }

    // Sensitive files.
    let matchers = sensitive_matchers()?;
    let mut warnings = Vec::new();
    for (s, p) in &changes {
        for (m, pat, why) in &matchers {
            if m.is_match(p) {
                warnings.push(format!("- `{p}` ({}), matches `{pat}`: {why}", kind(*s)));
            }
        }
    }
    out.push_str("## Warnings: sensitive files\n\n");
    if warnings.is_empty() {
        out.push_str("None.\n\n");
    } else {
        out.push_str(&warnings.join("\n"));
        out.push_str("\n\n");
    }

    // API surface.
    out.push_str("## API surface\n\n");
    out.push_str(&api_section(ctx, &pin, &args.version));
    out.push('\n');

    // Docker image.
    out.push_str("## Test image\n\n");
    if args.offline {
        out.push_str("Not checked (`--offline`).\n\n");
    } else {
        match http::docker_tags(&args.version) {
            Ok(tags) => match http::pick_test_image(&args.version, &tags) {
                Some(img) => {
                    let _ = writeln!(out, "Available: `{img}`.\n");
                }
                None => {
                    let _ = writeln!(
                        out,
                        "**No `ravendb/ravendb:{}-ubuntu.*-x64` image on Docker Hub yet**; `upstream bump` needs one (or `--image`).\n",
                        args.version
                    );
                }
            },
            Err(e) => {
                let _ = writeln!(out, "Could not query Docker Hub: {e:#}\n");
            }
        }
    }

    // Already ported on an older line (PLAN §5.8).
    out.push_str("## Already ported on an older line\n\n");
    let mut early: BTreeMap<String, Vec<String>> = BTreeMap::new(); // file → labels
    let current = Version::parse(&upstream.ravendb.line);
    let older: Vec<_> = lines_toml
        .lines
        .iter()
        .filter(|l| l.version() < current)
        .collect();
    if older.is_empty() {
        let _ = writeln!(
            out,
            "No line is older than {}, so nothing can have been ported early.\n",
            upstream.ravendb.line
        );
    } else {
        let range_commits = commits_with_files(dir, &range, &mapped)?;
        for line in older {
            let Some((rev, other)) = lines::branch_upstream_toml(ctx, &line.branch)? else {
                let _ = writeln!(
                    out,
                    "- Line {}: skipped; branch `{}` has no `upstream/upstream.toml` yet.",
                    line.line, line.branch
                );
                continue;
            };
            let Some(other_pin) = git::resolve_commit(dir, &other.ravendb.commit)? else {
                let _ = writeln!(
                    out,
                    "- Line {}: skipped; its pin {} is not in the clone (run `upstream fetch`).",
                    line.line, other.ravendb.version
                );
                continue;
            };
            let reach = git::run(dir, &["rev-list", &other_pin, &format!("^{from}")])?;
            let reachable: HashSet<&str> = reach.lines().collect();
            let hits: Vec<_> = range_commits
                .iter()
                .filter(|(sha, _, _)| reachable.contains(sha.as_str()))
                .collect();
            let label = format!(
                "already ported on `{}` (in {})",
                line.branch, other.ravendb.version
            );
            let _ = writeln!(
                out,
                "Line {} (pin {} from `{rev}`): {} of the range's commits are already in it.\n",
                line.line,
                other.ravendb.version,
                hits.len()
            );
            for (sha, subject, files) in &hits {
                let _ = writeln!(out, "- `{}` {subject} — {label}", &sha[..10]);
                for f in files {
                    early.entry(f.clone()).or_default().push(sha.clone());
                }
            }
            // Files where every touching commit is already ported.
            let mut all_early: BTreeSet<&String> = BTreeSet::new();
            for (s, p) in &changes {
                let touching: Vec<_> = range_commits
                    .iter()
                    .filter(|(_, _, f)| f.contains(p))
                    .collect();
                if *s != 'D'
                    && !touching.is_empty()
                    && touching
                        .iter()
                        .all(|(sha, _, _)| reachable.contains(sha.as_str()))
                {
                    all_early.insert(p);
                }
            }
            if !all_early.is_empty() {
                let _ = writeln!(out, "\nFiles whose every change in the range is {label}:\n");
                for p in all_early {
                    let _ = writeln!(out, "- `{p}`");
                }
            }
            out.push('\n');
        }
    }

    // Per-file sections.
    let hint = |p: &str| {
        format!(
            "git -C .upstream/ravendb diff {pin} {} -- {p}",
            args.version
        )
    };
    for (title, wanted) in [
        ("Changed files", None),
        ("Added files", Some('A')),
        ("Deleted files", Some('D')),
    ] {
        let files: Vec<_> = changes
            .iter()
            .filter(|(s, _)| match wanted {
                None => *s != 'A' && *s != 'D',
                Some(w) => *s == w,
            })
            .collect();
        let _ = writeln!(out, "## {title} ({})\n", files.len());
        if files.is_empty() {
            out.push_str("None.\n\n");
            continue;
        }
        for (s, p) in files {
            let _ = writeln!(out, "### `{p}` ({})\n", kind(*s));
            let _ = writeln!(out, "{}", entry_line(map.entries.get(p)));
            if let Some(shas) = early.get(p) {
                let _ = writeln!(
                    out,
                    "\nTouched by {} commit(s) already ported on an older line.",
                    shas.len()
                );
            }
            out.push('\n');
            if let Some(d) = diffs.get(p) {
                out.push_str(&render_diff(
                    d,
                    args.collapse_after,
                    args.max_diff_lines,
                    &hint(p),
                ));
                out.push('\n');
            }
        }
    }

    // Tests.
    let _ = writeln!(out, "## Changed tests ({})\n", tests.len());
    if tests.is_empty() {
        out.push_str("None.\n\n");
    } else {
        out.push_str("Upstream tests are AGPL: use them as a behavior reference only, and port tests from the MIT reference clients (PLAN §6).\n\n");
        let list: String = tests
            .iter()
            .map(|(s, p)| format!("- `{p}` ({})\n", kind(*s)))
            .collect();
        if tests.len() > 30 {
            let _ = writeln!(
                out,
                "<details><summary>{} test files</summary>\n\n{list}\n</details>\n",
                tests.len()
            );
        } else {
            let _ = writeln!(out, "{list}");
        }
    }

    // Reference clients.
    out.push_str("## Reference clients\n\n");
    out.push_str(&reference_clients_section(ctx, &upstream, &args.version)?);

    let path = args
        .output
        .clone()
        .unwrap_or_else(|| ctx.sync_dir().join(format!("{}.md", args.version)));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, &out).with_context(|| format!("writing {}", path.display()))?;
    println!(
        "wrote {} ({} changed, {} added, {} deleted, {} tests, {} sensitive)",
        path.display(),
        modified,
        count('A'),
        count('D'),
        tests.len(),
        warnings.len()
    );
    Ok(())
}

/// Pushes every markdown heading one level down, so an embedded document nests under the
/// report's own `##` section.
fn demote_headings(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    for line in text.lines() {
        if line.starts_with('#') {
            out.push('#');
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod demote_tests {
    #[test]
    fn demotes_only_headings() {
        let got = super::demote_headings("## Title\n\ntext # not a heading\n### Ns\n- item\n");
        assert_eq!(got, "### Title\n\ntext # not a heading\n#### Ns\n- item\n");
    }
}

/// Embeds `cargo xtask api-diff <pin> <version> --format markdown` when both snapshots exist.
fn api_section(ctx: &Ctx, pin: &str, version: &str) -> String {
    let cmd = format!("cargo xtask api-diff {pin} {version} --format markdown");
    let missing: Vec<String> = [pin, version]
        .iter()
        .filter(|v| !ctx.api_dir().join(format!("{v}.json")).exists())
        .map(|v| format!("`upstream/api/{v}.json`"))
        .collect();
    if !missing.is_empty() {
        return format!(
            "Snapshot(s) missing: {}. Run `cargo xtask api-dump <version>` for each, then `{cmd}`.\n",
            missing.join(", ")
        );
    }
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return format!("Could not locate the xtask binary ({e}); run `{cmd}`.\n"),
    };
    match std::process::Command::new(exe)
        .args(["api-diff", pin, version, "--format", "markdown"])
        .env("XTASK_WORKSPACE_ROOT", &ctx.root)
        .output()
    {
        Ok(o) if o.status.success() => {
            let text = String::from_utf8_lossy(&o.stdout).into_owned();
            if text.trim().is_empty() {
                "No API changes.\n".to_owned()
            } else {
                demote_headings(&text)
            }
        }
        Ok(o) => format!(
            "`{cmd}` failed: {}\n",
            String::from_utf8_lossy(&o.stderr)
                .trim()
                .lines()
                .last()
                .unwrap_or("(no output)")
        ),
        Err(e) => format!("Could not run `{cmd}`: {e}\n"),
    }
}

/// Each reference client's commits since its pinned version, up to its tag for `version` when
/// it has one, otherwise up to its default branch.
fn reference_clients_section(ctx: &Ctx, upstream: &UpstreamToml, version: &str) -> Result<String> {
    let mut out = String::new();
    if upstream.reference_clients.is_empty() {
        out.push_str("None pinned.\n");
        return Ok(out);
    }
    for (name, pinned) in &upstream.reference_clients {
        let dir = ctx.clones_dir().join(name);
        if !git::is_repo(&dir) {
            let _ = writeln!(
                out,
                "### {name}\n\nNot fetched; run `cargo xtask upstream fetch`.\n"
            );
            continue;
        }
        let Some(start) = resolve_reference_tag(&dir, pinned)? else {
            let _ = writeln!(
                out,
                "### {name}\n\nPinned tag {pinned} not found in the clone.\n"
            );
            continue;
        };
        let (end, end_label) = match resolve_reference_tag(&dir, version)? {
            Some(t) => (t.clone(), t.trim_start_matches("refs/tags/").to_owned()),
            None if git::resolve_commit(&dir, "refs/remotes/origin/HEAD")?.is_some() => (
                "refs/remotes/origin/HEAD".to_owned(),
                "default branch".to_owned(),
            ),
            None => ("HEAD".to_owned(), "HEAD".to_owned()),
        };
        let range = format!("{start}..{end}");
        let log = git::run_lossy(
            &dir,
            &[
                "log",
                "--no-merges",
                "--date=short",
                "--format=%h %ad %s",
                &range,
            ],
        )?;
        let commits: Vec<&str> = log.lines().collect();
        let _ = writeln!(
            out,
            "### {name}: {pinned} → {end_label} ({} commits)\n",
            commits.len()
        );
        if commits.is_empty() {
            out.push_str("No commits.\n\n");
            continue;
        }
        let list: String = commits
            .iter()
            .take(300)
            .map(|c| format!("- {c}\n"))
            .collect();
        let more = if commits.len() > 300 {
            format!("- … {} more\n", commits.len() - 300)
        } else {
            String::new()
        };
        if commits.len() > 30 {
            let _ = writeln!(
                out,
                "<details><summary>{} commits</summary>\n\n{list}{more}\n</details>\n",
                commits.len()
            );
        } else {
            let _ = writeln!(out, "{list}{more}");
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_diff_by_file() {
        let diff = "diff --git a/src/A B.cs b/src/A B.cs\nindex 1..2 100644\n--- a/src/A B.cs\n+++ b/src/A B.cs\n@@ -1 +1 @@\n-x\n+y\ndiff --git a/src/C.cs b/src/C.cs\nnew file mode 100644\n+z\n";
        let parts = split_diff(diff);
        assert_eq!(parts.len(), 2);
        assert!(parts["src/A B.cs"].starts_with("diff --git"));
        assert!(parts["src/A B.cs"].ends_with("+y\n"));
        assert_eq!(
            parts["src/C.cs"],
            "diff --git a/src/C.cs b/src/C.cs\nnew file mode 100644\n+z\n"
        );
    }

    #[test]
    fn renders_collapsed_and_truncated() {
        let short = render_diff("-a\n+b", 40, 400, "hint");
        assert!(short.starts_with("```diff\n-a\n+b\n```"));
        let long: String = (0..50).map(|i| format!("+{i}\n")).collect();
        let r = render_diff(&long, 40, 45, "git diff x");
        assert!(r.starts_with("<details><summary>diff (50 lines)</summary>"));
        assert!(r.contains("… 5 more lines; full diff: `git diff x`"));
        let ticks = render_diff("+```rust", 40, 400, "h");
        assert!(ticks.starts_with("````diff"));
    }
}
