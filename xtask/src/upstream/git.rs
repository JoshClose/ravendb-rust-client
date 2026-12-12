//! Thin wrappers around the `git` CLI.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use anyhow::{Context, Result, bail};

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .args(["-c", "core.quotepath=off"])
        .args(args);
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd
}

fn describe(args: &[&str]) -> String {
    format!("git {}", args.join(" "))
}

/// Runs git and returns the raw output, whatever the exit status.
pub fn output(dir: &Path, args: &[&str]) -> Result<Output> {
    command(dir, args)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("running `{}` (is git installed?)", describe(args)))
}

/// Runs git and returns stdout; fails with git's stderr on a non-zero exit.
pub fn run(dir: &Path, args: &[&str]) -> Result<String> {
    let out = output(dir, args)?;
    if !out.status.success() {
        bail!(
            "`{}` failed in {}: {}",
            describe(args),
            dir.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    String::from_utf8(out.stdout)
        .with_context(|| format!("`{}`: output is not UTF-8", describe(args)))
}

/// Like [`run`], but replaces invalid UTF-8 (upstream has a few non-UTF-8 sources).
pub fn run_lossy(dir: &Path, args: &[&str]) -> Result<String> {
    let out = output(dir, args)?;
    if !out.status.success() {
        bail!(
            "`{}` failed in {}: {}",
            describe(args),
            dir.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Runs git and returns stdout, or `None` on a non-zero exit.
pub fn try_run(dir: &Path, args: &[&str]) -> Result<Option<String>> {
    let out = output(dir, args)?;
    Ok(out
        .status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// Runs git with stdout and stderr shown to the user (for long-running clones and fetches).
pub fn run_inherit(dir: &Path, args: &[&str]) -> Result<()> {
    let status = command(dir, args)
        .stdin(Stdio::null())
        .status()
        .with_context(|| format!("running `{}` (is git installed?)", describe(args)))?;
    if !status.success() {
        bail!(
            "`{}` failed in {} ({status})",
            describe(args),
            dir.display()
        );
    }
    Ok(())
}

/// `git ls-tree -r <rev> -- <paths>`: path → blob SHA, for regular files and symlinks.
pub fn ls_tree(dir: &Path, rev: &str, paths: &[String]) -> Result<BTreeMap<String, String>> {
    let mut args = vec!["ls-tree", "-r", "-z", rev, "--"];
    args.extend(paths.iter().map(String::as_str));
    let out = run(dir, &args)?;
    let mut map = BTreeMap::new();
    for record in out.split('\0').filter(|r| !r.is_empty()) {
        // "<mode> SP <type> SP <object> TAB <path>"
        let (meta, path) = record
            .split_once('\t')
            .context("unexpected ls-tree output")?;
        let mut fields = meta.split(' ');
        let (_mode, kind, sha) = (fields.next(), fields.next(), fields.next());
        if kind == Some("blob") {
            map.insert(path.to_owned(), sha.unwrap_or_default().to_owned());
        }
    }
    Ok(map)
}

/// The blob SHA of one path at `rev`, or `None` when it doesn't exist there.
pub fn blob_at(dir: &Path, rev: &str, path: &str) -> Result<Option<String>> {
    let out = run(dir, &["ls-tree", "-z", rev, "--", path])?;
    Ok(out.split('\0').find_map(|record| {
        let (meta, p) = record.split_once('\t')?;
        let mut fields = meta.split(' ');
        let (_mode, kind, sha) = (fields.next()?, fields.next()?, fields.next()?);
        (p == path && kind == "blob").then(|| sha.to_owned())
    }))
}

/// The commit a revision (tag, branch, SHA) points to, or `None` if it can't be resolved.
pub fn resolve_commit(dir: &Path, rev: &str) -> Result<Option<String>> {
    let spec = format!("{rev}^{{commit}}");
    Ok(try_run(dir, &["rev-parse", "--verify", "--quiet", &spec])?.map(|s| s.trim().to_owned()))
}

/// The contents of `<rev>:<path>`, or `None` when the revision or the file doesn't exist.
pub fn show_file(dir: &Path, rev: &str, path: &str) -> Result<Option<String>> {
    try_run(dir, &["show", &format!("{rev}:{path}")])
}

/// `git diff --name-status --no-renames -z`: (status letter, path), e.g. ('M', "src/…").
pub fn diff_name_status(
    dir: &Path,
    from: &str,
    to: &str,
    paths: &[String],
) -> Result<Vec<(char, String)>> {
    let mut args = vec![
        "diff",
        "--name-status",
        "--no-renames",
        "-z",
        from,
        to,
        "--",
    ];
    args.extend(paths.iter().map(String::as_str));
    let out = run(dir, &args)?;
    let mut fields = out.split('\0').filter(|f| !f.is_empty());
    let mut changes = Vec::new();
    while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
        changes.push((status.chars().next().unwrap_or('?'), path.to_owned()));
    }
    Ok(changes)
}

/// Is `dir` the top of a git work tree (or a bare repository)?
pub fn is_repo(dir: &Path) -> bool {
    dir.join(".git").exists()
}
