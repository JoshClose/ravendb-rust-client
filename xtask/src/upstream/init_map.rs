//! `upstream init-map`: create or refresh `upstream/port-map.toml` from the pinned tag, with a
//! rule-based first triage of the obvious cases (PLAN §5.2, §4.6).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use globset::{GlobBuilder, GlobMatcher};

use super::Ctx;
use super::config::UpstreamToml;
use super::portmap::{Entry, PortMap, Status, format_counts};
use super::repo::Upstream;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Drop entries whose upstream file no longer exists, even ported ones (by default only
    /// vanished `todo` entries are dropped; the rest stay so `verify` flags them).
    #[arg(long)]
    pub prune: bool,
}

/// A path rule of the first triage. Patterns are globs over repository paths, where `*` stays
/// within one path segment and `**` crosses segments.
struct Rule {
    patterns: &'static [&'static str],
    status: Status,
    note: &'static str,
}

const LINQ_NOTE: &str =
    "LINQ provider: needs expression trees; replaced by the query builder and raw RQL (PLAN §4.6)";

/// Applied in order; the first match wins. The sync/async rule ([`async_counterpart`]) runs
/// after these.
const RULES: &[Rule] = &[
    Rule {
        patterns: &["src/Raven.Client/Documents/Linq/**"],
        status: Status::NotApplicable,
        note: LINQ_NOTE,
    },
    Rule {
        patterns: &["src/Raven.Client/Documents/LinqExtensions.cs"],
        status: Status::NotApplicable,
        note: "LINQ query extensions on IRavenQueryable; replaced by the query builder (PLAN §4.6)",
    },
    Rule {
        patterns: &["src/Raven.Client/Documents/Queries/Highlighting/LinqQueryHighlightings.cs"],
        status: Status::NotApplicable,
        note: "highlighting helper for LINQ queries only; the query builder covers highlighting (PLAN §4.6)",
    },
    Rule {
        patterns: &[
            "src/Raven.Client/Documents/Indexes/ExpressionStringBuilder.cs",
            "src/Raven.Client/Documents/Indexes/ExpressionOperatorPrecedence*.cs",
        ],
        status: Status::NotApplicable,
        note: "turns LINQ expression trees into index definition strings; Rust index maps are strings (PLAN §4.6)",
    },
    Rule {
        patterns: &["src/Raven.Client/Extensions/ExpressionExtensions.cs"],
        status: Status::NotApplicable,
        note: "expression-tree helpers for LINQ; Rust has no expression trees (PLAN §4.6)",
    },
    Rule {
        patterns: &[
            "src/Raven.Client/Util/JavascriptConversionExtensions.cs",
            "src/Raven.Client/Extensions/PropertyNameConventionJavaScriptCompilationExtension.cs",
        ],
        status: Status::NotApplicable,
        note: "Lambda2Js expression-to-JavaScript translation; Rust uses JavaScript patch scripts (PLAN §4.6)",
    },
    Rule {
        patterns: &["src/Raven.Client/Json/Serialization/NewtonsoftJson/**"],
        status: Status::NotApplicable,
        note: "Newtonsoft.Json serialization glue; replaced by serde (PLAN §4.6)",
    },
    Rule {
        patterns: &["src/*/Properties/AssemblyInfo*.cs"],
        status: Status::NotApplicable,
        note: "assembly attributes (InternalsVisibleTo, platform); nothing to port",
    },
    Rule {
        patterns: &["src/Raven.Client/Properties/VersionInfo.cs"],
        status: Status::NotApplicable,
        note: "assembly version attributes; replaced by RAVENDB_CLIENT_VERSION, set by `upstream bump`",
    },
    Rule {
        patterns: &[
            "src/*/*.csproj",
            "src/*/*.nuspec.template",
            "src/*/*.targets",
        ],
        status: Status::NotApplicable,
        note: "MSBuild/NuGet packaging file; nothing to port (check changes for new dependencies)",
    },
    Rule {
        patterns: &["src/Raven.Embedded/**"],
        status: Status::NotApplicable,
        note: "Raven.Embedded ships a .NET server; a later ravendb-embedded crate downloads and runs the server binary instead (PLAN §4.6)",
    },
    Rule {
        patterns: &["src/Sparrow/Json/**"],
        status: Status::NotApplicable,
        note: "Sparrow blittable JSON format and JSON context machinery; replaced by serde (PLAN §4.6)",
    },
    Rule {
        patterns: &["src/Sparrow/Logging/**"],
        status: Status::NotApplicable,
        note: "Sparrow logging infrastructure; the Rust client uses tracing (PLAN §4.3)",
    },
    Rule {
        patterns: &["src/Sparrow/LowMemory/**"],
        status: Status::NotApplicable,
        note: "process low-memory monitoring for the server; not part of a Rust client",
    },
    Rule {
        patterns: &["src/Sparrow/Platform/Sodium*.cs"],
        status: Status::NotApplicable,
        note: "libsodium P/Invoke bindings used by the server; not part of a Rust client",
    },
    Rule {
        patterns: &[
            "src/Sparrow/Memory.cs",
            "src/Sparrow/UnmanagedMemory.cs",
            "src/Sparrow/UnmanagedPointer.cs",
            "src/Sparrow/AdvInstructionSet.cs",
            "src/Sparrow/Utils/NativeMemory.cs",
            "src/Sparrow/Utils/NativeMemoryCleaner.cs",
            "src/Sparrow/Utils/DynamicNativeLibraryResolver.cs",
        ],
        status: Status::NotApplicable,
        note: "unmanaged-memory, SIMD and native-library primitives of the .NET runtime; Rust manages memory itself",
    },
];

