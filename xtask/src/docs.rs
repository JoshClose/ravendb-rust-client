//! `cargo xtask docs …`: the documentation site. See PLAN.md §7 and §8.
//!
//! - `docs site [--out <dir>]` builds the whole multi-line site: for every line in
//!   `upstream/lines.toml`, the mdBook guide into `<out>/<line>/` and the rustdoc API
//!   reference into `<out>/<line>/api/`, plus `versions.json` (read by the version menu,
//!   `book/theme/version-menu.js`) and the redirects to the latest line: the site root and
//!   `latest/`.
//!   The line of the current checkout (from its `upstream/upstream.toml`) is built from the
//!   working tree, uncommitted files included. Every other line is built from its branch
//!   (local, else `origin/<branch>`) in a temporary `git worktree`, and skipped with a
//!   warning when there is no such branch or the branch has no `book/` yet.
//! - `docs check` is what CI runs on every pull request: it builds this tree's guide
//!   (failing on missing files, includes and anchors), checks its links with lychee when
//!   lychee is installed, runs rustdoc with `-D warnings`, and checks that the committed
//!   theme assets match their sources when npm is installed.
//! - `docs theme [--check]` builds the theme's generated assets (`book/theme/site.css`,
//!   `highlight.js`, `elements.js`, `fonts/`) from `book/tailwind` with npm: Tailwind CSS,
//!   highlight.js, Tailwind Plus Elements and the Recursive font. They are committed, so
//!   building the guide needs no Node.js.
//!
//! `site` and `check` write the generated pages (`book/generated/`, gitignored) before
//! building.

use std::collections::BTreeSet;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};

use crate::util::workspace_root;

#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// Build the whole multi-line site: each line's guide and API reference, versions.json
    /// and the redirects to the latest line (the site root and latest/).
    Site(SiteArgs),
    /// The docs checks CI runs on every pull request: build this tree's guide, check its
    /// links (lychee), run rustdoc with `-D warnings` and check the theme assets.
    Check(CheckArgs),
    /// Build the theme's generated assets (site.css, highlight.js, elements.js, fonts) from
    /// book/tailwind with npm.
    Theme(ThemeArgs),
}

#[derive(Debug, Args)]
pub struct SiteArgs {
    /// Where to write the site [default: target/site in the workspace].
    #[arg(long, value_name = "DIR")]
    out: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Also check links to other sites. By default lychee runs offline and checks only the
    /// links within the guide and into the API reference.
    #[arg(long)]
    online: bool,
}

#[derive(Debug, Args)]
pub struct ThemeArgs {
    /// Build into a scratch folder and fail when the committed assets differ, instead of
    /// writing them.
    #[arg(long)]
    check: bool,
}

pub fn run(cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Site(args) => site(args),
        Cmd::Check(args) => check(args),
        Cmd::Theme(args) => theme(args),
    }
}

/// The client crate: the guide is about it, and its API reference is the one linked first.
const CRATE: &str = "ravendb-client";
/// The folder rustdoc writes the client crate's pages to.
const CRATE_DOC_DIR: &str = "ravendb_client";
/// Every crate whose API reference the site carries, with its folder in `crates/`. A line
/// whose tree doesn't have one of them yet is documented without it.
const API_CRATES: &[&str] = &["ravendb-client", "ravendb-test-driver", "ravendb-embedded"];
/// The guide's folder in every line's tree.
const BOOK_DIR: &str = "book";
/// Where the generated pages go, relative to the guide's folder. Gitignored.
const GENERATED_DIR: &str = "generated";

// ---------------------------------------------------------------------------------------
// docs site

fn site(args: SiteArgs) -> Result<()> {
    let root = workspace_root();
    let project = Project::load(&root)?;
    let out = match args.out {
        Some(dir) => std::path::absolute(&dir)?,
        None => root.join("target").join("site"),
    };
    let mdbook = require_mdbook()?;
    prepare_out_dir(&out, &root)?;

    let lines = resolve_lines(&root, &project)?;
    let built: BTreeSet<String> = lines
        .iter()
        .filter(|l| l.source.is_some())
        .map(|l| l.entry.line.clone())
        .collect();
    ensure!(!built.is_empty(), "no line can be built");

    let mut site_lines = Vec::new();
    for line in &lines {
        let Some(source) = &line.source else { continue };
        let name = &line.entry.line;
        let worktree;
        let (tree, strict) = match source {
            Source::WorkingTree => {
                step(&format!("{name}: building from the working tree"));
                (root.clone(), true)
            }
            Source::Git(reference) => {
                step(&format!("{name}: building from {reference}"));
                worktree = Worktree::add(&root, reference, name)?;
                (worktree.path.clone(), false)
            }
        };

        let book_dir = tree.join(BOOK_DIR);
        write_generated_pages(&book_dir, &tree, line, &lines, &built, &project)?;
        let problems = check_includes(&book_dir)?;
        report_problems(&problems, strict, &format!("the {name} guide"))?;

        let dest = out.join(name);
        let env = [
            (
                "MDBOOK_OUTPUT__HTML__SITE_URL".to_string(),
                format!("{}{name}/", project.base_path),
            ),
            (
                "MDBOOK_OUTPUT__HTML__EDIT_URL_TEMPLATE".to_string(),
                project.edit_url_template(&line.entry.branch),
            ),
        ];
        let errors = build_book(&mdbook, &book_dir, &dest, &env)?;
        report_problems(&errors, strict, &format!("the {name} guide"))?;

        let target_dir = target_base(&root).join("docs-api").join(sanitize(name));
        build_api(&tree, &target_dir, &dest.join("api"), ApiMode::DocsRs)?;

        site_lines.push(SiteLine {
            line: name.clone(),
            kind: line.entry.kind.clone(),
            status: line.entry.status.clone(),
            end_of_support: line.entry.end_of_support.clone(),
            branch: line.entry.branch.clone(),
            version: line.meta.crate_version.clone(),
            upstream: line.meta.upstream_version.clone(),
            path: format!("{name}/"),
            api: format!("{name}/api/{CRATE_DOC_DIR}/index.html"),
            pages: collect_pages(&dest)?,
        });
        // `worktree` (if any) is removed here, at the end of the iteration.
    }

    site_lines.sort_by(|a, b| compare_lines(&b.line, &a.line));
    let latest = latest_line(&site_lines);
    let versions = Versions {
        site: project.site_url.clone(),
        latest: latest.clone(),
        lines: site_lines,
    };
    write_site_root(&out, &project, &versions)?;

    step(&format!("site written to {}", out.display()));
    for line in &versions.lines {
        eprintln!(
            "  {}/  ({}, {} pages, api/)",
            line.line,
            line.status,
            line.pages.len()
        );
    }
    if let Some(latest) = &latest {
        eprintln!("  index.html, latest/ -> {latest}/");
    }
    for line in lines.iter().filter(|l| l.source.is_none()) {
        eprintln!("  {}: skipped", line.entry.line);
    }
    Ok(())
}

