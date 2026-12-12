//! `cargo xtask api-dump` and `cargo xtask api-diff`. See PLAN.md §5.3.
//!
//! `api-dump <version>` runs `tools/api-extractor` (a .NET 10 console app built on
//! `MetadataLoadContext`), which downloads `RavenDB.Client.<version>.nupkg` into `.upstream/nuget/`
//! and writes a deterministic snapshot of the public API to `upstream/api/<version>.json`.
//!
//! `api-diff <from> <to>` compares two snapshots and prints the differences grouped by namespace,
//! as plain text or as self-contained markdown (embedded in the sync reports).
//!
//! # Snapshot shape (`format: 1`)
//!
//! ```text
//! {
//!   "format": 1,
//!   "package": { "id", "version", "target_framework", "files" },
//!   "assembly": { "name", "version", "public_key_token", "file_version", "informational_version", "references" },
//!   "dependencies": [{ "id", "version", "target_framework" }],
//!   "warnings": { "unresolved_assemblies": [...], "degraded": 0 },
//!   "types": { "<reflection full name, e.g. Ns.Outer+Inner`1>": <type>, ... }   // sorted by key
//! }
//! ```
//!
//! A type has `namespace`, `name` (C# name inside the namespace, such as `Outer.Inner<T>`), `kind`
//! (`class`, `struct`, `interface`, `enum`, `delegate`) and, when not empty or default:
//! `visibility` (absent means public), `modifiers`, `generic_parameters` (`{name, variance,
//! constraints}`), `base_type` and `base_type_id` (the base type's key in `types`, when it is
//! dumped too), `interfaces`, `declaring_type`, `nested_types`, `obsolete` (`{message, error}`),
//! `attributes`, enum `underlying_type` and `values` (`{name, value}`), delegate `invoke`
//! (`{return_type, parameters}`), and the member lists `constructors`, `properties` (`{name, type,
//! get, set, init, modifiers, parameters}`), `fields` (`{name, type, visibility, modifiers, value}`),
//! `events` (`{name, type, visibility, modifiers}`) and `methods` (`{name, visibility, modifiers,
//! return_type, generic_parameters, parameters}`). Parameters are `{name, type, modifier, default}`.
//! Type names are C# names: keywords for primitives, full names otherwise, `T?` for nullable value
//! types and `(A, B)` for value tuples. Members are declared-only: to collect the properties a DTO
//! serializes, follow `base_type_id` up the chain.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};
use serde::Deserialize;

use crate::util;

/// The snapshot format this module understands.
const FORMAT: u32 = 1;

#[derive(Debug, Args)]
pub struct DumpArgs {
    /// RavenDB.Client NuGet version, e.g. 6.2.24.
    pub version: String,
    /// Write the snapshot here instead of upstream/api/<version>.json.
    #[arg(long, value_name = "FILE")]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct DiffArgs {
    /// The older snapshot: a version in upstream/api/ (e.g. 6.2.24) or a path to a .json file.
    pub from: String,
    /// The newer snapshot: a version in upstream/api/ (e.g. 7.2.11) or a path to a .json file.
    pub to: String,
    /// Output format. `markdown` is self-contained, for embedding in sync reports.
    #[arg(long, value_enum, default_value_t = Format::Text)]
    pub format: Format,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Text,
    Markdown,
}

pub fn dump(args: DumpArgs) -> Result<()> {
    validate_version(&args.version)?;
    let root = util::workspace_root();
    let output = match args.output {
        Some(path) => std::path::absolute(&path)
            .with_context(|| format!("invalid output path {}", path.display()))?,
        None => snapshot_path(&root, &args.version),
    };
    let project = root.join("tools").join("api-extractor");
    let cache = root.join(".upstream").join("nuget");

    let status = Command::new("dotnet")
        .args(["run", "-c", "Release", "--project"])
        .arg(&project)
        .arg("--")
        .arg(&args.version)
        .arg("--output")
        .arg(&output)
        .arg("--cache-dir")
        .arg(&cache)
        .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        .env("DOTNET_NOLOGO", "1")
        .status()
        .context("failed to run `dotnet`; is the .NET 10 SDK installed?")?;
    if !status.success() {
        bail!("api-extractor failed ({status})");
    }

    // Make sure what we wrote is something api-diff can read.
    let snapshot = Snapshot::load(&output)?;
    eprintln!(
        "{} {} ({}): {} types",
        snapshot.package.id,
        snapshot.package.version,
        snapshot.package.target_framework,
        snapshot.types.len()
    );
    if let Some(warning) = snapshot.warning() {
        eprintln!("warning: {warning}");
    }
    Ok(())
}

pub fn diff(args: DiffArgs) -> Result<()> {
    let root = util::workspace_root();
    let from = resolve_snapshot(&root, &args.from)?;
    let to = resolve_snapshot(&root, &args.to)?;
    print!("{}", render_diff(&from, &to, args.format)?);
    Ok(())
}

/// Diffs two snapshot files and renders the result. Other xtask commands (the sync report) can
/// call this directly instead of running `api-diff`.
pub fn render_diff(from: &Path, to: &Path, format: Format) -> Result<String> {
    let from = Snapshot::load(from)?;
    let to = Snapshot::load(to)?;
    let diff = ApiDiff::compute(&from, &to);
    Ok(match format {
        Format::Text => diff.render_text(&from, &to),
        Format::Markdown => diff.render_markdown(&from, &to),
    })
}

fn validate_version(version: &str) -> Result<()> {
    let ok = !version.is_empty()
        && version.starts_with(|c: char| c.is_ascii_digit())
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if !ok {
        bail!("`{version}` doesn't look like a NuGet version (expected something like 7.2.11)");
    }
    Ok(())
}

fn snapshot_path(root: &Path, version: &str) -> PathBuf {
    root.join("upstream")
        .join("api")
        .join(format!("{version}.json"))
}