/// The triage decision for a new (or untouched) entry, if any rule applies.
fn triage(
    path: &str,
    files: &BTreeSet<String>,
    rules: &[(Vec<GlobMatcher>, &Rule)],
) -> Option<(Status, String)> {
    for (matchers, rule) in rules {
        if matchers.iter().any(|m| m.is_match(path)) {
            return Some((rule.status, rule.note.to_owned()));
        }
    }
    async_counterpart(path, files).map(|other| {
        (
            Status::Merged,
            format!("sync counterpart of `{other}`; Rust has one async API, so this maps to the same module (PLAN §4.4)"),
        )
    })
}

/// For a sync C# file, the file name of its async counterpart in the same directory, if there
/// is one: `DocumentSession.Load.cs` → `AsyncDocumentSession.Load.cs`, `IDocumentSession.cs` →
/// `IAsyncDocumentSession.cs`, `DocumentSessionAttachments.cs` →
/// `DocumentSessionAttachmentsAsync.cs`.
pub fn async_counterpart(path: &str, files: &BTreeSet<String>) -> Option<String> {
    if !path.starts_with("src/Raven.Client/") {
        return None;
    }
    let (dir, file) = path.rsplit_once('/')?;
    let name = file.strip_suffix(".cs")?;
    let (stem, rest) = match name.split_once('.') {
        Some((stem, rest)) => (stem, format!(".{rest}")),
        None => (name, String::new()),
    };
    let mut candidates = vec![format!("Async{name}")];
    let mut chars = name.chars();
    if chars.next() == Some('I') && chars.next().is_some_and(char::is_uppercase) {
        candidates.push(format!("IAsync{}", &name[1..]));
    }
    candidates.push(format!("{stem}Async{rest}"));
    candidates
        .into_iter()
        .map(|c| format!("{c}.cs"))
        .find(|c| c != file && files.contains(&format!("{dir}/{c}")))
}

fn compile_rules() -> Result<Vec<(Vec<GlobMatcher>, &'static Rule)>> {
    RULES
        .iter()
        .map(|rule| {
            let matchers = rule
                .patterns
                .iter()
                .map(|p| {
                    Ok(GlobBuilder::new(p)
                        .literal_separator(true)
                        .build()?
                        .compile_matcher())
                })
                .collect::<Result<Vec<_>>>()?;
            Ok((matchers, rule))
        })
        .collect()
}

/// The outcome of refreshing a map against the pinned tree.
#[derive(Debug, Default)]
pub struct Refresh {
    pub map: PortMap,
    pub added: usize,
    pub retriaged: usize,
    pub kept_vanished: Vec<String>,
    pub dropped_vanished: Vec<String>,
    pub triage: BTreeMap<String, usize>,
}