/// Clears the output folder, refusing to delete a folder that doesn't look like a site.
fn prepare_out_dir(out: &Path, root: &Path) -> Result<()> {
    if out.exists() {
        let is_empty = fs::read_dir(out)?.next().is_none();
        let is_site = out.join("versions.json").is_file();
        let in_target = out.starts_with(root.join("target")) || out.starts_with(target_base(root));
        ensure!(
            is_empty || is_site || in_target,
            "refusing to overwrite {}: it is not empty and doesn't look like a docs site",
            out.display()
        );
        fs::remove_dir_all(out).with_context(|| format!("clearing {}", out.display()))?;
    }
    fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))
}

/// Picks the line `latest/` redirects to: the newest supported line, else the newest line.
fn latest_line(lines: &[SiteLine]) -> Option<String> {
    let newest = |status: Option<&str>| {
        lines
            .iter()
            .filter(|l| status.is_none_or(|s| l.status == s))
            .max_by(|a, b| compare_lines(&a.line, &b.line))
            .map(|l| l.line.clone())
    };
    newest(Some("supported")).or_else(|| newest(None))
}

/// Writes everything at the site root: versions.json and .js, index.html and latest/ (both
/// redirect to the latest line's guide), 404.html.
fn write_site_root(out: &Path, project: &Project, versions: &Versions) -> Result<()> {
    let json = serde_json::to_string_pretty(versions)?;
    fs::write(out.join("versions.json"), format!("{json}\n"))?;
    // For pages opened from disk, where browsers block fetch(): see version-menu.js.
    fs::write(
        out.join("versions.js"),
        format!("window.RAVENDB_DOCS_VERSIONS = {json};\n"),
    )?;
    fs::write(out.join(".nojekyll"), "")?;

    let latest = versions
        .latest
        .as_deref()
        .context("no line to point the site root and latest/ at")?;
    let canonical = format!("{}{latest}/", project.site_url);
    fs::write(
        out.join("index.html"),
        redirect_page(&format!("{latest}/index.html"), Some(&canonical)),
    )?;
    {
        let dir = out.join("latest");
        fs::create_dir_all(&dir)?;
        fs::write(
            dir.join("index.html"),
            redirect_page(&format!("../{latest}/index.html"), Some(&canonical)),
        )?;
        // GitHub Pages serves /404.html for every missing page. The latest line's 404 page
        // uses absolute links (its site-url), so it works from the site root too.
        let not_found = out.join(latest).join("404.html");
        if not_found.is_file() {
            fs::copy(not_found, out.join("404.html"))?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// docs check

fn check(args: CheckArgs) -> Result<()> {
    let root = workspace_root();
    let project = Project::load(&root)?;
    let mdbook = require_mdbook()?;
    let lines = resolve_lines(&root, &project)?;
    let line = lines
        .iter()
        .find(|l| matches!(l.source, Some(Source::WorkingTree)))
        .context("the working tree's line was not resolved")?;
    let name = &line.entry.line;
    let built = BTreeSet::from([name.clone()]);
    let book_dir = root.join(BOOK_DIR);

    step(&format!("{name}: generating pages and checking includes"));
    write_generated_pages(&book_dir, &root, line, &lines, &built, &project)?;
    report_problems(&check_includes(&book_dir)?, true, "the guide")?;

    let out = target_base(&root).join("docs-check");
    if out.exists() {
        fs::remove_dir_all(&out).with_context(|| format!("clearing {}", out.display()))?;
    }
    let dest = out.join(name);
    step(&format!("{name}: building the guide"));
    let env = [(
        "MDBOOK_OUTPUT__HTML__EDIT_URL_TEMPLATE".to_string(),
        project.edit_url_template(&line.entry.branch),
    )];
    let errors = build_book(&mdbook, &book_dir, &dest, &env)?;
    report_problems(&errors, true, "the guide")?;

    let target_dir = target_base(&root).join("docs-api").join("check");
    build_api(&root, &target_dir, &dest.join("api"), ApiMode::DenyWarnings)?;

    check_links(&root, &dest, args.online)?;
    check_theme(&root)?;
    step(&format!("docs check passed ({})", dest.display()));
    Ok(())
}

/// Runs lychee over the built guide, or explains how to get it.
fn check_links(root: &Path, book: &Path, online: bool) -> Result<()> {
    if !tool_available("lychee") {
        notice(
            "lychee is not installed, so links were not checked \
             (install it with `cargo install lychee --locked`)",
        );
        return Ok(());
    }
    step(if online {
        "checking links (online)"
    } else {
        "checking links (offline: links within the site only)"
    });
    let mut cmd = Command::new("lychee");
    cmd.arg("--no-progress")
        .arg("--include-fragments=anchor-only")
        .args(["--extensions", "html"])
        .arg("--config")
        .arg(root.join(BOOK_DIR).join("lychee.toml"))
        // The API reference is rustdoc's output and is checked by rustdoc itself; links
        // from the guide into it are still checked. 404.html uses absolute links.
        .args(["--exclude-path", r"[/\\]api[/\\]"])
        .args(["--exclude-path", r"[/\\]404\.html$"]);
    if !online {
        cmd.arg("--offline");
    }
    cmd.arg(book);
    run_cmd(&mut cmd).context("broken links in the guide (see lychee's report above)")
}

// ---------------------------------------------------------------------------------------
// docs theme

/// The npm project that builds the theme's generated assets, in the guide's folder.
const THEME_SRC_DIR: &str = "tailwind";
/// The theme folder mdBook reads, in the guide's folder.
const THEME_DIR: &str = "theme";
/// What `book/tailwind/build.mjs` writes, relative to the theme folder.
const THEME_OUTPUTS: &[&str] = &[
    "site.css",
    "highlight.js",
    "elements.js",
    "fonts/fonts.css",
    "fonts/OFL.txt",
    "fonts/recursive-latin-mono-normal.woff2",
    "fonts/recursive-latin-ext-mono-normal.woff2",
];

fn theme(args: ThemeArgs) -> Result<()> {
    let root = workspace_root();
    ensure!(
        tool_available_with(npm(), &["--version"]),
        "npm is not installed: the theme is built with Node.js (https://nodejs.org)"
    );
    if args.check {
        return compare_theme(&root);
    }
    let src = root.join(BOOK_DIR).join(THEME_SRC_DIR);
    npm_install(&src)?;
    step("building the theme assets");
    run_cmd(Command::new("node").arg("build.mjs").current_dir(&src))?;
    step(&format!(
        "theme assets written to {}",
        root.join(BOOK_DIR).join(THEME_DIR).display()
    ));
    Ok(())
}

/// The theme part of `docs check`: skipped, with a notice, without npm.
fn check_theme(root: &Path) -> Result<()> {
    if !tool_available_with(npm(), &["--version"]) {
        notice(
            "npm is not installed, so the theme assets were not checked against their \
             sources in book/tailwind (install Node.js to check them)",
        );
        return Ok(());
    }
    compare_theme(root)
}

/// Builds the theme assets into a scratch folder and fails when the committed ones differ.
fn compare_theme(root: &Path) -> Result<()> {
    let src = root.join(BOOK_DIR).join(THEME_SRC_DIR);
    let committed = root.join(BOOK_DIR).join(THEME_DIR);
    npm_install(&src)?;
    step("theme: checking the committed assets against book/tailwind");
    let scratch = target_base(root).join("docs-theme-check");
    if scratch.exists() {
        fs::remove_dir_all(&scratch)?;
    }
    run_cmd(
        Command::new("node")
            .arg("build.mjs")
            .arg("--out")
            .arg(&scratch)
            .current_dir(&src),
    )?;
    let stale: Vec<&str> = THEME_OUTPUTS
        .iter()
        .copied()
        .filter(|file| {
            let read = |dir: &Path| fs::read(dir.join(file)).ok().map(normalize_newlines);
            read(&scratch) != read(&committed) || read(&committed).is_none()
        })
        .collect();
    ensure!(
        stale.is_empty(),
        "the theme assets in book/theme don't match book/tailwind: run `cargo xtask docs theme` \
         and commit the result ({})",
        stale.join(", ")
    );
    Ok(())
}

/// Installs the theme's npm packages when `node_modules` is missing or older than the lock file.
fn npm_install(src: &Path) -> Result<()> {
    let modified = |path: PathBuf| fs::metadata(path).and_then(|m| m.modified()).ok();
    let lock = modified(src.join("package-lock.json"));
    let installed = modified(src.join("node_modules").join(".package-lock.json"));
    if installed.is_some() && installed >= lock {
        return Ok(());
    }
    step("theme: installing npm packages (npm ci)");
    run_cmd(
        Command::new(npm())
            .args(["ci", "--no-audit", "--no-fund"])
            .current_dir(src),
    )
}

/// npm is a batch file on Windows, which `Command` only finds by its full name.
fn npm() -> &'static str {
    if cfg!(windows) { "npm.cmd" } else { "npm" }
}

/// Text outputs compare equal whatever line endings the checkout gave them.
fn normalize_newlines(bytes: Vec<u8>) -> Vec<u8> {
    if bytes.contains(&0) {
        return bytes;
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut iter = bytes.into_iter().peekable();
    while let Some(byte) = iter.next() {
        if byte == b'\r' && iter.peek() == Some(&b'\n') {
            continue;
        }
        out.push(byte);
    }
    out
}

// ---------------------------------------------------------------------------------------
// Project configuration and lines

/// Facts about the project that the site needs, read from the workspace `Cargo.toml`.
struct Project {
    /// `https://github.com/<owner>/<repo>`, without a trailing slash.
    repository: String,
    /// `https://<owner>.github.io/<repo>/`, with a trailing slash.
    site_url: String,
    /// The site's path on its host, e.g. `/ravendb-rust-client/`.
    base_path: String,
    /// Lines from `upstream/lines.toml`.
    lines: Vec<LineEntry>,
    /// The working tree's line, from `upstream/upstream.toml`.
    current_line: String,
}

impl Project {
    fn load(root: &Path) -> Result<Self> {
        let manifest: toml::Value = read_toml(&root.join("Cargo.toml"))?;
        let package = manifest.get("workspace").and_then(|w| w.get("package"));
        let field = |name: &str, default: &str| {
            package
                .and_then(|p| p.get(name))
                .and_then(|v| v.as_str())
                .unwrap_or(default)
                .to_string()
        };
        let repository = field(
            "repository",
            "https://github.com/JoshClose/ravendb-rust-client",
        )
        .trim_end_matches('/')
        .to_string();
        let mut site_url = field(
            "homepage",
            "https://joshclose.github.io/ravendb-rust-client/",
        );
        if !site_url.ends_with('/') {
            site_url.push('/');
        }
        let base_path = url_path(&site_url);

        let lines_file: LinesFile = read_toml(&root.join("upstream/lines.toml"))?;
        for line in &lines_file.lines {
            ensure!(
                matches!(line.status.as_str(), "supported" | "eol"),
                "upstream/lines.toml: line {} has status `{}`; expected `supported` or `eol`",
                line.line,
                line.status
            );
        }
        let pin = fs::read_to_string(root.join("upstream/upstream.toml"))
            .context("reading upstream/upstream.toml")?;
        let current_line = line_of_pin(&pin)
            .context("upstream/upstream.toml names neither [ravendb] line nor version")?;
        Ok(Self {
            repository,
            site_url,
            base_path,
            lines: lines_file.lines,
            current_line,
        })
    }

    fn edit_url_template(&self, branch: &str) -> String {
        format!("{}/edit/{branch}/{BOOK_DIR}/{{path}}", self.repository)
    }
}

#[derive(Debug, Deserialize)]
struct LinesFile {
    #[serde(rename = "line", default)]
    lines: Vec<LineEntry>,
}

/// One `[[line]]` of `upstream/lines.toml`.
#[derive(Debug, Clone, Deserialize)]
struct LineEntry {
    line: String,
    branch: String,
    #[serde(default)]
    kind: String,
    #[serde(default = "supported")]
    status: String,
    #[serde(default)]
    end_of_support: String,
}

fn supported() -> String {
    "supported".to_string()
}

/// Where a line's guide is built from.
#[derive(Debug, Clone, PartialEq)]
enum Source {
    /// The current checkout, uncommitted changes included.
    WorkingTree,
    /// A branch, as a full ref name (`refs/heads/v7.2` or `refs/remotes/origin/v7.2`).
    Git(String),
}

/// What a line's tree says about itself.
#[derive(Debug, Clone, Default)]
struct TreeMeta {
    /// The `ravendb-client` crate version at the tip of the line.
    crate_version: Option<String>,
    /// The upstream `RavenDB.Client` version the line is synced to.
    upstream_version: Option<String>,
}

struct Line {
    entry: LineEntry,
    /// `None` when the line can't be built (no branch, or no guide on it yet).
    source: Option<Source>,
    meta: TreeMeta,
}

/// Decides where each line is built from, warning about the lines that can't be.
fn resolve_lines(root: &Path, project: &Project) -> Result<Vec<Line>> {
    let mut entries = project.lines.clone();
    if !entries.iter().any(|e| e.line == project.current_line) {
        warn(&format!(
            "the working tree's line {} is not in upstream/lines.toml; building it anyway",
            project.current_line
        ));
        entries.push(LineEntry {
            line: project.current_line.clone(),
            branch: format!("v{}", project.current_line),
            kind: String::new(),
            status: "unlisted".to_string(),
            end_of_support: String::new(),
        });
    }

    let mut lines = Vec::new();
    for entry in entries {
        if entry.line == project.current_line {
            let meta = tree_meta(|path| fs::read_to_string(root.join(path)).ok());
            lines.push(Line {
                entry,
                source: Some(Source::WorkingTree),
                meta,
            });
            continue;
        }
        let Some(reference) = find_branch(root, &entry.branch) else {
            warn(&format!(
                "skipping line {}: no branch `{}` locally or on origin",
                entry.line, entry.branch
            ));
            lines.push(Line {
                entry,
                source: None,
                meta: TreeMeta::default(),
            });
            continue;
        };
        let meta = tree_meta(|path| git_show(root, &reference, path));
        let source = if git_show(root, &reference, &format!("{BOOK_DIR}/book.toml")).is_some() {
            Some(Source::Git(reference))
        } else {
            warn(&format!(
                "skipping line {}: branch `{}` has no {BOOK_DIR}/ yet",
                entry.line, entry.branch
            ));
            None
        };
        lines.push(Line {
            entry,
            source,
            meta,
        });
    }
    lines.sort_by(|a, b| compare_lines(&b.entry.line, &a.entry.line));
    Ok(lines)
}

/// The line named by an `upstream/upstream.toml`: `[ravendb] line`, else the `MAJOR.MINOR`
/// of `[ravendb] version`.
fn line_of_pin(pin: &str) -> Option<String> {
    let pin: toml::Value = toml::from_str(pin).ok()?;
    let ravendb = pin.get("ravendb")?;
    if let Some(line) = ravendb.get("line").and_then(|v| v.as_str()) {
        return Some(line.to_string());
    }
    let version = ravendb.get("version")?.as_str()?;
    let mut parts = version.split('.');
    Some(format!("{}.{}", parts.next()?, parts.next()?))
}

/// Reads the crate and upstream versions of a tree through `read(path)`.
fn tree_meta(read: impl Fn(&str) -> Option<String>) -> TreeMeta {
    let toml_of =
        |path: &str| read(path).and_then(|text| toml::from_str::<toml::Value>(&text).ok());
    let workspace_version = toml_of("Cargo.toml").and_then(|m| {
        m.get("workspace")?
            .get("package")?
            .get("version")?
            .as_str()
            .map(str::to_string)
    });
    let crate_version = toml_of(&format!("crates/{CRATE}/Cargo.toml"))
        .and_then(|m| match m.get("package")?.get("version")? {
            toml::Value::String(version) => Some(version.clone()),
            _ => None, // `version.workspace = true`
        })
        .or(workspace_version);
    let upstream_version = toml_of("upstream/upstream.toml").and_then(|m| {
        m.get("ravendb")?
            .get("version")?
            .as_str()
            .map(str::to_string)
    });
    TreeMeta {
        crate_version,
        upstream_version,
    }
}

/// Orders line names numerically (`6.2` < `7.2` < `10.0`).
fn compare_lines(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |line: &str| -> Vec<u64> {
        line.split('.')
            .map(|part| part.parse().unwrap_or(0))
            .collect()
    };
    key(a).cmp(&key(b)).then_with(|| a.cmp(b))
}

/// The path part of an absolute URL, with a trailing slash (`/` when there is none).
fn url_path(url: &str) -> String {
    let without_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = without_scheme
        .find('/')
        .map_or("/", |index| &without_scheme[index..]);
    if path.ends_with('/') {
        path.to_string()
    } else {
        format!("{path}/")
    }
}

// ---------------------------------------------------------------------------------------
// Git

/// Finds a branch locally, else on origin, as a full ref name.
fn find_branch(root: &Path, branch: &str) -> Option<String> {
    [
        format!("refs/heads/{branch}"),
        format!("refs/remotes/origin/{branch}"),
    ]
    .into_iter()
    .find(|reference| {
        git(root)
            .args(["rev-parse", "--verify", "--quiet"])
            .arg(format!("{reference}^{{commit}}"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

/// A file's contents at a git ref, or `None` if it doesn't exist there.
fn git_show(root: &Path, reference: &str, path: &str) -> Option<String> {
    let output = git(root)
        .arg("show")
        .arg(format!("{reference}:{path}"))
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn git(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root);
    cmd
}

/// A temporary detached `git worktree`, removed again on drop.
struct Worktree {
    repo: PathBuf,
    path: PathBuf,
}

impl Worktree {
    fn add(repo: &Path, reference: &str, line: &str) -> Result<Self> {
        let path = env::temp_dir().join(format!(
            "ravendb-docs-{}-{}",
            sanitize(line),
            std::process::id()
        ));
        if path.exists() {
            fs::remove_dir_all(&path)
                .with_context(|| format!("removing a stale {}", path.display()))?;
        }
        // Register the guard first so a half-created worktree is cleaned up too.
        let worktree = Self {
            repo: repo.to_path_buf(),
            path,
        };
        run_cmd(
            git(repo)
                .args(["worktree", "add", "--detach", "--quiet"])
                .arg(&worktree.path)
                .arg(reference),
        )
        .with_context(|| format!("checking out {reference} into a temporary worktree"))?;
        Ok(worktree)
    }
}

impl Drop for Worktree {
    fn drop(&mut self) {
        let removed = git(&self.repo)
            .args(["worktree", "remove", "--force"])
            .arg(&self.path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if !removed && self.path.exists() {
            let _ = fs::remove_dir_all(&self.path);
        }
        let _ = git(&self.repo)
            .args(["worktree", "prune"])
            .stderr(Stdio::null())
            .status();
    }
}

// ---------------------------------------------------------------------------------------
// Generated pages

/// Writes the pages generated from `upstream/lines.toml`, `PARITY.md` and `CHANGELOG.md`
/// into `<book>/generated/`.
fn write_generated_pages(
    book_dir: &Path,
    tree: &Path,
    line: &Line,
    lines: &[Line],
    built: &BTreeSet<String>,
    project: &Project,
) -> Result<()> {
    let dir = book_dir.join(GENERATED_DIR);
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)?;
    let name = &line.entry.line;
    let branch = &line.entry.branch;
    let blob_base = format!("{}/blob/{branch}/", project.repository);
    let write = |file: &str, contents: String| {
        let path = dir.join(file);
        fs::write(&path, contents).with_context(|| format!("writing {}", path.display()))
    };

    write("lines.md", lines_table(lines, name, built))?;
    write(
        "cargo-git.toml",
        format!(
            "{CRATE} = {{ git = \"{}\", branch = \"{branch}\" }}\n",
            project.repository
        ),
    )?;
    write(
        "cargo-release.toml",
        format!(
            "{CRATE} = \"{}\"\n",
            requirement(name, line.meta.crate_version.as_deref())
        ),
    )?;

    let parity = match fs::read_to_string(tree.join("PARITY.md")) {
        Ok(text) => with_title(&rewrite_relative_links(&text, &blob_base), "Feature parity"),
        Err(_) => format!(
            "# Feature parity\n\n\
             > The feature parity report for the {name} line isn't available yet. It is \
             generated from the line's port map (`upstream/port-map.toml`) by \
             `cargo xtask parity` and appears here once `PARITY.md` exists on the \
             `{branch}` branch.\n"
        ),
    };
    write("parity.md", parity)?;

    let changelog = match fs::read_to_string(tree.join("CHANGELOG.md")) {
        Ok(text) => with_title(&rewrite_relative_links(&text, &blob_base), "Changelog"),
        Err(_) => format!(
            "# Changelog\n\n> The {name} line has no `CHANGELOG.md` on the `{branch}` branch yet.\n"
        ),
    };
    write("changelog.md", changelog)
}

/// The version requirement a user writes for a line: the exact version while the line's crate
/// version is a pre-release (Cargo only picks a pre-release when the requirement names one),
/// and a tilde requirement on the line (`~6.2`) from its first stable release on.
fn requirement(line: &str, crate_version: Option<&str>) -> String {
    match crate_version {
        Some(version) if version.contains('-') => version.to_string(),
        _ => format!("~{line}"),
    }
}

/// The table of lines for "Choosing a version", newest first.
fn lines_table(lines: &[Line], current: &str, built: &BTreeSet<String>) -> String {
    let mut table = String::from(
        "| Line | Kind | Status | RavenDB support ends | Requirement | Crate version | Synced to RavenDB.Client | Guide |\n\
         |---|---|---|---|---|---|---|---|\n",
    );
    for line in lines {
        let entry = &line.entry;
        let status = match entry.status.as_str() {
            "supported" => "Supported",
            "eol" => "**Past end of support**",
            other => other,
        };
        let end = if entry.end_of_support.is_empty() {
            "not announced yet"
        } else {
            entry.end_of_support.as_str()
        };
        let code = |value: &Option<String>| {
            value
                .as_deref()
                .map_or_else(|| "–".to_string(), |v| format!("`{v}`"))
        };
        let guide = if entry.line == current {
            "this guide".to_string()
        } else if built.contains(&entry.line) {
            format!("[{} guide](../{}/index.html)", entry.line, entry.line)
        } else {
            "not built yet".to_string()
        };
        let _ = writeln!(
            table,
            "| {} | {} | {status} | {end} | `{CRATE} = \"{}\"` | {} | {} | {guide} |",
            entry.line,
            if entry.kind.is_empty() {
                "–"
            } else {
                &entry.kind
            },
            requirement(&entry.line, line.meta.crate_version.as_deref()),
            code(&line.meta.crate_version),
            code(&line.meta.upstream_version),
        );
    }
    table
}

/// Makes sure a page starts with a level-1 heading.
fn with_title(markdown: &str, title: &str) -> String {
    // Leading HTML comments (generated-file notices) don't count as content.
    let mut rest = markdown.trim_start();
    while let Some(comment) = rest.strip_prefix("<!--") {
        rest = comment
            .split_once("-->")
            .map_or("", |(_, after)| after)
            .trim_start();
    }
    if rest.starts_with("# ") {
        markdown.to_string()
    } else {
        format!("# {title}\n\n{markdown}")
    }
}

/// Points relative Markdown links at `base` (a `…/blob/<branch>/` URL), so links in files
/// from the repository root keep working inside the guide.
fn rewrite_relative_links(markdown: &str, base: &str) -> String {
    let is_relative = |target: &str| {
        let scheme = target
            .find(':')
            .is_some_and(|colon| !target[..colon].contains('/'));
        !(target.is_empty() || target.starts_with('#') || target.starts_with('/') || scheme)
    };
    let absolute = |target: &str| format!("{base}{}", target.trim_start_matches("./"));

    let mut out = String::with_capacity(markdown.len());
    for line in markdown.split_inclusive('\n') {
        // Reference definitions: `[label]: target`.
        let trimmed = line.trim_start();
        if trimmed.starts_with('[')
            && let Some(end) = trimmed.find("]:")
        {
            let rest = &trimmed[end + 2..];
            let target = rest.split_whitespace().next().unwrap_or("");
            if is_relative(target) {
                let indent = &line[..line.len() - trimmed.len()];
                let after = &rest[rest.find(target).unwrap_or(0) + target.len()..];
                out.push_str(&format!(
                    "{indent}{}]: {}{after}",
                    &trimmed[..end],
                    absolute(target)
                ));
                continue;
            }
        }
        // Inline links: `[text](target)`.
        let mut rest = line;
        while let Some(index) = rest.find("](") {
            out.push_str(&rest[..index + 2]);
            rest = &rest[index + 2..];
            let end = rest.find([')', ' ']).unwrap_or(rest.len());
            let target = &rest[..end];
            if is_relative(target) {
                out.push_str(&absolute(target));
            } else {
                out.push_str(target);
            }
            rest = &rest[end..];
        }
        out.push_str(rest);
    }
    out
}

// ---------------------------------------------------------------------------------------
// Building the guide

/// Checks every `{{#include}}`-style directive in the guide: the file must exist, and a
/// named anchor must be present in it. mdBook only logs a missing file and silently
/// includes nothing for a missing anchor.
fn check_includes(book_dir: &Path) -> Result<Vec<String>> {
    let src = book_dir.join("src");
    let mut problems = Vec::new();
    for page in walk_files(&src)?
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
    {
        let text = fs::read_to_string(&page)?;
        let shown = page.strip_prefix(book_dir).unwrap_or(&page).display();
        for (path, anchor) in include_directives(&text) {
            let file = page.parent().unwrap_or(&src).join(&path);
            let Ok(contents) = fs::read_to_string(&file) else {
                problems.push(format!("{shown}: included file `{path}` doesn't exist"));
                continue;
            };
            if let Some(anchor) = anchor
                && !has_anchor(&contents, &anchor)
            {
                problems.push(format!(
                    "{shown}: `{path}` has no `ANCHOR: {anchor}` … `ANCHOR_END: {anchor}`"
                ));
            }
        }
    }
    Ok(problems)
}

/// The `(path, anchor)` of each include directive in a page. Line ranges have no anchor.
fn include_directives(text: &str) -> Vec<(String, Option<String>)> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{#") {
        let escaped = start > 0 && rest[..start].ends_with('\\');
        let after = &rest[start + 3..];
        let Some(end) = after.find("}}") else { break };
        let directive = &after[..end];
        rest = &after[end + 2..];
        if escaped {
            continue;
        }
        let mut words = directive.split_whitespace();
        let (Some(kind), Some(argument)) = (words.next(), words.next()) else {
            continue;
        };
        if !matches!(kind, "include" | "rustdoc_include" | "playground") {
            continue;
        }
        let (path, selector) = argument
            .split_once(':')
            .map_or((argument, None), |(p, s)| (p, Some(s)));
        let anchor = selector
            .filter(|s| !s.is_empty() && !s.chars().all(|c| c.is_ascii_digit() || c == ':'))
            .map(str::to_string);
        found.push((path.to_string(), anchor));
    }
    found
}

/// Whether a file has both markers of an mdBook anchor.
fn has_anchor(contents: &str, anchor: &str) -> bool {
    let marker = |name: &str| {
        contents.lines().any(|line| {
            line.split_once(name).is_some_and(|(_, after)| {
                after
                    .trim_start()
                    .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
                    .next()
                    == Some(anchor)
            })
        })
    };
    marker("ANCHOR:") && marker("ANCHOR_END:")
}

/// Runs mdBook and returns the errors it logged (mdBook exits successfully even when an
/// include fails).
fn build_book(
    mdbook: &str,
    book_dir: &Path,
    dest: &Path,
    env: &[(String, String)],
) -> Result<Vec<String>> {
    let mut cmd = Command::new(mdbook);
    cmd.arg("build")
        .arg(book_dir)
        .arg("--dest-dir")
        .arg(dest)
        .env("NO_COLOR", "1")
        .stderr(Stdio::piped());
    for (key, value) in env {
        cmd.env(key, value);
    }
    let output = cmd.output().with_context(|| format!("running {mdbook}"))?;
    let log = strip_ansi(&String::from_utf8_lossy(&output.stderr));
    eprint!("{log}");
    ensure!(
        output.status.success(),
        "mdbook build failed ({})",
        output.status
    );
    Ok(log
        .lines()
        .filter(|line| line.trim_start().starts_with("ERROR"))
        .map(|line| format!("mdbook: {}", line.trim()))
        .collect())
}

/// Fails on problems in strict mode; otherwise prints them as warnings.
fn report_problems(problems: &[String], strict: bool, what: &str) -> Result<()> {
    if problems.is_empty() {
        return Ok(());
    }
    if strict {
        bail!("problems in {what}:\n  {}", problems.join("\n  "));
    }
    for problem in problems {
        warn(&format!("{what}: {problem}"));
    }
    Ok(())
}

/// The guide's HTML pages, relative to its root, for the version menu.
fn collect_pages(book: &Path) -> Result<Vec<String>> {
    let api = book.join("api");
    let mut pages: Vec<String> = walk_files(book)?
        .into_iter()
        .filter(|p| !p.starts_with(&api) && p.extension().is_some_and(|e| e == "html"))
        .filter_map(|p| {
            let relative = p
                .strip_prefix(book)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");
            (!matches!(relative.as_str(), "404.html" | "toc.html")).then_some(relative)
        })
        .collect();
    pages.sort();
    Ok(pages)
}

fn require_mdbook() -> Result<String> {
    let mdbook = "mdbook".to_string();
    let output = Command::new(&mdbook)
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success());
    let Some(output) = output else {
        bail!("mdBook is not installed: install it with `cargo install mdbook --locked`");
    };
    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !version.contains(" v0.5.") {
        warn(&format!("expected mdBook 0.5.x, found `{version}`"));
    }
    Ok(mdbook)
}

// ---------------------------------------------------------------------------------------
// API reference

#[derive(Debug, Clone, Copy, PartialEq)]
enum ApiMode {
    /// Like docs.rs: nightly rustdoc, `--cfg docsrs`, all features. Falls back to the
    /// default toolchain without `docsrs` when nightly is missing or fails.
    DocsRs,
    /// The CI check: the default toolchain with `-D warnings`.
    DenyWarnings,
}

/// Builds the rustdoc of the crates in [`API_CRATES`] that `tree` has and copies it to `dest`.
fn build_api(tree: &Path, target_dir: &Path, dest: &Path, mode: ApiMode) -> Result<()> {
    let manifest = tree.join("Cargo.toml");
    let doc_dir = target_dir.join("doc");
    let packages: Vec<&str> = API_CRATES
        .iter()
        .copied()
        .filter(|name| tree.join("crates").join(name).join("Cargo.toml").is_file())
        .collect();
    let cargo_doc = |nightly: bool, rustdocflags: &str| {
        // Start from an empty output folder so pages of removed items don't linger.
        if doc_dir.exists() {
            fs::remove_dir_all(&doc_dir)?;
        }
        let mut cmd = if nightly {
            let mut cmd = Command::new("cargo");
            cmd.arg("+nightly")
                .env_remove("RUSTUP_TOOLCHAIN")
                .env_remove("RUSTC")
                .env_remove("RUSTDOC")
                .env("RUSTFLAGS", "--cfg docsrs");
            cmd
        } else {
            Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        };
        cmd.args(["doc", "--no-deps", "--all-features"]);
        for package in &packages {
            cmd.args(["--package", package]);
        }
        cmd.arg("--manifest-path")
            .arg(&manifest)
            .arg("--target-dir")
            .arg(target_dir)
            .env("RUSTDOCFLAGS", rustdocflags);
        run_cmd(&mut cmd)
    };

    match mode {
        ApiMode::DenyWarnings => {
            step("API reference: rustdoc with -D warnings");
            cargo_doc(false, "-D warnings")?;
        }
        ApiMode::DocsRs => {
            let nightly = tool_available_with("cargo", &["+nightly", "--version"]);
            let built = nightly && {
                step("API reference: nightly rustdoc, --cfg docsrs, all features");
                match cargo_doc(true, "--cfg docsrs") {
                    Ok(()) => true,
                    Err(error) => {
                        notice(&format!("nightly rustdoc failed: {error:#}"));
                        false
                    }
                }
            };
            if !built {
                notice(
                    "building the API reference with the default toolchain instead of \
                     nightly; docs.rs-only features (`--cfg docsrs`) are off",
                );
                cargo_doc(false, "")?;
            }
        }
    }

    ensure!(
        doc_dir.join(CRATE_DOC_DIR).join("index.html").is_file(),
        "rustdoc wrote no {CRATE_DOC_DIR}/index.html"
    );
    copy_dir(&doc_dir, dest)?;
    let index = dest.join("index.html");
    if !index.exists() {
        fs::write(
            &index,
            redirect_page(&format!("{CRATE_DOC_DIR}/index.html"), None),
        )?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Site root pages

#[derive(Debug, Serialize)]
struct Versions {
    site: String,
    /// The line `latest/` redirects to.
    latest: Option<String>,
    /// The lines on the site, newest first.
    lines: Vec<SiteLine>,
}

#[derive(Debug, Serialize)]
struct SiteLine {
    line: String,
    kind: String,
    /// `supported`, `eol` (gets the "unsupported line" banner) or `unlisted`.
    status: String,
    end_of_support: String,
    branch: String,
    /// The crate version at the tip of the line's branch.
    version: Option<String>,
    /// The upstream `RavenDB.Client` version the line is synced to.
    upstream: Option<String>,
    /// The line's guide, relative to the site root.
    path: String,
    /// The line's API reference, relative to the site root.
    api: String,
    /// The guide's pages, relative to `path`. The menu uses it to stay on the same page.
    pages: Vec<String>,
}

/// A page that sends the browser to `target` (relative), keeping any `#fragment`.
fn redirect_page(target: &str, canonical: Option<&str>) -> String {
    let target = html_escape(target);
    let canonical = canonical
        .map(|url| format!("\n  <link rel=\"canonical\" href=\"{}\">", html_escape(url)))
        .unwrap_or_default();
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Redirecting…</title>
  <meta http-equiv="refresh" content="0; url={target}">{canonical}
  <script>window.location.replace("{target}" + window.location.hash);</script>
</head>
<body>
  <p>Redirecting to <a href="{target}">{target}</a>…</p>
</body>
</html>
"#
    )
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

// ---------------------------------------------------------------------------------------
// Small helpers

/// The cargo target folder: `CARGO_TARGET_DIR` if set (relative to the current folder, as
/// cargo reads it), else `<root>/target`.
fn target_base(root: &Path) -> PathBuf {
    env::var_os("CARGO_TARGET_DIR")
        .and_then(|dir| std::path::absolute(dir).ok())
        .unwrap_or_else(|| root.join("target"))
}

fn read_toml<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

fn run_cmd(cmd: &mut Command) -> Result<()> {
    let status = cmd
        .status()
        .with_context(|| format!("running {:?}", cmd.get_program()))?;
    ensure!(
        status.success(),
        "{:?} failed ({status})",
        cmd.get_program()
    );
    Ok(())
}

fn tool_available(tool: &str) -> bool {
    tool_available_with(tool, &["--version"])
}

fn tool_available_with(tool: &str, args: &[&str]) -> bool {
    Command::new(tool)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Every file under `dir`, recursively.
fn walk_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                pending.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }
    Ok(files)
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    for file in walk_files(from)? {
        let relative = file.strip_prefix(from)?;
        if relative == Path::new(".lock") {
            continue;
        }
        let target = to.join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&file, &target)
            .with_context(|| format!("copying {} to {}", file.display(), target.display()))?;
    }
    Ok(())
}

/// A line name made safe for a folder name.
fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // Skip `ESC [ … <letter>`.
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn step(message: &str) {
    eprintln!("==> {message}");
}

fn warn(message: &str) {
    eprintln!("warning: {message}");
}

fn notice(message: &str) {
    eprintln!("note: {message}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_comparison_ignores_line_endings_but_not_binary_files() {
        assert_eq!(normalize_newlines(b"a\r\nb\n".to_vec()), b"a\nb\n".to_vec());
        assert_eq!(normalize_newlines(b"a\rb".to_vec()), b"a\rb".to_vec());
        let binary = b"\0\r\n".to_vec();
        assert_eq!(normalize_newlines(binary.clone()), binary);
    }

    #[test]
    fn lines_order_numerically() {
        let mut lines = vec!["7.2", "10.0", "6.2", "7.10"];
        lines.sort_by(|a, b| compare_lines(a, b));
        assert_eq!(lines, ["6.2", "7.2", "7.10", "10.0"]);
    }

    #[test]
    fn requirement_names_a_pre_release_exactly_and_a_stable_line_with_a_tilde() {
        assert_eq!(requirement("6.2", Some("6.2.0-alpha.1")), "6.2.0-alpha.1");
        assert_eq!(requirement("7.2", Some("7.2.0-beta.2")), "7.2.0-beta.2");
        assert_eq!(requirement("6.2", Some("6.2.0")), "~6.2");
        assert_eq!(requirement("7.2", Some("7.2.3")), "~7.2");
        assert_eq!(requirement("7.2", None), "~7.2");
    }

    #[test]
    fn pin_names_its_line() {
        let with_line = "[ravendb]\nline = \"6.2\"\nversion = \"6.2.24\"\n";
        assert_eq!(line_of_pin(with_line).as_deref(), Some("6.2"));
        let without_line = "[ravendb]\nversion = \"7.2.11\"\n";
        assert_eq!(line_of_pin(without_line).as_deref(), Some("7.2"));
        assert_eq!(line_of_pin("[other]\n"), None);
    }

    #[test]
    fn site_path_comes_from_the_homepage() {
        assert_eq!(
            url_path("https://joshclose.github.io/ravendb-rust-client/"),
            "/ravendb-rust-client/"
        );
        assert_eq!(url_path("https://docs.example.com"), "/");
        assert_eq!(url_path("https://example.com/a/b"), "/a/b/");
    }

    #[test]
    fn include_directives_are_parsed() {
        let page = "```rust\n{{#include ../examples/src/a.rs:sample}}\n```\n\
                    {{#include generated/lines.md}}\n\
                    {{#include x.rs:2:10}} {{#rustdoc_include y.rs::5}}\n\
                    \\{{#include escaped.rs}} {{#title Not an include}}\n";
        assert_eq!(
            include_directives(page),
            vec![
                (
                    "../examples/src/a.rs".to_string(),
                    Some("sample".to_string())
                ),
                ("generated/lines.md".to_string(), None),
                ("x.rs".to_string(), None),
                ("y.rs".to_string(), None),
            ]
        );
    }

    #[test]
    fn anchors_need_both_markers() {
        let file = "// ANCHOR: sample\nfn a() {}\n// ANCHOR_END: sample\n// ANCHOR: open\n";
        assert!(has_anchor(file, "sample"));
        assert!(!has_anchor(file, "open"));
        assert!(!has_anchor(file, "samp"));
        assert!(!has_anchor(file, "missing"));
    }

    #[test]
    fn relative_links_point_at_the_branch() {
        let base = "https://github.com/o/r/blob/v6.2/";
        let markdown = "See [the plan](PLAN.md#roadmap), [docs](https://docs.rs/x), \
                        [here](#top) and [map](./upstream/port-map.toml \"title\").\n\
                        [ref]: crates/a.rs\n[abs]: https://example.com\n";
        assert_eq!(
            rewrite_relative_links(markdown, base),
            "See [the plan](https://github.com/o/r/blob/v6.2/PLAN.md#roadmap), \
             [docs](https://docs.rs/x), [here](#top) and \
             [map](https://github.com/o/r/blob/v6.2/upstream/port-map.toml \"title\").\n\
             [ref]: https://github.com/o/r/blob/v6.2/crates/a.rs\n[abs]: https://example.com\n"
        );
    }

    #[test]
    fn pages_get_a_title() {
        assert_eq!(
            with_title("# Parity\n\nx\n", "Feature parity"),
            "# Parity\n\nx\n"
        );
        assert_eq!(with_title("x\n", "Changelog"), "# Changelog\n\nx\n");
        let generated = "<!-- Generated. -->\n\n# Feature parity\n";
        assert_eq!(with_title(generated, "Feature parity"), generated);
    }

    #[test]
    fn latest_prefers_the_newest_supported_line() {
        let line = |name: &str, status: &str| SiteLine {
            line: name.to_string(),
            kind: String::new(),
            status: status.to_string(),
            end_of_support: String::new(),
            branch: format!("v{name}"),
            version: None,
            upstream: None,
            path: format!("{name}/"),
            api: String::new(),
            pages: Vec::new(),
        };
        let lines = [
            line("8.0", "eol"),
            line("7.2", "supported"),
            line("6.2", "supported"),
        ];
        assert_eq!(latest_line(&lines).as_deref(), Some("7.2"));
        assert_eq!(latest_line(&[line("6.2", "eol")]).as_deref(), Some("6.2"));
        assert_eq!(latest_line(&[]), None);
    }

    #[test]
    fn tree_meta_reads_workspace_versions() {
        let meta = tree_meta(|path| match path {
            "Cargo.toml" => Some("[workspace.package]\nversion = \"6.2.0-alpha.1\"\n".into()),
            "crates/ravendb-client/Cargo.toml" => {
                Some("[package]\nname = \"ravendb-client\"\nversion.workspace = true\n".into())
            }
            "upstream/upstream.toml" => Some("[ravendb]\nversion = \"6.2.24\"\n".into()),
            _ => None,
        });
        assert_eq!(meta.crate_version.as_deref(), Some("6.2.0-alpha.1"));
        assert_eq!(meta.upstream_version.as_deref(), Some("6.2.24"));
    }
}
