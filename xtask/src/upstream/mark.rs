//! `upstream mark <paths…>`: stamp port-map entries with the pinned blob after porting
//! (PLAN §5.4). Refuses entries still marked `todo`.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use globset::GlobBuilder;

use super::Ctx;
use super::config::UpstreamToml;
use super::portmap::{PortMap, Status};
use super::repo::Upstream;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Files, directories or globs. Repository paths (`src/Raven.Client/Http/…`) or paths
    /// relative to `src/Raven.Client` (`Http/…`, `Documents/Session/**/*.cs`).
    #[arg(required = true)]
    pub paths: Vec<String>,
    /// Set this status first (e.g. `ported`), so porting and stamping are one step.
    #[arg(long)]
    pub status: Option<Status>,
    /// Set the Rust paths (repeatable); replaces the existing list.
    #[arg(long = "rust")]
    pub rust: Vec<String>,
    /// Set the note.
    #[arg(long)]
    pub note: Option<String>,
}

/// The default root for paths given relative to the client project.
pub const CLIENT_ROOT: &str = "src/Raven.Client";

/// Normalizes a user-supplied path: forward slashes, no leading `./` or trailing `/`, and
/// relative to the client project unless it already starts with `src/` or `test/`.
pub fn normalize(p: &str) -> String {
    let p = p.replace('\\', "/");
    let p = p.trim_start_matches("./").trim_end_matches('/');
    if p.starts_with("src/") || p.starts_with("test/") {
        p.to_owned()
    } else {
        format!("{CLIENT_ROOT}/{p}")
    }
}

fn is_glob(p: &str) -> bool {
    p.contains(['*', '?', '[', '{'])
}

/// Which map keys a path argument selects, and whether it names one file exactly.
pub fn select<'a>(map: &'a PortMap, arg: &str) -> Result<(Vec<&'a String>, bool)> {
    let p = normalize(arg);
    if is_glob(&p) {
        let m = GlobBuilder::new(&p)
            .literal_separator(true)
            .build()?
            .compile_matcher();
        return Ok((
            map.entries
                .keys()
                .filter(|k| m.is_match(k.as_str()))
                .collect(),
            false,
        ));
    }
    if let Some((k, _)) = map.entries.get_key_value(&p) {
        return Ok((vec![k], true));
    }
    let prefix = format!("{p}/");
    Ok((
        map.entries
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .collect(),
        false,
    ))
}

/// The outcome of [`apply`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Marked {
    pub stamped: Vec<String>,
    pub skipped_todo: Vec<String>,
}

/// Applies the edits and stamps the pinned blobs. Pure: `tree` is path → blob at the pin.
pub fn apply(map: &mut PortMap, tree: &BTreeMap<String, String>, args: &Args) -> Result<Marked> {
    let mut targets: BTreeMap<String, bool> = BTreeMap::new();
    for arg in &args.paths {
        let (keys, exact) = select(map, arg)?;
        if keys.is_empty() {
            bail!("`{arg}` matches no port-map entry");
        }
        for k in keys {
            let e = targets.entry(k.clone()).or_insert(false);
            *e |= exact;
        }
    }
    // Validate everything before changing anything.
    let mut refused = Vec::new();
    for (path, exact) in &targets {
        let status = args.status.unwrap_or(map.entries[path].status);
        if !tree.contains_key(path) {
            bail!("{path} does not exist at the pinned commit");
        }
        if status == Status::Todo && *exact {
            refused.push(path.clone());
        }
        if status.needs_note() && args.note.is_none() && !map.entries[path].has_note() {
            bail!("{path}: status {status} needs a note (pass --note)");
        }
    }
    if !refused.is_empty() {
        bail!(
            "refusing to mark entries still `todo` (set a status in the port map or pass --status): {}",
            refused.join(", ")
        );
    }
    let mut out = Marked::default();
    for path in targets.keys() {
        let e = map.entries.get_mut(path).expect("selected from the map");
        if let Some(s) = args.status {
            e.status = s;
        }
        if e.status == Status::Todo {
            out.skipped_todo.push(path.clone());
            continue;
        }
        if !args.rust.is_empty() {
            e.rust = args.rust.clone();
        }
        if let Some(n) = &args.note {
            e.note = Some(n.clone());
        }
        e.blob = tree[path].clone();
        out.stamped.push(path.clone());
    }
    Ok(out)
}