/// Refreshes `old` against `tree` (path → blob at the pin). Pure: no I/O.
///
/// - New files are added as `todo` with the pinned blob, then triaged.
/// - Existing entries keep `status`, `rust` and `note`. A `todo` entry gets the pinned blob, and
///   one without `rust` or `note` is triaged again, so improved rules reach it.
/// - Vanished `todo` entries are dropped; other vanished entries are kept (so `verify` flags
///   them) unless `prune` is set.
pub fn refresh(old: &PortMap, tree: &BTreeMap<String, String>, prune: bool) -> Result<Refresh> {
    let rules = compile_rules()?;
    let files: BTreeSet<String> = tree.keys().cloned().collect();
    let mut out = Refresh::default();
    for (path, blob) in tree {
        let mut entry = match old.entries.get(path) {
            Some(e) => e.clone(),
            None => {
                out.added += 1;
                Entry::todo(blob)
            }
        };
        let untouched =
            entry.status == Status::Todo && entry.rust.is_empty() && entry.note.is_none();
        if entry.status == Status::Todo {
            entry.blob = blob.clone();
        }
        if untouched && let Some((status, note)) = triage(path, &files, &rules) {
            if old.entries.contains_key(path) {
                out.retriaged += 1;
            }
            *out.triage.entry(status.as_str().to_owned()).or_default() += 1;
            entry.status = status;
            entry.note = Some(note);
        }
        out.map.entries.insert(path.clone(), entry);
    }
    for (path, entry) in &old.entries {
        if tree.contains_key(path) {
            continue;
        }
        if prune || entry.status == Status::Todo {
            out.dropped_vanished.push(path.clone());
        } else {
            out.kept_vanished.push(path.clone());
            out.map.entries.insert(path.clone(), entry.clone());
        }
    }
    Ok(out)
}