/// A snapshot argument is either a path to a `.json` file or a version in `upstream/api/`.
fn resolve_snapshot(root: &Path, arg: &str) -> Result<PathBuf> {
    let looks_like_path = arg.ends_with(".json") || arg.contains('/') || arg.contains('\\');
    let path = if looks_like_path {
        PathBuf::from(arg)
    } else {
        snapshot_path(root, arg)
    };
    if !path.is_file() {
        if looks_like_path {
            bail!("snapshot {} does not exist", path.display());
        }
        bail!(
            "no snapshot for {arg}: {} does not exist (create it with `cargo xtask api-dump {arg}`)",
            path.display()
        );
    }
    Ok(path)
}

// ---- snapshot model (only what the diff needs; serde ignores the rest) ----------------------------

#[derive(Debug, Deserialize)]
struct Snapshot {
    format: u32,
    package: Package,
    #[serde(default)]
    warnings: Warnings,
    types: BTreeMap<String, TypeEntry>,
}

#[derive(Debug, Deserialize)]
struct Package {
    id: String,
    version: String,
    target_framework: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Warnings {
    unresolved_assemblies: Vec<String>,
    degraded: u64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TypeEntry {
    namespace: String,
    name: String,
    kind: String,
    visibility: Option<String>,
    modifiers: Vec<String>,
    generic_parameters: Vec<GenericParameter>,
    base_type: Option<String>,
    interfaces: Vec<String>,
    obsolete: Option<Obsolete>,
    attributes: Vec<String>,
    underlying_type: Option<String>,
    values: Vec<EnumValue>,
    invoke: Option<Invoke>,
    constructors: Vec<Member>,
    properties: Vec<Member>,
    fields: Vec<Member>,
    events: Vec<Member>,
    methods: Vec<Member>,
    unreadable: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct GenericParameter {
    name: String,
    variance: Option<String>,
    constraints: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct Obsolete {
    message: Option<String>,
    error: bool,
    diagnostic_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct EnumValue {
    name: String,
    value: serde_json::Number,
    #[serde(default)]
    obsolete: Option<Obsolete>,
    #[serde(default)]
    attributes: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct Invoke {
    return_type: String,
    parameters: Vec<Parameter>,
}

/// One member of any kind; each kind uses a subset of the fields.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct Member {
    name: String,
    #[serde(rename = "type")]
    ty: Option<String>,
    return_type: Option<String>,
    visibility: Option<String>,
    get: Option<String>,
    set: Option<String>,
    init: bool,
    modifiers: Vec<String>,
    generic_parameters: Vec<GenericParameter>,
    parameters: Vec<Parameter>,
    value: Option<String>,
    obsolete: Option<Obsolete>,
    attributes: Vec<String>,
    unreadable: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct Parameter {
    name: String,
    #[serde(rename = "type")]
    ty: String,
    modifier: Option<String>,
    default: Option<String>,
}

impl Snapshot {
    fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read snapshot {}", path.display()))?;
        Self::parse(&text).with_context(|| format!("invalid snapshot {}", path.display()))
    }

    fn parse(text: &str) -> Result<Self> {
        let snapshot: Snapshot = serde_json::from_str(text)?;
        if snapshot.format != FORMAT {
            bail!(
                "snapshot format {} is not supported (expected {FORMAT}); regenerate it with `cargo xtask api-dump`",
                snapshot.format
            );
        }
        Ok(snapshot)
    }

    /// A one-line warning if the extractor couldn't resolve everything for this snapshot.
    fn warning(&self) -> Option<String> {
        let unresolved = self.warnings.unresolved_assemblies.len();
        let degraded = self.warnings.degraded;
        (unresolved > 0 || degraded > 0).then(|| {
            format!(
                "snapshot {} has {unresolved} unresolved assembly references and {degraded} degraded entries; some names may be imprecise",
                self.package.version
            )
        })
    }
}

// ---- diff -------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Op {
    Added,
    Removed,
    Changed,
    /// A change better described by a sentence than by "Changed …" (e.g. "now obsolete").
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Code(String),
    Arrow,
}

fn text(s: impl Into<String>) -> Part {
    Part::Text(s.into())
}

fn code(s: impl Into<String>) -> Part {
    Part::Code(s.into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    op: Op,
    /// Whether this is a member-level change (counted in the summary).
    member: bool,
    parts: Vec<Part>,
}

#[derive(Debug)]
struct TypeDiff {
    op: Op,
    /// The type's name inside its namespace, e.g. `Constants.Documents`.
    name: String,
    /// E.g. `static class`.
    kind: String,
    changes: Vec<Change>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Counts {
    types_added: usize,
    types_removed: usize,
    types_changed: usize,
    members_added: usize,
    members_removed: usize,
    members_changed: usize,
}

#[derive(Debug, Default)]
struct ApiDiff {
    namespaces: BTreeMap<String, Vec<TypeDiff>>,
    counts: Counts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MemberKind {
    Constructor,
    Property,
    Field,
    Event,
    Method,
}

impl ApiDiff {
    fn compute(from: &Snapshot, to: &Snapshot) -> Self {
        let mut diff = ApiDiff::default();
        for (id, old) in &from.types {
            if !to.types.contains_key(id) {
                diff.counts.types_removed += 1;
                diff.push(old, Op::Removed, Vec::new());
            }
        }
        for (id, new) in &to.types {
            match from.types.get(id) {
                None => {
                    diff.counts.types_added += 1;
                    diff.push(new, Op::Added, Vec::new());
                }
                Some(old) => {
                    let changes = diff_type(old, new);
                    if !changes.is_empty() {
                        diff.counts.types_changed += 1;
                        for change in changes.iter().filter(|c| c.member) {
                            match change.op {
                                Op::Added => diff.counts.members_added += 1,
                                Op::Removed => diff.counts.members_removed += 1,
                                Op::Changed | Op::Note => diff.counts.members_changed += 1,
                            }
                        }
                        diff.push(new, Op::Changed, changes);
                    }
                }
            }
        }
        for types in diff.namespaces.values_mut() {
            types.sort_by(|a, b| a.op.cmp(&b.op).then_with(|| a.name.cmp(&b.name)));
        }
        diff
    }

    fn push(&mut self, entry: &TypeEntry, op: Op, changes: Vec<Change>) {
        let namespace = if entry.namespace.is_empty() {
            "(global namespace)".to_owned()
        } else {
            entry.namespace.clone()
        };
        self.namespaces
            .entry(namespace)
            .or_default()
            .push(TypeDiff {
                op,
                name: entry.name.clone(),
                kind: type_kind_words(entry),
                changes,
            });
    }

    fn summary(&self) -> String {
        let c = &self.counts;
        format!(
            "{} types added, {} removed, {} changed; {} members added, {} removed, {} changed.",
            c.types_added,
            c.types_removed,
            c.types_changed,
            c.members_added,
            c.members_removed,
            c.members_changed
        )
    }

    fn render_markdown(&self, from: &Snapshot, to: &Snapshot) -> String {
        let mut out = format!(
            "## API changes: {} {} → {}\n\n",
            to.package.id, from.package.version, to.package.version
        );
        out += &format!(
            "Compared the public API of {} (lib/{}) with {} (lib/{}) using `cargo xtask api-diff`. ",
            code_span(&from.package.version),
            from.package.target_framework,
            code_span(&to.package.version),
            to.package.target_framework
        );
        if self.namespaces.is_empty() {
            out += "No public API differences.\n";
        } else {
            out += &self.summary();
            out.push('\n');
        }
        for snapshot in [from, to] {
            if let Some(warning) = snapshot.warning() {
                out += &format!("\n> **Warning:** {warning}.\n");
            }
        }

        for (namespace, types) in &self.namespaces {
            out += &format!("\n### {}\n\n", code_span(namespace));
            for t in types {
                let verb = match t.op {
                    Op::Added => "Added",
                    Op::Removed => "Removed",
                    Op::Changed | Op::Note => "Changed",
                };
                out += &format!("- {verb} {} {}\n", t.kind, code_span(&t.name));
                for change in &t.changes {
                    out += "  - ";
                    out += &render_change(change, Format::Markdown);
                    out.push('\n');
                }
            }
        }
        out
    }

    fn render_text(&self, from: &Snapshot, to: &Snapshot) -> String {
        let mut out = format!(
            "API diff: {} {} ({}) -> {} ({})\n",
            to.package.id,
            from.package.version,
            from.package.target_framework,
            to.package.version,
            to.package.target_framework
        );
        if self.namespaces.is_empty() {
            out += "No public API differences.\n";
        } else {
            out += &self.summary();
            out.push('\n');
        }
        for snapshot in [from, to] {
            if let Some(warning) = snapshot.warning() {
                out += &format!("warning: {warning}\n");
            }
        }

        for (namespace, types) in &self.namespaces {
            out += &format!("\n{namespace}\n");
            for t in types {
                out += &format!(
                    "  {} {} {}\n",
                    marker(t.op),
                    t.kind,
                    code_span_plain(&t.name)
                );
                for change in &t.changes {
                    out += "      ";
                    out += &render_change(change, Format::Text);
                    out.push('\n');
                }
            }
        }
        out
    }
}

fn marker(op: Op) -> char {
    match op {
        Op::Added => '+',
        Op::Removed => '-',
        Op::Changed | Op::Note => '~',
    }
}

fn render_change(change: &Change, format: Format) -> String {
    let mut body = String::new();
    for part in &change.parts {
        match part {
            Part::Text(s) => body += s,
            Part::Code(s) if format == Format::Markdown => body += &code_span(s),
            Part::Code(s) => body += &code_span_plain(s),
            Part::Arrow if format == Format::Markdown => body += " → ",
            Part::Arrow => body += " -> ",
        }
    }
    match format {
        Format::Text => format!("{} {body}", marker(change.op)),
        Format::Markdown => match change.op {
            Op::Added => format!("Added {body}"),
            Op::Removed => format!("Removed {body}"),
            Op::Changed => format!("Changed {body}"),
            Op::Note => capitalize(&body),
        },
    }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A markdown code span that survives backticks inside `s`.
fn code_span(s: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in s.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest + 1);
    let pad = if longest > 0 { " " } else { "" };
    format!("{fence}{pad}{s}{pad}{fence}")
}

/// Plain-text output quotes code with single backticks, without markdown's escaping rules.
fn code_span_plain(s: &str) -> String {
    format!("`{s}`")
}

fn type_kind_words(t: &TypeEntry) -> String {
    let mut words: Vec<&str> = Vec::new();
    if let Some(v) = t.visibility.as_deref().filter(|v| *v != "public") {
        words.push(v);
    }
    words.extend(t.modifiers.iter().map(String::as_str));
    words.push(if t.kind.is_empty() { "type" } else { &t.kind });
    words.join(" ")
}

fn diff_type(old: &TypeEntry, new: &TypeEntry) -> Vec<Change> {
    let mut changes = Vec::new();
    let type_change = |op, parts| Change {
        op,
        member: false,
        parts,
    };

    if old.unreadable != new.unreadable {
        changes.push(type_change(
            Op::Note,
            vec![text(if new.unreadable {
                "could not be read by the extractor in the newer snapshot"
            } else {
                "could not be read by the extractor in the older snapshot"
            })],
        ));
    }
    if old.kind != new.kind {
        changes.push(type_change(
            Op::Changed,
            vec![text("kind "), code(&old.kind), Part::Arrow, code(&new.kind)],
        ));
    }
    let visibility = |t: &TypeEntry| t.visibility.clone().unwrap_or_else(|| "public".into());
    if visibility(old) != visibility(new) {
        changes.push(type_change(
            Op::Changed,
            vec![
                text("visibility "),
                code(visibility(old)),
                Part::Arrow,
                code(visibility(new)),
            ],
        ));
    }
    if old.modifiers != new.modifiers {
        changes.push(type_change(
            Op::Changed,
            vec![
                text("modifiers "),
                code(words_or_none(&old.modifiers)),
                Part::Arrow,
                code(words_or_none(&new.modifiers)),
            ],
        ));
    }
    if old.generic_parameters != new.generic_parameters {
        let render = |gps: &[GenericParameter]| {
            let (names, wheres) = render_generics(gps);
            format!("{}{names}{wheres}", short_name(&new.name))
        };
        changes.push(type_change(
            Op::Changed,
            vec![
                text("generic parameters "),
                code(render(&old.generic_parameters)),
                Part::Arrow,
                code(render(&new.generic_parameters)),
            ],
        ));
    }
    if old.base_type != new.base_type {
        let render = |b: &Option<String>| b.clone().unwrap_or_else(|| "(none)".into());
        changes.push(type_change(
            Op::Changed,
            vec![
                text("base type "),
                code(render(&old.base_type)),
                Part::Arrow,
                code(render(&new.base_type)),
            ],
        ));
    }
    set_changes(
        &old.interfaces,
        &new.interfaces,
        "interface ",
        false,
        &mut changes,
    );
    if let Some(change) = obsolete_change(&old.obsolete, &new.obsolete, Vec::new(), false) {
        changes.push(change);
    }
    let attributes =
        |t: &TypeEntry| -> Vec<String> { t.attributes.iter().map(|a| format!("[{a}]")).collect() };
    set_changes(
        &attributes(old),
        &attributes(new),
        "attribute ",
        false,
        &mut changes,
    );
    if old.underlying_type != new.underlying_type {
        let render = |u: &Option<String>| u.clone().unwrap_or_else(|| "(none)".into());
        changes.push(type_change(
            Op::Changed,
            vec![
                text("underlying type "),
                code(render(&old.underlying_type)),
                Part::Arrow,
                code(render(&new.underlying_type)),
            ],
        ));
    }
    if old.invoke != new.invoke {
        let render = |i: &Option<Invoke>| match i {
            Some(i) => format!(
                "{} Invoke({})",
                i.return_type,
                render_parameters(&i.parameters)
            ),
            None => "(none)".into(),
        };
        changes.push(type_change(
            Op::Changed,
            vec![
                text("delegate signature "),
                code(render(&old.invoke)),
                Part::Arrow,
                code(render(&new.invoke)),
            ],
        ));
    }

    diff_members(
        MemberKind::Constructor,
        &old.constructors,
        &new.constructors,
        new,
        &mut changes,
    );
    diff_members(
        MemberKind::Property,
        &old.properties,
        &new.properties,
        new,
        &mut changes,
    );
    diff_members(
        MemberKind::Field,
        &old.fields,
        &new.fields,
        new,
        &mut changes,
    );
    diff_members(
        MemberKind::Event,
        &old.events,
        &new.events,
        new,
        &mut changes,
    );
    diff_members(
        MemberKind::Method,
        &old.methods,
        &new.methods,
        new,
        &mut changes,
    );
    diff_enum_values(&old.values, &new.values, &mut changes);
    changes
}

fn words_or_none(words: &[String]) -> String {
    if words.is_empty() {
        "(none)".into()
    } else {
        words.join(" ")
    }
}

/// Added and removed entries of a list compared as a set, e.g. interfaces and attributes.
fn set_changes(old: &[String], new: &[String], label: &str, member: bool, out: &mut Vec<Change>) {
    let old: BTreeSet<&String> = old.iter().collect();
    let new: BTreeSet<&String> = new.iter().collect();
    for removed in old.difference(&new) {
        out.push(Change {
            op: Op::Removed,
            member,
            parts: vec![text(label), code(*removed)],
        });
    }
    for added in new.difference(&old) {
        out.push(Change {
            op: Op::Added,
            member,
            parts: vec![text(label), code(*added)],
        });
    }
}

fn render_obsolete(o: &Obsolete) -> String {
    let mut args = Vec::new();
    if let Some(message) = &o.message {
        args.push(format!("{message:?}"));
    }
    if o.error {
        args.push("true".into());
    }
    if let Some(id) = &o.diagnostic_id {
        args.push(format!("DiagnosticId = {id:?}"));
    }
    if args.is_empty() {
        "[Obsolete]".into()
    } else {
        format!("[Obsolete({})]", args.join(", "))
    }
}

/// Describes a change in `[Obsolete]`. `subject` names the member; empty means the type itself.
fn obsolete_change(
    old: &Option<Obsolete>,
    new: &Option<Obsolete>,
    subject: Vec<Part>,
    member: bool,
) -> Option<Change> {
    let (now, no_longer, changed) = if subject.is_empty() {
        ("now obsolete: ", "no longer obsolete", "obsolete message ")
    } else {
        (
            " is now obsolete: ",
            " is no longer obsolete",
            ": obsolete message ",
        )
    };
    let mut parts = subject;
    match (old, new) {
        (None, Some(n)) => parts.extend([text(now), code(render_obsolete(n))]),
        (Some(_), None) => parts.push(text(no_longer)),
        (Some(o), Some(n)) if o != n => parts.extend([
            text(changed),
            code(render_obsolete(o)),
            Part::Arrow,
            code(render_obsolete(n)),
        ]),
        _ => return None,
    }
    Some(Change {
        op: Op::Note,
        member,
        parts,
    })
}

fn member_label(kind: MemberKind, m: &Member) -> &'static str {
    match kind {
        MemberKind::Constructor => "constructor",
        MemberKind::Property if !m.parameters.is_empty() => "indexer",
        MemberKind::Property => "property",
        MemberKind::Field if m.modifiers.iter().any(|x| x == "const") => "constant",
        MemberKind::Field => "field",
        MemberKind::Event => "event",
        MemberKind::Method => "method",
    }
}

/// The identity of a member within its type: what C# overload resolution sees. Parameter names,
/// defaults and return types don't count (except for conversion operators).
fn member_key(kind: MemberKind, m: &Member) -> String {
    let parameters = m
        .parameters
        .iter()
        .map(|p| {
            let ref_kind = p
                .modifier
                .as_deref()
                .and_then(|m| m.split(' ').find(|w| matches!(*w, "ref" | "out" | "in")));
            match ref_kind {
                Some(r) => format!("{r} {}", p.ty),
                None => p.ty.clone(),
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    match kind {
        MemberKind::Constructor => format!(".ctor({parameters})"),
        MemberKind::Method => {
            let arity = match m.generic_parameters.len() {
                0 => String::new(),
                n => format!("`{n}"),
            };
            let mut key = format!("{}{arity}({parameters})", m.name);
            if matches!(m.name.as_str(), "op_Implicit" | "op_Explicit") {
                key += "~";
                key += m.return_type.as_deref().unwrap_or("");
            }
            key
        }
        MemberKind::Property if !m.parameters.is_empty() => format!("{}[{parameters}]", m.name),
        MemberKind::Property | MemberKind::Field | MemberKind::Event => m.name.clone(),
    }
}

fn keyed(kind: MemberKind, members: &[Member]) -> BTreeMap<String, &Member> {
    let mut map = BTreeMap::new();
    for m in members {
        let key = member_key(kind, m);
        let mut unique = key.clone();
        let mut n = 2;
        while map.contains_key(&unique) {
            unique = format!("{key}#{n}");
            n += 1;
        }
        map.insert(unique, m);
    }
    map
}

fn diff_members(
    kind: MemberKind,
    old: &[Member],
    new: &[Member],
    owner: &TypeEntry,
    out: &mut Vec<Change>,
) {
    let old = keyed(kind, old);
    let new = keyed(kind, new);
    let keys: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    for key in keys {
        let change = |op, parts| Change {
            op,
            member: true,
            parts,
        };
        match (old.get(key), new.get(key)) {
            (Some(o), None) => out.push(change(
                Op::Removed,
                vec![
                    text(format!("{} ", member_label(kind, o))),
                    code(render_member(kind, o, owner)),
                ],
            )),
            (None, Some(n)) => out.push(change(
                Op::Added,
                vec![
                    text(format!("{} ", member_label(kind, n))),
                    code(render_member(kind, n, owner)),
                ],
            )),
            (Some(o), Some(n)) if o != n => {
                let label = member_label(kind, n);
                let old_sig = render_member(kind, o, owner);
                let new_sig = render_member(kind, n, owner);
                if old_sig != new_sig {
                    out.push(change(
                        Op::Changed,
                        vec![
                            text(format!("{label} ")),
                            code(&old_sig),
                            Part::Arrow,
                            code(&new_sig),
                        ],
                    ));
                }
                let subject = vec![text(format!("{label} ")), code(&new_sig)];
                if let Some(c) = obsolete_change(&o.obsolete, &n.obsolete, subject.clone(), true) {
                    out.push(c);
                }
                if o.attributes != n.attributes {
                    let mut parts = subject;
                    parts.extend([
                        text(" attributes "),
                        code(bracketed(&o.attributes)),
                        Part::Arrow,
                        code(bracketed(&n.attributes)),
                    ]);
                    out.push(change(Op::Note, parts));
                }
            }
            _ => {}
        }
    }
}

fn bracketed(attributes: &[String]) -> String {
    if attributes.is_empty() {
        "(none)".into()
    } else {
        attributes
            .iter()
            .map(|a| format!("[{a}]"))
            .collect::<Vec<_>>()
            .join("")
    }
}

fn diff_enum_values(old: &[EnumValue], new: &[EnumValue], out: &mut Vec<Change>) {
    let old: BTreeMap<&str, &EnumValue> = old.iter().map(|v| (v.name.as_str(), v)).collect();
    let new: BTreeMap<&str, &EnumValue> = new.iter().map(|v| (v.name.as_str(), v)).collect();
    let names: BTreeSet<&str> = old.keys().chain(new.keys()).copied().collect();
    let render = |v: &EnumValue| format!("{} = {}", v.name, v.value);
    for name in names {
        let change = |op, parts| Change {
            op,
            member: true,
            parts,
        };
        match (old.get(name), new.get(name)) {
            (Some(o), None) => out.push(change(
                Op::Removed,
                vec![text("enum value "), code(render(o))],
            )),
            (None, Some(n)) => out.push(change(
                Op::Added,
                vec![text("enum value "), code(render(n))],
            )),
            (Some(o), Some(n)) => {
                if o.value != n.value {
                    out.push(change(
                        Op::Changed,
                        vec![
                            text("enum value "),
                            code(render(o)),
                            Part::Arrow,
                            code(render(n)),
                        ],
                    ));
                }
                let subject = vec![text("enum value "), code(name)];
                if let Some(c) = obsolete_change(&o.obsolete, &n.obsolete, subject.clone(), true) {
                    out.push(c);
                }
                if o.attributes != n.attributes {
                    let mut parts = subject;
                    parts.extend([
                        text(" attributes "),
                        code(bracketed(&o.attributes)),
                        Part::Arrow,
                        code(bracketed(&n.attributes)),
                    ]);
                    out.push(change(Op::Note, parts));
                }
            }
            (None, None) => {}
        }
    }
}

// ---- C#-like rendering ----------------------------------------------------------------------------

fn render_parameters(parameters: &[Parameter]) -> String {
    parameters
        .iter()
        .map(|p| {
            let mut s = String::new();
            if let Some(m) = &p.modifier {
                s += m;
                s.push(' ');
            }
            s += &p.ty;
            s.push(' ');
            s += &p.name;
            if let Some(d) = &p.default {
                s += " = ";
                s += d;
            }
            s
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// `<T, out U>` and ` where T : class, new()` clauses.
fn render_generics(parameters: &[GenericParameter]) -> (String, String) {
    if parameters.is_empty() {
        return (String::new(), String::new());
    }
    let names = parameters
        .iter()
        .map(|g| match &g.variance {
            Some(v) => format!("{v} {}", g.name),
            None => g.name.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let wheres = parameters
        .iter()
        .filter(|g| !g.constraints.is_empty())
        .map(|g| format!(" where {} : {}", g.name, g.constraints.join(", ")))
        .collect::<String>();
    (format!("<{names}>"), wheres)
}

/// Visibility (omitted when public) and modifiers, each followed by a space.
fn prefix(visibility: Option<&str>, modifiers: &[String]) -> String {
    let mut s = String::new();
    if let Some(v) = visibility.filter(|v| *v != "public") {
        s += v;
        s.push(' ');
    }
    for m in modifiers {
        s += m;
        s.push(' ');
    }
    s
}

fn visibility_rank(v: Option<&str>) -> u8 {
    match v {
        Some("public") => 3,
        Some("protected internal") => 2,
        Some("protected") => 1,
        _ => 0,
    }
}

/// The simple name of a type without generic arguments: `Outer<T>.Inner<U>` → `Inner`.
fn short_name(name: &str) -> &str {
    let mut depth = 0usize;
    let mut start = 0;
    for (i, c) in name.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            '.' if depth == 0 => start = i + 1,
            _ => {}
        }
    }
    let last = &name[start..];
    last.split('<').next().unwrap_or(last)
}

fn render_member(kind: MemberKind, m: &Member, owner: &TypeEntry) -> String {
    if m.unreadable {
        return format!("{} (unreadable)", m.name);
    }
    let ty = m.ty.as_deref().unwrap_or("?");
    match kind {
        MemberKind::Constructor => format!(
            "{}{}({})",
            prefix(m.visibility.as_deref(), &[]),
            short_name(&owner.name),
            render_parameters(&m.parameters)
        ),
        MemberKind::Method => {
            let (generics, wheres) = render_generics(&m.generic_parameters);
            format!(
                "{}{} {}{generics}({}){wheres}",
                prefix(m.visibility.as_deref(), &m.modifiers),
                m.return_type.as_deref().unwrap_or("void"),
                m.name,
                render_parameters(&m.parameters)
            )
        }
        MemberKind::Property => {
            let visibility =
                if visibility_rank(m.get.as_deref()) >= visibility_rank(m.set.as_deref()) {
                    m.get.as_deref()
                } else {
                    m.set.as_deref()
                };
            let accessor = |v: &Option<String>, word: &str| {
                v.as_deref().map(|v| {
                    if Some(v) == visibility {
                        format!("{word};")
                    } else {
                        format!("{v} {word};")
                    }
                })
            };
            let accessors = [
                accessor(&m.get, "get"),
                accessor(&m.set, if m.init { "init" } else { "set" }),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
            let name = if m.parameters.is_empty() {
                m.name.clone()
            } else {
                format!("this[{}]", render_parameters(&m.parameters))
            };
            format!(
                "{}{ty} {name} {{ {accessors} }}",
                prefix(visibility, &m.modifiers)
            )
        }
        MemberKind::Field => {
            let value = m
                .value
                .as_deref()
                .map(|v| format!(" = {v}"))
                .unwrap_or_default();
            format!(
                "{}{ty} {}{value}",
                prefix(m.visibility.as_deref(), &m.modifiers),
                m.name
            )
        }
        MemberKind::Event => format!(
            "{}event {ty} {}",
            prefix(m.visibility.as_deref(), &m.modifiers),
            m.name
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a snapshot from a `types` object.
    fn snapshot(version: &str, types: serde_json::Value) -> Snapshot {
        let json = serde_json::json!({
            "format": 1,
            "package": { "id": "RavenDB.Client", "version": version, "target_framework": "net10.0", "files": [] },
            "assembly": { "name": "Raven.Client" },
            "dependencies": [],
            "warnings": { "unresolved_assemblies": [], "degraded": 0 },
            "types": types,
        });
        Snapshot::parse(&json.to_string()).unwrap()
    }

    fn markdown(from: &Snapshot, to: &Snapshot) -> String {
        ApiDiff::compute(from, to).render_markdown(from, to)
    }

    fn etl_config(properties: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "Raven.Client.Documents.Operations.ETL.RavenEtlConfiguration": {
                "namespace": "Raven.Client.Documents.Operations.ETL",
                "name": "RavenEtlConfiguration",
                "kind": "class",
                "modifiers": ["sealed"],
                "base_type": "Raven.Client.Documents.Operations.ETL.EtlConfiguration<Raven.Client.Documents.Operations.ETL.RavenConnectionString>",
                "base_type_id": "Raven.Client.Documents.Operations.ETL.EtlConfiguration`1",
                "constructors": [{}],
                "properties": properties,
            }
        })
    }

    #[test]
    fn identical_snapshots_have_no_differences() {
        let types = etl_config(
            serde_json::json!([{ "name": "Name", "type": "string", "get": "public", "set": "public" }]),
        );
        let a = snapshot("7.2.10", types.clone());
        let b = snapshot("7.2.11", types);
        let diff = ApiDiff::compute(&a, &b);
        assert!(diff.namespaces.is_empty());
        assert_eq!(diff.counts, Counts::default());
        assert!(markdown(&a, &b).contains("No public API differences."));
        assert!(
            diff.render_text(&a, &b)
                .contains("No public API differences.")
        );
    }

    #[test]
    fn added_property_is_reported_under_its_namespace() {
        let a = snapshot("7.2.10", etl_config(serde_json::json!([])));
        let b = snapshot(
            "7.2.11",
            etl_config(serde_json::json!([
                { "name": "SkipOverwriteIfUnchanged", "type": "bool", "get": "public", "set": "public" },
                { "name": "Id", "type": "long", "get": "public", "set": "protected" }
            ])),
        );
        let md = markdown(&a, &b);
        assert!(
            md.starts_with("## API changes: RavenDB.Client 7.2.10 → 7.2.11\n"),
            "{md}"
        );
        assert!(md.contains("\n### `Raven.Client.Documents.Operations.ETL`\n\n- Changed sealed class `RavenEtlConfiguration`\n"), "{md}");
        assert!(
            md.contains("  - Added property `bool SkipOverwriteIfUnchanged { get; set; }`\n"),
            "{md}"
        );
        assert!(
            md.contains("  - Added property `long Id { get; protected set; }`\n"),
            "{md}"
        );
        assert!(
            md.contains(
                "0 types added, 0 removed, 1 changed; 2 members added, 0 removed, 0 changed."
            ),
            "{md}"
        );
    }

    #[test]
    fn added_and_removed_types() {
        let a = snapshot(
            "6.2.24",
            serde_json::json!({
                "Raven.Client.Old": { "namespace": "Raven.Client", "name": "Old", "kind": "class" }
            }),
        );
        let b = snapshot(
            "7.2.11",
            serde_json::json!({
                "Raven.Client.Documents.AI.AiAgentConfiguration": { "namespace": "Raven.Client.Documents.AI", "name": "AiAgentConfiguration", "kind": "class" },
                "Raven.Client.Documents.AI.AiHelpers": { "namespace": "Raven.Client.Documents.AI", "name": "AiHelpers", "kind": "class", "modifiers": ["static"] }
            }),
        );
        let diff = ApiDiff::compute(&a, &b);
        assert_eq!(diff.counts.types_added, 2);
        assert_eq!(diff.counts.types_removed, 1);
        let md = diff.render_markdown(&a, &b);
        assert!(
            md.contains("### `Raven.Client`\n\n- Removed class `Old`\n"),
            "{md}"
        );
        assert!(md.contains("### `Raven.Client.Documents.AI`\n\n- Added class `AiAgentConfiguration`\n- Added static class `AiHelpers`\n"), "{md}");
        let txt = diff.render_text(&a, &b);
        assert!(
            txt.contains("\nRaven.Client.Documents.AI\n  + class `AiAgentConfiguration`\n"),
            "{txt}"
        );
        assert!(txt.contains("  - class `Old`\n"), "{txt}");
    }

    fn methods_type(methods: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "Raven.Client.Documents.Session.IDocumentSession": {
                "namespace": "Raven.Client.Documents.Session",
                "name": "IDocumentSession",
                "kind": "interface",
                "methods": methods,
            }
        })
    }

    #[test]
    fn overloads_are_matched_by_parameter_types_not_names() {
        let load = |param_name: &str| {
            serde_json::json!([
                { "name": "Load", "return_type": "T", "generic_parameters": [{ "name": "T" }],
                  "parameters": [{ "name": param_name, "type": "string" }] },
                { "name": "Load", "return_type": "System.Collections.Generic.Dictionary<string, T>", "generic_parameters": [{ "name": "T" }],
                  "parameters": [{ "name": "ids", "type": "System.Collections.Generic.IEnumerable<string>" }] }
            ])
        };
        let a = snapshot("1", methods_type(load("id")));
        let b = snapshot("2", methods_type(load("documentId")));
        let diff = ApiDiff::compute(&a, &b);
        let md = diff.render_markdown(&a, &b);
        // A renamed parameter is a change of the same overload, not a removal plus an addition.
        assert_eq!(diff.counts.members_changed, 1, "{md}");
        assert_eq!(
            diff.counts.members_added + diff.counts.members_removed,
            0,
            "{md}"
        );
        assert!(
            md.contains(
                "  - Changed method `T Load<T>(string id)` → `T Load<T>(string documentId)`\n"
            ),
            "{md}"
        );
    }

    #[test]
    fn member_keys() {
        let m = |json: serde_json::Value| serde_json::from_value::<Member>(json).unwrap();
        let try_get = m(serde_json::json!({
            "name": "TryGet", "return_type": "bool",
            "parameters": [{ "name": "key", "type": "string" }, { "name": "value", "type": "T", "modifier": "out" }],
            "generic_parameters": [{ "name": "T" }]
        }));
        assert_eq!(
            member_key(MemberKind::Method, &try_get),
            "TryGet`1(string,out T)"
        );
        let ext = m(serde_json::json!({
            "name": "Boost", "return_type": "T",
            "parameters": [{ "name": "self", "type": "T", "modifier": "this" }, { "name": "f", "type": "float", "default": "1f" }]
        }));
        assert_eq!(member_key(MemberKind::Method, &ext), "Boost(T,float)");
        let indexer = m(
            serde_json::json!({ "name": "Item", "type": "object", "get": "public", "parameters": [{ "name": "key", "type": "string" }] }),
        );
        assert_eq!(member_key(MemberKind::Property, &indexer), "Item[string]");
        assert_eq!(
            render_member(MemberKind::Property, &indexer, &TypeEntry::default()),
            "object this[string key] { get; }"
        );
        let implicit = m(
            serde_json::json!({ "name": "op_Implicit", "return_type": "Facet", "modifiers": ["static"], "parameters": [{ "name": "f", "type": "Facet<T>" }] }),
        );
        assert_eq!(
            member_key(MemberKind::Method, &implicit),
            "op_Implicit(Facet<T>)~Facet"
        );
        let ctor = m(
            serde_json::json!({ "visibility": "protected", "parameters": [{ "name": "x", "type": "int", "default": "0" }] }),
        );
        let owner = TypeEntry {
            name: "Outer<T>.Inner<U>".into(),
            ..TypeEntry::default()
        };
        assert_eq!(member_key(MemberKind::Constructor, &ctor), ".ctor(int)");
        assert_eq!(
            render_member(MemberKind::Constructor, &ctor, &owner),
            "protected Inner(int x = 0)"
        );
    }

    #[test]
    fn changed_signature_enum_values_and_obsolete() {
        let a = snapshot(
            "1",
            serde_json::json!({
                "Raven.Client.Documents.Queries.SearchOperator": {
                    "namespace": "Raven.Client.Documents.Queries", "name": "SearchOperator", "kind": "enum", "underlying_type": "int",
                    "values": [{ "name": "Or", "value": 0 }, { "name": "And", "value": 1 }, { "name": "Gone", "value": 7 }]
                },
                "Raven.Client.Documents.Store": {
                    "namespace": "Raven.Client.Documents", "name": "Store", "kind": "class",
                    "methods": [
                        { "name": "Count", "return_type": "int" },
                        { "name": "Legacy", "return_type": "void" }
                    ],
                    "fields": [{ "name": "Max", "type": "int", "modifiers": ["const"], "value": "5" }]
                }
            }),
        );
        let b = snapshot(
            "2",
            serde_json::json!({
                "Raven.Client.Documents.Queries.SearchOperator": {
                    "namespace": "Raven.Client.Documents.Queries", "name": "SearchOperator", "kind": "enum", "underlying_type": "int",
                    "obsolete": { "message": "Use \"Search\" instead" },
                    "values": [{ "name": "Or", "value": 0 }, { "name": "And", "value": 2 }, { "name": "Not", "value": 3 }]
                },
                "Raven.Client.Documents.Store": {
                    "namespace": "Raven.Client.Documents", "name": "Store", "kind": "class",
                    "methods": [
                        { "name": "Count", "return_type": "long" },
                        { "name": "Legacy", "return_type": "void", "obsolete": { "message": "Don't", "error": true } }
                    ],
                    "fields": [{ "name": "Max", "type": "int", "modifiers": ["const"], "value": "10" }]
                }
            }),
        );
        let diff = ApiDiff::compute(&a, &b);
        let md = diff.render_markdown(&a, &b);
        assert!(md.contains("- Changed enum `SearchOperator`\n  - Now obsolete: `[Obsolete(\"Use \\\"Search\\\" instead\")]`\n"), "{md}");
        assert!(
            md.contains("  - Changed enum value `And = 1` → `And = 2`\n"),
            "{md}"
        );
        assert!(md.contains("  - Removed enum value `Gone = 7`\n"), "{md}");
        assert!(md.contains("  - Added enum value `Not = 3`\n"), "{md}");
        assert!(
            md.contains("  - Changed method `int Count()` → `long Count()`\n"),
            "{md}"
        );
        assert!(
            md.contains(
                "  - Method `void Legacy()` is now obsolete: `[Obsolete(\"Don't\", true)]`\n"
            ),
            "{md}"
        );
        assert!(
            md.contains("  - Changed constant `const int Max = 5` → `const int Max = 10`\n"),
            "{md}"
        );
        assert_eq!(diff.counts.members_added, 1);
        assert_eq!(diff.counts.members_removed, 1);
        assert_eq!(diff.counts.members_changed, 4);

        let txt = diff.render_text(&a, &b);
        assert!(
            txt.contains("  ~ enum `SearchOperator`\n      ~ now obsolete: "),
            "{txt}"
        );
        assert!(
            txt.contains("      ~ method `int Count()` -> `long Count()`\n"),
            "{txt}"
        );
        assert!(txt.contains("      + enum value `Not = 3`\n"), "{txt}");
        assert!(!txt.contains('→'), "text output stays ASCII: {txt}");

        // And back again.
        let md = markdown(&b, &a);
        assert!(md.contains("  - No longer obsolete\n"), "{md}");
        assert!(
            md.contains("  - Method `void Legacy()` is no longer obsolete\n"),
            "{md}"
        );
    }

    #[test]
    fn type_level_changes() {
        let a = snapshot(
            "1",
            serde_json::json!({
                "Ns.Foo`1": { "namespace": "Ns", "name": "Foo<T>", "kind": "class",
                    "generic_parameters": [{ "name": "T" }], "base_type": "Ns.Base", "interfaces": ["System.IDisposable"] }
            }),
        );
        let b = snapshot(
            "2",
            serde_json::json!({
                "Ns.Foo`1": { "namespace": "Ns", "name": "Foo<T>", "kind": "class", "modifiers": ["sealed"],
                    "generic_parameters": [{ "name": "T", "constraints": ["class", "new()"] }],
                    "interfaces": ["System.IAsyncDisposable"], "attributes": ["System.Flags"] }
            }),
        );
        let md = markdown(&a, &b);
        assert!(md.contains("- Changed sealed class `Foo<T>`\n"), "{md}");
        assert!(
            md.contains("  - Changed modifiers `(none)` → `sealed`\n"),
            "{md}"
        );
        assert!(
            md.contains(
                "  - Changed generic parameters `Foo<T>` → `Foo<T> where T : class, new()`\n"
            ),
            "{md}"
        );
        assert!(
            md.contains("  - Changed base type `Ns.Base` → `(none)`\n"),
            "{md}"
        );
        assert!(
            md.contains("  - Removed interface `System.IDisposable`\n"),
            "{md}"
        );
        assert!(
            md.contains("  - Added interface `System.IAsyncDisposable`\n"),
            "{md}"
        );
        assert!(
            md.contains("  - Added attribute `[System.Flags]`\n"),
            "{md}"
        );
        // Type-level changes don't count as member changes.
        assert_eq!(ApiDiff::compute(&a, &b).counts.members_changed, 0);
    }

    #[test]
    fn code_spans_escape_backticks() {
        assert_eq!(code_span("a"), "`a`");
        assert_eq!(code_span("Foo`1"), "`` Foo`1 ``");
        assert_eq!(code_span("a``b"), "``` a``b ```");
    }

    #[test]
    fn short_names() {
        assert_eq!(short_name("DocumentStore"), "DocumentStore");
        assert_eq!(short_name("EtlConfiguration<T>"), "EtlConfiguration");
        assert_eq!(short_name("Outer<A.B>.Inner<C>"), "Inner");
    }

    #[test]
    fn snapshot_arguments() {
        let root = Path::new("/repo");
        assert_eq!(
            snapshot_path(root, "7.2.11"),
            root.join("upstream").join("api").join("7.2.11.json")
        );
        let missing = resolve_snapshot(root, "0.0.0-does-not-exist")
            .unwrap_err()
            .to_string();
        assert!(
            missing.contains("cargo xtask api-dump 0.0.0-does-not-exist"),
            "{missing}"
        );
        let missing = resolve_snapshot(root, "some/dir/x.json")
            .unwrap_err()
            .to_string();
        assert!(missing.contains("does not exist"), "{missing}");
        assert!(validate_version("7.2.11").is_ok());
        assert!(validate_version("7.2.11-rc-72072").is_ok());
        assert!(validate_version("../7.2.11").is_err());
        assert!(validate_version("").is_err());
    }

    #[test]
    fn rejects_unknown_format() {
        let err = Snapshot::parse(r#"{"format": 2, "package": {"id": "x", "version": "1", "target_framework": "net10.0"}, "types": {}}"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("format 2"), "{err}");
    }

    #[test]
    fn degraded_snapshots_carry_a_warning() {
        let mut a = snapshot("1", serde_json::json!({}));
        a.warnings.degraded = 3;
        let b = snapshot("2", serde_json::json!({}));
        let md = markdown(&a, &b);
        assert!(md.contains("> **Warning:** snapshot 1 has 0 unresolved assembly references and 3 degraded entries"), "{md}");
    }

    /// The committed snapshots must stay readable by this module.
    #[test]
    fn committed_snapshots_parse() {
        let dir = util::workspace_root().join("upstream").join("api");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "json") {
                let snapshot = Snapshot::load(&path).unwrap();
                assert!(
                    !snapshot.types.is_empty(),
                    "{} has no types",
                    path.display()
                );
                assert_eq!(
                    snapshot.warning(),
                    None,
                    "{} was extracted with warnings",
                    path.display()
                );
            }
        }
    }
}