pub fn run(ctx: &Ctx, args: Args) -> Result<()> {
    let upstream = UpstreamToml::load(&ctx.upstream_toml())?;
    let repo = Upstream::open(ctx)?;
    let commit = repo.require_commit(&upstream.ravendb.commit)?;
    let tree = repo.tree(&commit, &upstream.tracked_paths.mapped())?;
    let path = ctx.port_map();
    let mut map = PortMap::load(&path)?;
    let marked = apply(&mut map, &tree, &args)?;
    if marked.stamped.is_empty() {
        bail!("nothing to mark: every selected entry is still `todo`");
    }
    map.save(&path)?;
    for p in &marked.stamped {
        println!("stamped {p} @ {}", upstream.ravendb.version);
    }
    for p in &marked.skipped_todo {
        println!("skipped (still todo): {p}");
    }
    println!(
        "{} entries stamped, {} skipped",
        marked.stamped.len(),
        marked.skipped_todo.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::portmap::Entry;

    fn setup() -> (PortMap, BTreeMap<String, String>) {
        let mut map = PortMap::default();
        let mut tree = BTreeMap::new();
        for (p, st) in [
            ("src/Raven.Client/Http/A.cs", Status::Ported),
            ("src/Raven.Client/Http/B.cs", Status::Todo),
            ("src/Raven.Client/Http/Sub/C.cs", Status::Merged),
            ("src/Raven.Client/Json/D.cs", Status::Todo),
        ] {
            let mut e = Entry::todo("old");
            e.status = st;
            e.note = (st == Status::Merged).then(|| "x".into());
            map.entries.insert(p.into(), e);
            tree.insert(p.to_owned(), format!("new-{p}"));
        }
        (map, tree)
    }

    fn args(paths: &[&str]) -> Args {
        Args {
            paths: paths.iter().map(|p| (*p).to_owned()).collect(),
            status: None,
            rust: vec![],
            note: None,
        }
    }

    #[test]
    fn normalizes() {
        assert_eq!(normalize("Http\\A.cs"), "src/Raven.Client/Http/A.cs");
        assert_eq!(normalize("./src/Sparrow/"), "src/Sparrow");
    }

    #[test]
    fn directory_skips_todo_and_stamps_rest() {
        let (mut map, tree) = setup();
        let m = apply(&mut map, &tree, &args(&["Http"])).unwrap();
        assert_eq!(
            m.stamped,
            [
                "src/Raven.Client/Http/A.cs",
                "src/Raven.Client/Http/Sub/C.cs"
            ]
        );
        assert_eq!(m.skipped_todo, ["src/Raven.Client/Http/B.cs"]);
        assert_eq!(
            map.entries["src/Raven.Client/Http/A.cs"].blob,
            "new-src/Raven.Client/Http/A.cs"
        );
        assert_eq!(map.entries["src/Raven.Client/Http/B.cs"].blob, "old");
    }

    #[test]
    fn glob_is_segment_aware() {
        let (mut map, tree) = setup();
        let m = apply(&mut map, &tree, &args(&["Http/*.cs"])).unwrap();
        assert_eq!(m.stamped, ["src/Raven.Client/Http/A.cs"]);
        let m = apply(&mut map, &tree, &args(&["src/Raven.Client/Http/**/*.cs"])).unwrap();
        assert_eq!(m.stamped.len(), 2);
    }

    #[test]
    fn refuses_explicit_todo_and_unknown_paths() {
        let (mut map, tree) = setup();
        let before = map.clone();
        assert!(apply(&mut map, &tree, &args(&["Http/A.cs", "Http/B.cs"])).is_err());
        assert_eq!(map, before, "nothing changes when refused");
        assert!(apply(&mut map, &tree, &args(&["Nope"])).is_err());
    }

    #[test]
    fn status_flag_sets_and_stamps() {
        let (mut map, tree) = setup();
        let mut a = args(&["Json/D.cs"]);
        a.status = Some(Status::Ported);
        a.rust = vec!["crates/ravendb-client/src/json.rs".into()];
        let m = apply(&mut map, &tree, &a).unwrap();
        assert_eq!(m.stamped, ["src/Raven.Client/Json/D.cs"]);
        let e = &map.entries["src/Raven.Client/Json/D.cs"];
        assert_eq!((e.status, e.rust.len()), (Status::Ported, 1));
        a.status = Some(Status::Deferred);
        assert!(apply(&mut map, &tree, &a).is_err(), "deferred needs a note");
    }
}