pub fn run(ctx: &Ctx, args: Args) -> Result<()> {
    let upstream = UpstreamToml::load(&ctx.upstream_toml())?;
    let repo = Upstream::open(ctx)?;
    let commit = repo.require_commit(&upstream.ravendb.commit)?;
    let tree = repo.tree(&commit, &upstream.tracked_paths.mapped())?;
    anyhow::ensure!(
        !tree.is_empty(),
        "no files under the mapped tracked paths at {commit}"
    );

    let path = ctx.port_map();
    let old = PortMap::load_or_default(&path)?;
    let r = refresh(&old, &tree, args.prune)?;
    r.map.save(&path)?;

    println!(
        "port map: {} entries for {} ({} new, {} kept)",
        r.map.entries.len(),
        upstream.ravendb.version,
        r.added,
        tree.len() - r.added
    );
    if !r.triage.is_empty() {
        let parts: Vec<String> = r.triage.iter().map(|(s, n)| format!("{s} {n}")).collect();
        println!(
            "triage applied: {} (of which {} re-triaged existing entries)",
            parts.join(", "),
            r.retriaged
        );
    }
    println!("status totals: {}", format_counts(&r.map.counts()));
    for p in &r.dropped_vanished {
        println!("vanished upstream, dropped: {p}");
    }
    for p in &r.kept_vanished {
        println!("vanished upstream, kept for review (verify will fail until handled): {p}");
    }
    println!("wrote {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|p| (*p).to_owned()).collect()
    }

    #[test]
    fn async_counterparts() {
        let s = "src/Raven.Client/Documents/Session/";
        let f = files(&[
            &format!("{s}DocumentSession.Load.cs"),
            &format!("{s}AsyncDocumentSession.Load.cs"),
            &format!("{s}IDocumentSession.cs"),
            &format!("{s}IAsyncDocumentSession.cs"),
            &format!("{s}DocumentSessionAttachments.cs"),
            &format!("{s}DocumentSessionAttachmentsAsync.cs"),
            &format!("{s}InMemoryDocumentSessionOperations.cs"),
            "src/Raven.Client/Util/AsyncHelpers.cs",
        ]);
        let get = |p: &str| async_counterpart(&format!("{s}{p}"), &f);
        assert_eq!(
            get("DocumentSession.Load.cs").as_deref(),
            Some("AsyncDocumentSession.Load.cs")
        );
        assert_eq!(
            get("IDocumentSession.cs").as_deref(),
            Some("IAsyncDocumentSession.cs")
        );
        assert_eq!(
            get("DocumentSessionAttachments.cs").as_deref(),
            Some("DocumentSessionAttachmentsAsync.cs")
        );
        assert_eq!(get("AsyncDocumentSession.Load.cs"), None);
        assert_eq!(get("InMemoryDocumentSessionOperations.cs"), None);
        assert_eq!(
            async_counterpart("src/Raven.Client/Util/AsyncHelpers.cs", &f),
            None
        );
    }

    #[test]
    fn refresh_preserves_and_triages() {
        let mut old = PortMap::default();
        old.entries.insert(
            "src/Raven.Client/Http/RequestExecutor.cs".into(),
            Entry {
                rust: vec!["crates/x.rs".into()],
                status: Status::Ported,
                blob: "old".into(),
                note: None,
            },
        );
        old.entries
            .insert("src/Raven.Client/Gone.cs".into(), Entry::todo("g"));
        old.entries.insert(
            "src/Raven.Client/GonePorted.cs".into(),
            Entry {
                rust: vec![],
                status: Status::Ported,
                blob: "g".into(),
                note: None,
            },
        );
        old.entries
            .insert("src/Raven.Client/Util/Size.cs".into(), Entry::todo("s0"));
        let tree: BTreeMap<String, String> = [
            ("src/Raven.Client/Http/RequestExecutor.cs", "new"),
            ("src/Raven.Client/Util/Size.cs", "s1"),
            ("src/Raven.Client/Documents/Linq/RavenQueryProvider.cs", "l"),
            ("src/Raven.Client/Documents/Session/DocumentSession.cs", "d"),
            (
                "src/Raven.Client/Documents/Session/AsyncDocumentSession.cs",
                "a",
            ),
            ("src/Raven.Client/Raven.Client.csproj", "p"),
            ("src/Sparrow/Json/BlittableJsonReaderObject.cs", "b"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
        .collect();
        let r = refresh(&old, &tree, false).unwrap();
        let m = &r.map.entries;
        // Ported entry untouched, blob included.
        assert_eq!(m["src/Raven.Client/Http/RequestExecutor.cs"].blob, "old");
        assert_eq!(
            m["src/Raven.Client/Http/RequestExecutor.cs"].status,
            Status::Ported
        );
        // Todo entry gets the new blob.
        assert_eq!(m["src/Raven.Client/Util/Size.cs"].blob, "s1");
        assert_eq!(m["src/Raven.Client/Util/Size.cs"].status, Status::Todo);
        assert_eq!(
            m["src/Raven.Client/Documents/Linq/RavenQueryProvider.cs"].status,
            Status::NotApplicable
        );
        assert_eq!(
            m["src/Raven.Client/Documents/Session/DocumentSession.cs"].status,
            Status::Merged
        );
        assert!(
            m["src/Raven.Client/Documents/Session/DocumentSession.cs"]
                .note
                .as_deref()
                .unwrap()
                .contains("AsyncDocumentSession.cs")
        );
        assert_eq!(
            m["src/Raven.Client/Documents/Session/AsyncDocumentSession.cs"].status,
            Status::Todo
        );
        assert_eq!(
            m["src/Raven.Client/Raven.Client.csproj"].status,
            Status::NotApplicable
        );
        assert_eq!(
            m["src/Sparrow/Json/BlittableJsonReaderObject.cs"].status,
            Status::NotApplicable
        );
        assert!(
            m.values()
                .filter(|e| e.status.needs_note())
                .all(Entry::has_note)
        );
        assert_eq!(r.added, 5);
        assert_eq!(r.dropped_vanished, ["src/Raven.Client/Gone.cs"]);
        assert_eq!(r.kept_vanished, ["src/Raven.Client/GonePorted.cs"]);
        assert!(m.contains_key("src/Raven.Client/GonePorted.cs"));

        let pruned = refresh(&old, &tree, true).unwrap();
        assert!(
            !pruned
                .map
                .entries
                .contains_key("src/Raven.Client/GonePorted.cs")
        );

        // Idempotent.
        let again = refresh(&r.map, &tree, false).unwrap();
        assert_eq!(again.map, r.map);
        assert_eq!(again.added, 0);
    }
}
