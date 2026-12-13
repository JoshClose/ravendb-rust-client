# RavenDB Rust Client: Project Plan

> Draft 3 · 2026-12-11 · Target lines: every RavenDB line that RavenDB supports. Today that is **6.2** (reference release 6.2.24) and **7.2** (reference release 7.2.11).

## 1. Summary

The goal is a full-featured, async, idiomatic Rust client for RavenDB. We get there by porting the official C# client (`RavenDB.Client`) feature by feature, treating the C# source as the spec.

There is **one release series for each RavenDB line that RavenDB supports**: today `6.2.x` and `7.2.x`. Each series is built from its own branch (`v6.2`, `v7.2`). A change both lines need lands on the oldest branch and is merged forward, the same way upstream works.

The port stays **traceable file by file**, so each new RavenDB release becomes a tool-driven sync that Claude Code can run from start to finish:

1. **A pinned upstream version.** We record exactly which RavenDB release we are synced to.
2. **A port map.** Every C# file points to its Rust counterpart and to the git blob hash it was last synced against.
3. **API surface snapshots.** These are extracted from each NuGet package and diffed between versions.
4. **`cargo xtask` commands.** They turn "a new release is out" into an exact work list.
5. **A Claude Code skill.** It walks through the sync procedure and ends with a pull request.

| Topic | Recommendation |
|---|---|
| Names | Crate `ravendb-client`, mirroring the NuGet package `RavenDB.Client`, plus `ravendb-client-derive`, `ravendb-test-driver` and `ravendb-embedded`. GitHub repository `ravendb-rust-client`, matching RavenDB's own `ravendb-<language>-client` repositories. The name `ravendb` is taken by an abandoned 0.2.x crate (§4.1). |
| Documentation | A website on GitHub Pages, deployed by GitHub Actions. Each line gets an mdBook guide and its rustdoc API reference, and every code sample is compiled and tested (§7). |
| Supported lines | Every line RavenDB supports, listed in `upstream/lines.toml`. Today that is 6.2 (LTS, supported until 2027-06-30) and 7.2 (LTS). |
| Branches | One per line: `v6.2` and `v7.2`, with `v7.2` as the default. Changes merge forward from the oldest line and never backward. |
| Version | `MAJOR.MINOR` follows the RavenDB line (`6.2.x`, `7.2.x`); `PATCH` is our own counter. The exact upstream version is recorded in metadata. Before parity, releases are `6.2.0-alpha.N` and `7.2.0-alpha.N`. |
| Role of NuGet | It signals new releases and supplies the API snapshots. The source of truth for diffs is the matching git tag in `ravendb/ravendb`, which has the same version string. |
| Runtime | Async-first on tokio, with an optional `blocking` facade (Phase 8, ADR-0013). |
| Stack | reqwest (rustls), serde/serde_json, tokio-tungstenite, tokio-rustls, tracing, thiserror |
| Session model | Unit of work with tracked handles (`Doc<T>`), validated by a spike ([ADR-001](docs/adr/0001-session-model.md), accepted). |
| Queries | A builder that generates RQL (a port of the C# token layer), plus raw RQL. A derive macro provides typed field paths. No LINQ. |
| License | MIT, the same as the upstream client, with attribution |

## 2. Research findings that shape the plan

| Area | Finding |
|---|---|
| Upstream repo | The C# client lives in `ravendb/ravendb`. The default branch is `v7.2`. A `v8.0` branch already exists and is still in development. |
| Releases | Each release has a git tag named exactly as the version (`7.2.11` → commit `7f1401d5`) and a GitHub Release. Patch releases come about weekly: 7.2.9 on Nov 27, 7.2.10 on Dec 2, 7.2.11 on Dec 8. The 6.2 line is still patched too. |
| NuGet | The `RavenDB.Client` version is the same as the server version and the git tag. Release candidates look like `7.2.11-rc-72072`. The nuspec records a `repository commit`, but that commit comes from an internal build pipeline and can't be fetched publicly, so we use the tag. |
| Client source size | `src/Raven.Client` has **1,189 `.cs` files (~5.3 MB)**. It also compiles in `src/Sparrow` as a private dependency. The largest areas: `Documents/Session` (192 files, 1.2 MB, roughly doubled by having both sync and async variants), `Documents/Operations` (329 files, 1.1 MB, mostly DTOs and commands), `Documents/Indexes` (386 KB), `Documents/Linq` (257 KB, can't be ported), `Documents/Queries`, `ServerWide/Operations`, `Json/Serialization` (Newtonsoft glue), `Http`. |
| Churn | Patch releases touch few client files. From 7.2.10 to 7.2.11 only 3 files changed under `src/Raven.Client`: `PutCommandDataBase.cs`, `RavenEtlConfiguration.cs`, `VersionInfo.cs`. From 6.2.23 to 6.2.24 only `VersionInfo.cs` changed. Minor releases are large: 7.1.0 → 7.2.0 had about 2,900 commits across the repo. |
| Supported lines | RavenDB's support policy lists two lines. 6.2 LTS was released 2024-09-17 and is supported until 2027-06-30. 7.2 LTS was released 2026-02-02 and has no end date until the next LTS ships. Non-LTS lines are supported for 6 months after the next version, so 7.0 and 7.1 are finished; their last releases were 7.0.9 and 7.1.12. The 6.2 date doesn't quite fit the policy's own rule (3 years after release would suggest late 2027), so it's worth confirming with RavenDB. |
| 6.2 compared with 7.2 | The 6.2.24 client has 1,039 files (~4.5 MB). **849 of them (82 %) are identical in 7.2.11**, 190 differ, and none exists only in 6.2. The 150 files that exist only in 7.2 are mostly AI (61), CDC sink (30), attachments (15), schema validation (8) and vector search. In practice the 6.2 client is the 7.2 client with fewer features and some older code. |
| Upstream branch flow | Upstream has one branch per line and merges older lines forward: `v7.2` regularly gets commits such as "Merge remote-tracking branch 'ravendb/v6.2' into v7.2". Both lines often release on the same day; 6.2.24 and 7.2.11 both came out on 2026-12-08. |
| Recent features | Version 7.x adds AI (agents and conversations, GenAI, embeddings), vector search, CDC sink, queue sinks, schema validation, transactions recording and data archival. Sharding arrived in 6.0. |
| Version header | The C# client sends `Raven-Client-Version` on every request, and the client has a `ClientVersionMismatchException`. We must send a meaningful value: the upstream version we are synced to. |
| Licensing | Under the RavenDB EULA, the client library is MIT "solely in order to communicate with the RavenDB application". The other server software is AGPLv3, which presumably includes the `test/` projects. The NuGet package declares MIT. |
| Other official clients (all MIT) | Node.js is at `7.2.10`. Python is at `7.2.11` and uses versions like `7.2.7.post1` for client-only fixes. Java is at `v7.2.7`. Go and PHP lag behind. They are all ports of the C# client, so they show how to translate C#-isms without LINQ, and their test suites are MIT-licensed ports of the C# tests. **None of them has a 6.2 release**: Node.js stops at 6.0.0, Java at 6.0.2, and Python has no 6.x releases. |
| Compatibility | Since 4.2, a client works with servers of its own version and higher. RavenDB promises source compatibility across minor versions and binary compatibility within one. The 7.x client defaults to zstd HTTP compression; servers 5.4 and older need gzip. |
| Docker | Every release has an exact image tag, such as `ravendb/ravendb:7.2.11-ubuntu.24.04-x64` and `ravendb/ravendb:6.2.24-ubuntu.22.04-x64`. `latest-lts` currently points to 7.2.11, and `6.2-latest` tracks the 6.2 line. |
| crates.io | `ravendb` is version 0.2.16 from January 2023. It is based on Python examples and says it is not for production. `ravendb-client` was free; this project's first release claimed it (§11, decision 14). |
| Local tooling | Rust 1.99.1, .NET SDK 10.0.402, Docker 29.6 and the gh CLI are installed, which covers everything the plan needs. The code lives at https://github.com/JoshClose/ravendb-rust-client. |

## 3. Versions and supported lines

### One release series per supported line

We ship a release series for **every RavenDB line that RavenDB currently supports**. Today those are 6.2 and 7.2. When RavenDB adds a line, we add a series. When a line reaches end of support, its series gets a final release and its branch is frozen.

A single client can't serve every server. RavenDB only guarantees that a client works with servers of its own version *or higher*, so a 7.2 client isn't guaranteed to work with a 6.2 server; 6.2 users need a 6.2 client. Whole features are also missing from 6.2: AI, vector search, the CDC sink and schema validation.

### Does aligning with NuGet make sense?

Yes, and it costs nothing: the NuGet version, the server version and the git tag are the same string. Aligning with RavenDB and aligning with NuGet are one decision. NuGet is still useful for two jobs of its own:

- **Release detection.** `https://api.nuget.org/v3-flatcontainer/ravendb.client/index.json` is the simplest machine-readable answer to "is there a new release?" (ignore entries containing `-rc-`).
- **API snapshots.** The `.nupkg` contains the compiled `Raven.Client.dll` for net8.0 and net10.0. Reflecting over it gives an exact, normalized public API surface for each version, which we can diff (see §5.3).

### Version numbers

Cargo and crates.io impose these limits:
- A published version can never be changed. Build metadata (`+…`) does not make a version distinct, and there are no post-releases.
- Cargo's default caret requirements treat `7.2 → 7.3` as compatible, so a breaking change to the Rust API needs a new major version.

Matching the version exactly (crate `7.2.11` for upstream `7.2.11`) therefore stops working as soon as we need a Rust-only fix, or want to skip or combine upstream releases.

**Recommended scheme:**
- `MAJOR.MINOR` is the RavenDB line the crate targets and is tested against.
- `PATCH` is our own release counter within that line.
- The exact upstream version we are synced to is recorded in several places:
  - `upstream/upstream.toml`
  - `[package.metadata.ravendb]`
  - a `pub const RAVENDB_CLIENT_VERSION: &str` in the crate
  - the CHANGELOG, for example "7.2.3: synced to RavenDB.Client 7.2.14"
  - the `Raven-Client-Version` request header
- Each line publishes its own versions of the same crate: `6.2.x` from branch `v6.2` and `7.2.x` from `v7.2`. crates.io accepts a `6.2.x` release after a `7.2.x` one, and docs.rs keeps documentation for both.
- Releases before parity are `6.2.0-alpha.N` and `7.2.0-alpha.N` (then `-beta.N`). Cargo never picks a pre-release unless asked to.
- Breaking changes to the Rust API happen **only when a new major line starts**. 6.x, 7.x and 8.x are separate semver majors, so the 6.2 and 7.2 APIs can each follow their upstream. A new minor line within a major, such as a future 7.3, must stay source-compatible with 7.2, which matches RavenDB's own promise across minor versions. We enforce it with `cargo-semver-checks` in CI, `#[non_exhaustive]` on results, enums and errors, and builders or `Default` for option types.

Advice for users, which goes in the README:
- **Pin the line with a tilde requirement**: `ravendb-client = "~7.2"`. A plain `"7.2"` is a caret requirement, and it would accept a future 7.3 series, which RavenDB doesn't guarantee to work against a 7.2 server.
- An app moving between servers can use two lines at once through renamed dependencies, for example `ravendb_62 = { package = "ravendb-client", version = "~6.2" }`, because 6.x and 7.x are different semver majors.

| Rust crate | Branch | Synced upstream | Why |
|---|---|---|---|
| `6.2.0-alpha.1`, `7.2.0-alpha.1` | `v6.2`, `v7.2` | 6.2.24, 7.2.11 | First releases on crates.io, published on 2026-12-12: pre-releases that claim the names and prove the release pipeline (§11, decision 14) |
| `7.2.0-alpha.2` | `v7.2` | 7.2.11 | Published on 2026-12-13: adds conversations with AI agents and the CDC sink's schema and test operations, the two areas that were `deferred` at the first releases |
| `6.2.0-alpha.2`, `7.2.0-alpha.3` | `v6.2`, `v7.2` | 6.2.24, 7.2.11 | Published on 2026-12-13: close the `partial` gaps that were not deliberate differences (attachment streams, session events, time-series streams, metadata, subscriptions), with breaking changes to the alpha API |
| `6.2.0` and `7.2.0` | `v6.2`, `v7.2` | e.g. 6.2.26, 7.2.14 | First stable releases, published together |
| `7.2.1` | `v7.2` | 7.2.15 | Routine sync |
| `7.2.2` | `v7.2` | 7.2.15 | Rust-only fix |
| `6.2.1` | `v6.2` | 6.2.27 | Routine sync on the older line |
| `8.0.0` | `v8.0` | 8.0.x | New RavenDB line; the Rust API may break here |

*Alternative*, if you want the upstream patch number visible in the version: encode it. `7.2.1100` would mean upstream 7.2.11 plus Rust revision 00, and `7.2.1101` a Rust-only fix. This is valid semver and always increases, but it's unusual. Pick it only if seeing the exact upstream patch at a glance matters more than following convention.

### Branches and how changes flow

- There is one long-lived branch per line, named like upstream's: `v6.2` and `v7.2`. The default branch is the newest line, `v7.2`.
- **Changes flow forward, as they do upstream.** A change both lines need lands on the **oldest** branch that needs it, and is then merged forward: `v6.2` → `v7.2` → later lines. Our own fixes, refactors, dependency bumps and CI changes therefore reach every line automatically. Nothing is ever merged backward.
- The 82 % file overlap between the 6.2 and 7.2 clients makes routing mechanical. `cargo xtask route <file>` answers it from blob hashes:
  - **Identical in both lines:** implement on `v6.2` and merge forward. Nothing more to do.
  - **Different between lines:** implement the 6.2 form on `v6.2` and merge forward. The `v7.2` port map then shows the file as drifted, and the normal sync procedure adapts it to 7.2.
  - **Only in 7.2:** implement directly on `v7.2`.
- Each branch has its own pin, port map, API snapshots, CHANGELOG and crate version. `cargo xtask merge-forward` performs the merge, resolves those files by fixed rules and runs `upstream verify`. The rules are in §5.8.

### Line lifecycle: `upstream/lines.toml`

`upstream/lines.toml` on the default branch is the one list of lines we ship. It mirrors RavenDB's support policy:

```toml
[[line]]
line           = "6.2"
branch         = "v6.2"
kind           = "LTS"
status         = "supported"   # or "eol": still on the docs site, with a banner (§7.2)
end_of_support = "2027-06-30"

[[line]]
line           = "7.2"
branch         = "v7.2"
kind           = "LTS"
status         = "supported"
end_of_support = ""            # set once the next LTS ships
```

- **A new line appears.** When NuGet shows the first stable release of a new line, such as 8.0.0, `upstream check` reports it. We then:
  1. cut `v8.0` from the newest branch
  2. pin it and add it to `lines.toml`
  3. extend the merge chain to 6.2 → 7.2 → 8.0
  
  A new major line (8.0) may break the Rust API. A new minor line (7.3) may not.
- **A line reaches end of support.** The scheduled check warns 60 days before the date in `lines.toml`. On that date we publish a final release, freeze the branch and note it in the README. Published versions stay available; we don't yank them.

## 4. Architecture

### 4.1 Names

The names follow Rust and crates.io conventions and mirror RavenDB's NuGet package names, so it's obvious what each crate corresponds to.

| What | Name | Why |
|---|---|---|
| Main crate | `ravendb-client`, imported as `ravendb_client` | Mirrors the NuGet package `RavenDB.Client`. "Client" is RavenDB's own term: the docs call it the Client API. |
| Proc-macro crate | `ravendb-client-derive` | Proc macros must live in their own crate, and `<crate>-derive` is the convention for derive macros (`serde_derive`, `clap_derive`) |
| Test driver | `ravendb-test-driver` | Mirrors `RavenDB.TestDriver` |
| Embedded server | `ravendb-embedded` | Mirrors `RavenDB.Embedded` |
| GitHub repository | `ravendb-rust-client` | Matches how RavenDB names its own client repositories: `ravendb-nodejs-client`, `ravendb-jvm-client`, `ravendb-python-client`, `ravendb-go-client`. A repository name sits alongside other languages, so "rust" is useful there; a crate name doesn't need it. |
| Local folder | `ravendb-rust-client`, renamed from `RavenDBRustClient` | Same as the repository. Rename it while no Claude Code session is running in it. |
| Display name | RavenDB Rust Client, marked "unofficial" in the README and the site header | |
| Cargo features | kebab-case: `rustls-tls`, `native-tls`, `blocking` | The common convention |

The rules behind these choices:
- **No `-rs` or `-rust` in crate names.** The Rust API Guidelines advise against these: every crate is Rust.
- **One separator style.** crates.io treats `-` and `_` as the same name, so registering `ravendb-client` also blocks `ravendb_client`. Every crate in the workspace uses kebab-case, and Cargo turns the hyphens into underscores for the import path.
- **Keep the default import path, `ravendb_client`.** Cargo could rename the library to `ravendb`, but a library name that differs from the package name confuses users and tools. Anyone who wants a shorter path can write `use ravendb_client as ravendb;`.
- **Not `ravendb`.** That name belongs to an individual. It has one release, 0.2.16 from January 2023, and 3 recent downloads. crates.io only transfers a name when its owner agrees. Even if they would, an unofficial client is better off leaving the bare brand name for RavenDB Ltd.
- **Not `ravendb-sdk` or `ravendb-driver`.** RavenDB calls this a client everywhere.
- **Trademark.** RavenDB is a trademark of RavenDB Ltd. Using the name to say what the crate works with is normal practice. The README, the crate description and the site must still say the project is unofficial and not affiliated with RavenDB Ltd. Asking RavenDB Ltd for their blessing is worth considering.
- **Claim the names with real releases.** Placeholder crates would be name squatting, which crates.io discourages. The plan was to publish the first alpha in Phase 1; in the end nothing was published until the build-out was done, and `6.2.0-alpha.1` claimed all four names on 2026-12-12 (§11, decision 14).

### 4.2 Workspace layout

```
ravendb-rust-client/
├─ Cargo.toml                      # workspace
├─ CLAUDE.md                       # short: commands, rules, links to the guide and skills
├─ PLAN.md · PARITY.md (generated) · CHANGELOG.md · LICENSE · NOTICE
├─ crates/
│  ├─ ravendb-client/              # the client; modules mirror C# namespaces
│  │  └─ src/{http, documents/{session, queries, indexes, operations/…, subscriptions,
│  │          changes, bulk_insert, smuggler, conventions, identity, …},
│  │          server_wide/…, exceptions, …}
│  ├─ ravendb-client-derive/       # #[derive(Document)]: identity, collection, typed field paths
│  ├─ ravendb-test-driver/         # starts or attaches to a server; a database per test (also public)
│  └─ ravendb-embedded/            # later: downloads and runs a local server
├─ xtask/                          # cargo xtask: upstream sync tooling, parity, test servers
├─ tools/
│  ├─ api-extractor/               # .NET 10 console app: nupkg → normalized API JSON
│  └─ wire-diff/                   # optional: C# vs Rust HTTP request comparison
├─ upstream/
│  ├─ lines.toml                   # supported lines and their branches (read from the default branch)
│  ├─ upstream.toml                # this branch's pin
│  ├─ port-map.toml                # C# file → Rust files, status, synced blob SHA
│  ├─ api/<version>.json           # API snapshots (committed)
│  └─ sync/<version>.md            # sync reports (committed; also used as PR descriptions)
├─ .upstream/                      # gitignored partial clones of upstream and reference clients
├─ book/                           # documentation site source (mdBook, §7)
│  ├─ book.toml · src/ · theme/    # pages, version menu script
│  └─ examples/                    # compiled, tested code samples included by the pages
├─ .github/workflows/              # ci, nightly, upstream-check, docs, release (§8)
├─ .claude/skills/{upstream-sync, merge-forward, port-area, port-test}/SKILL.md
└─ docs/{porting-guide.md, adr/}   # contributor docs (not published)
```

Both `v6.2` and `v7.2` have this layout. Their contents differ only where the lines differ.

The modules mirror C# namespaces so the C# → Rust mapping is obvious to both people and Claude. Ergonomic paths come from re-exports at the crate root and in a `prelude`.

### 4.3 Stack

| Concern | Choice | Notes |
|---|---|---|
| Async runtime | tokio | |
| HTTP | reqwest on hyper; rustls by default, with a `native-tls` feature | Client certificates (PEM, and PFX behind a feature); zstd and gzip, possibly brotli; streaming request bodies for bulk insert |
| JSON | serde and serde_json (`raw_value`) | Documents stay raw JSON until they are needed. Serde helpers cover RavenDB's date and `TimeSpan` formats. |
| Changes API | tokio-tungstenite | WebSocket, including client certificates |
| Subscriptions | tokio and tokio-rustls | A port of the TCP negotiation and protocol versions in `ServerWide/Tcp` |
| Errors | thiserror | |
| Diagnostics | tracing | One span per request, carrying the node, database and command |
| Dates | chrono (ADR-006) | RavenDB writes 7 fractional digits (.NET's `"o"` format) |
| Macros | syn and quote | Kept in `ravendb-client-derive` |

### 4.4 C# → Rust mapping rules (these become `docs/porting-guide.md`)

| C# | Rust |
|---|---|
| Namespace `Raven.Client.Documents.Operations.Counters` | Module `documents::operations::counters` |
| Type and member names: `IDocumentSession`, `RavenEtlConfiguration`, `LoadAsync`, `GetStatistics()` | Rust naming conventions: no `I` prefix on traits; acronyms written as words (`EtlConfiguration`, `RqlToken`); no `Async` suffix; snake_case methods; getters without `get_`. Upstream type suffixes such as `…Operation` and `…Command` stay, for traceability. |
| `IDocumentSession` plus `IAsyncDocumentSession` (two files per feature) | One async `DocumentSession`. Both C# files map to the same Rust module (status `merged`). |
| Method overloads | Distinct names, or request builders that implement `IntoFuture`: `session.load::<User>(id).include("CompanyId").await` |
| Option classes and optional parameters | A builder, or `Default` plus setters |
| Exceptions | An `Error` enum (`#[non_exhaustive]`) with variants matching RavenDB's exception hierarchy. Mapping the server's `Type` field to a variant is ported from `Exceptions/ExceptionDispatcher.cs`. Unknown types become `Error::Server { type_name, message, .. }`. |
| `Task<T>` and `CancellationToken` | `async fn`. Cancel by dropping the future; timeouts go in options. |
| `IDisposable` | `Drop` as a best effort, plus an explicit `async fn close()` for subscriptions, changes and bulk insert |
| Events (`OnBeforeStore`, …) | Closures registered on the store or session; registration returns a handle |
| `object`, `dynamic`, blittable JSON | `serde_json::Value` or `Box<RawValue>` |
| Finding the `Id` property by reflection | `#[derive(Document)]` implements an identity trait and respects serde renames. Types without it use explicit-id APIs. |
| `TimeSpan`, `DateTime` | `std::time::Duration` and chrono types, serialized in RavenDB's wire formats |
| Enums the server sends | `#[non_exhaustive]` plus an `Unknown(String)` variant, so a newer server can't break deserialization |
| Result and config DTOs | Plain structs with `#[serde(rename_all = "PascalCase")]`; unknown fields are ignored |
| `Raven-Clr-Type` metadata | `Raven-Rust-Type` by default, configurable in conventions for interop with .NET apps |

### 4.5 Design decisions to prototype early (ADRs in `docs/adr/`)

1. **Session and unit of work (ADR-001).** The C# session returns mutable references and compares them against snapshots at `SaveChanges`.
   - *Decided: tracked handles* ([ADR-001](docs/adr/0001-session-model.md), accepted on 2026-12-11 after a spike of both designs). `load` returns `Doc<T>`, a shared handle into the session's identity map. You change it through `doc.write()` or `doc.modify(|u| …)`. `save_changes()` serializes the tracked entities, compares them with the stored JSON snapshots and sends one batch. Loading the same id twice returns the same handle, which keeps `WhatChanged`, `Evict`, `Refresh`, `IgnoreChangesFor` and includes behaving as they do in C#. Lock guards must not be held across `.await`; clippy's `await_holding_lock` lint catches that.
   - *Alternative: owned values.* `load` returns an owned value and you call `store()` again to update. This is simpler but loses automatic change tracking.
   - The spike (`spikes/session-model/`, 21 scenarios run against both designs) found that owned values lose data silently in several common cases, which tracked handles avoid. It refined the design in three ways. Change tracking uses per-entity dirty flags by default, with the C# full diff as a convention. `read()`/`write()` return std guard types through type aliases, so clippy's default lint sees them. The session only try-locks entities and reports `Error::EntityLocked` instead of blocking.
2. **Query API (ADR-002).** Port the C# RQL token layer (`Documents/Session/Tokens`, 31 files) closely, so the RQL we generate matches C# byte for byte. The public API has three parts:
   - a `DocumentQuery<T>` builder with string field names, like the Java and Node clients
   - typed field paths generated by `#[derive(Document)]` (`User::F.name`), checked at compile time
   - raw RQL with parameters
3. **Indexes (ADR-003).** Rust has no expression trees, so index maps are C# LINQ strings or JavaScript, as in the Node and Java clients. An `IndexCreationTask` trait goes with `IndexCreation::create_indexes`.
4. **Conventions and interop (ADR-004).** Port `Documents/Conventions/Inflector.cs` and the id and HiLo logic exactly, so collection names and ids match documents written by .NET apps.
5. **Blocking API (ADR-005).** The client is async only until Phase 8. After that, a `blocking` feature wraps the async API, as reqwest does. ADR-0013 records how: a multi-thread runtime per store, builders finished with `wait()`, streams as iterators.
6. **Date library (ADR-006).** chrono is the default choice. Revisit only if there's a strong reason to prefer `jiff` or `time`.

### 4.6 What isn't ported 1:1

| Upstream | Why not | Replacement |
|---|---|---|
| `Documents/Linq` (the LINQ provider) | Needs expression trees | The query builder and raw RQL |
| Index definitions written as LINQ expressions | Same reason | String maps and JavaScript indexes |
| `Json/Serialization` (Newtonsoft glue) and Sparrow's blittable format | .NET serialization stack | serde |
| Patch expressions translated by `Lambda2Js` | Needs expression trees | JavaScript patch scripts and path-based helpers |
| Sync API duplicates | Rust doesn't need both | A single async API, plus the optional blocking facade |
| `Raven.Embedded` | It ships a .NET server | A later `ravendb-embedded` crate that downloads and runs the server binary |

Each of these is still listed in the port map, with status `n/a` and a reason, so upstream changes to them are still seen. `Raven.Embedded` is the exception: Phase 8 ported its server-launch logic into the `ravendb-embedded` crate (ADR-0012).

## 5. Keeping the client up to date (the core of the plan)

**Goal:** no upstream change can be missed without anyone noticing, and most of the work for each release is mechanical.

### 5.1 The pin: `upstream/upstream.toml`

```toml
[ravendb]
version    = "7.2.11"                                    # NuGet version == git tag
commit     = "7f1401d51113168f7f00ae006b10160e99130816"  # the tag's commit
synced_on  = "2026-12-11"
test_image = "ravendb/ravendb:7.2.11-ubuntu.24.04-x64"

[tracked_paths]               # what drift detection scans
primary   = ["src/Raven.Client"]
secondary = ["src/Sparrow", "src/Raven.TestDriver", "src/Raven.Embedded"]
tests     = ["test/FastTests", "test/SlowTests", "test/SlowTests.Issues"]

[reference_clients]           # MIT ports to check for how others translated a change
nodejs = "7.2.10"
python = "7.2.11"
java   = "v7.2.7"
```

Each branch has its own pin. On `v6.2`, the pin names 6.2.24 and `ravendb/ravendb:6.2.24-ubuntu.22.04-x64`. No reference client has a 6.2 release, so 6.2-specific code is ported straight from C#. The 7.2 reference clients still help with the shared code.

### 5.2 The port map: `upstream/port-map.toml`

There is one entry per upstream file under the tracked paths. Each entry sits on a single line and the file is sorted by path, so git merges between branches stay clean:

```toml
# status: todo | ported | partial | merged | n/a | deferred
# blob:   git blob SHA this entry was last synced against
"src/Raven.Client/Documents/Operations/Counters/CounterBatchOperation.cs" = { rust = ["crates/ravendb-client/src/documents/operations/counters/batch.rs"], status = "ported", blob = "3f9c…" }
```

Blob SHAs are content hashes. Equal blobs on two branches therefore mean the file is identical in both lines, and that is what `xtask route` and `merge-forward` rely on.

- `xtask` generates the map with every entry set to `todo`. A first triage pass then marks the obvious cases: the LINQ provider, Newtonsoft glue and sync-only duplicates become `n/a` or `merged`. That gives the parity percentage an honest denominator.
- Entries marked `partial`, `deferred` or `n/a` must carry a note, plus an issue link once the project is on GitHub.
- `PARITY.md`, a feature matrix grouped by area, is generated from the map and never edited by hand.

### 5.3 API snapshots from NuGet

`tools/api-extractor` is a small .NET 10 console app built on `MetadataLoadContext`.
1. It downloads `RavenDB.Client.<ver>.nupkg`.
2. It reflects over `lib/net10.0/Raven.Client.dll`.
3. It writes normalized JSON to `upstream/api/<ver>.json`: every public type, member signature, enum value and property name.

`xtask` diffs two snapshots into a readable list, such as "+ `RavenEtlConfiguration.Foo: bool`" or "− enum value `X.Y`". The snapshot diff catches API changes even when the source diff is noisy, and it feeds the DTO parity test (§5.6).

### 5.4 `cargo xtask` commands

| Command | What it does |
|---|---|
| `upstream check` | For every line in `lines.toml`, asks NuGet for stable releases newer than that branch's pin. It also reports a new line's first stable release and end-of-support dates coming within 60 days. The exit code says whether anything is due. |
| `route <file>` | Says where work on a C# file starts: identical in all lines (oldest branch), different between lines (oldest branch, then adapt on newer ones), or newer lines only |
| `merge-forward` | Merges the next older line's branch into the current one and resolves the per-line files by rule (§5.8) |
| `upstream fetch <ver>` | Makes partial clones (`--filter=blob:none`, sparse to the tracked paths) of `ravendb/ravendb` and the reference clients in `.upstream/`, then checks out the tags |
| `upstream drift <ver>` | Writes `upstream/sync/<ver>.md` (contents listed below this table) |
| `upstream mark <paths…>` | Stamps entries with the new blob SHA after porting. It refuses entries still marked `todo`. |
| `upstream bump <ver>` | Updates the pin, the test image, the crate metadata and the version constant; with `--crate-version`, also the crate version and the internal dependency versions |
| `upstream verify` | The CI guard described in §5.6 |
| `parity` | Regenerates `PARITY.md` |
| `api-dump <ver>` | Runs the API extractor |
| `test-server up\|down [--cluster] [--secure]` | Runs a single Docker node, a 3-node cluster or a TLS server, pinned to `test_image` |

The sync report written by `upstream drift` lists:
- each changed, added or deleted upstream file, with its Rust targets and its diff
- the API snapshot diff
- new and changed upstream tests
- the reference clients' commits in the matching range
- upstream commits already ported on an older line's branch, labelled so they aren't ported twice (§5.8)
- warnings for sensitive spots: TCP protocol versions, exception types, `Constants.cs`, convention defaults
- whether the matching Docker image is available

### 5.5 The sync procedure: skill `.claude/skills/upstream-sync/SKILL.md`

The procedure runs once per line that has a new release, **oldest line first**, with a merge forward between lines (§5.8). Within one line:

1. Run `cargo xtask upstream check`. If there is nothing new for this line, stop.
2. Create a branch named `sync/<ver>` from the line's branch, for example `sync/6.2.25` from `v6.2`.
3. Run `fetch`, `api-dump` and `drift`, then read `upstream/sync/<ver>.md`.
4. Decide for each item: port it, mark it not applicable, or defer it with a reason. A release that only changes `VersionInfo.cs` is just a version bump.
5. For each item to port:
   - read the C# diff
   - check how the Node.js and Python clients ported the same change
   - write the Rust change
   - port or write the tests for it
   - update the guide page and its samples if users will notice the change (§7.4)
6. Run `bump`, which moves the test image to the new server version. Then run the unit and integration suites, plus the cluster suite if cluster code changed.
7. Run `mark` on the synced entries and `parity`, add a CHANGELOG entry and bump the crate's patch version.
8. Open a pull request against the line's branch, with the sync report as its description. A person reviews and merges it.

The `merge-forward` skill covers the step between lines: run `xtask merge-forward`, check its report, run the newer line's tests and open the merge PR.

Two more skills support the build-out:
- `port-area` explains how to port a C# area: the conventions, the module layout and where tests go.
- `port-test` explains how to turn a C# or Node.js test into a Rust integration test.

`CLAUDE.md` stays short. It holds the build and test commands, a summary of the conventions, links to the porting guide and the skills, and these hard rules:
- never mark a file as synced without tests
- never edit `PARITY.md`, the API snapshots or blob SHAs by hand
- keep the list of tracked paths current
- a change both lines need starts on the oldest branch (ask `xtask route`); never merge a newer line into an older one

### 5.6 Guardrails in CI

- **`xtask upstream verify`.** Every entry not marked `n/a` must have the same blob as at the pinned commit, or be `deferred` with a note. There must be no unmapped upstream files. This stops the repo from claiming "synced to 7.2.12" while changes are still unported.
- **DTO parity test.** Rust types tagged `#[ravendb(upstream = "Raven.Client.…RavenEtlConfiguration")]` expose their serialized field names. A test compares those names with the API snapshot, so a missed new property fails CI.
- **`cargo-semver-checks`.** It compares against the last published version, starting from the first stable release. `release.yml` runs it before publishing: the baseline is the newest stable release of the same major version on crates.io, and `--release-type minor` allows additions in any release (PATCH is our own counter and a sync may add API) but no breaking change. A pre-release, the first stable release and the first release of a new major line have no baseline, so the check is skipped for them. CONTRIBUTING.md has the commands to run it locally, including against a git revision before anything is published.
- **Docs checks.** The book builds, links resolve, and every sample compiles and passes (§7.4).
- **The usual checks.** fmt, clippy with `-D warnings`, rustdoc and an MSRV check. §8 lists the workflows that run all of this.

### 5.7 Automation

A daily scheduled job runs `upstream check` from the default branch. It can be a GitHub Actions cron job or a Claude Code scheduled cloud task. GitHub only runs scheduled workflows from the default branch, so this one job reads `lines.toml` and covers every line. When it finds something due, it either:
- opens an issue for each line with a new release (with the drift report), for a new line, or for an upcoming end of support, or
- starts a Claude Code run that follows the sync skill and opens the pull request.

People merge in both cases. How much to automate is decided in §11.

### 5.8 Working across lines

**Release day.** Upstream usually releases both lines together. Our order is:
1. sync `v6.2` and release
2. `merge-forward` into `v7.2`
3. sync `v7.2` and release

**What `xtask merge-forward` does** (example: `v6.2` → `v7.2`):
1. Runs `git merge v6.2` on `v7.2`.
2. Keeps the target's version of files that belong to one line: `upstream/upstream.toml`, the crate versions, `CHANGELOG.md`. API snapshots are named by version, so they never conflict.
3. Merges port-map entries by one rule. It takes the incoming entry only when that entry's blob equals the file's blob at `v7.2`'s pinned commit, which means the file is identical in both lines. Otherwise it keeps `v7.2`'s entry.
4. Regenerates `PARITY.md`, then runs `upstream verify` and the tests. Any file whose Rust code now differs from its 7.2 upstream shows up as drift, and the normal sync procedure handles it.

**Fixes that arrive early.** A fix released in 6.2 can reach upstream 7.2 a release or two later, but our merge forward puts it into our 7.2 code at once. When upstream 7.2 catches up, `drift` labels the change "already ported on v6.2" so nobody ports it twice. Detection usually works by commit SHA, because upstream merges its branches rather than cherry-picking; otherwise it falls back to comparing diffs.

## 6. Testing strategy

- **Unit tests (no server).**
  - how each command builds its URL, method and body
  - parsing responses from captured JSON fixtures
  - generated RQL compared with expected strings, taken from the reference clients' tests
  - conventions: inflector, ids, HiLo
  - serde round trips for dates and `TimeSpan`s
- **Integration tests.** These run against a Docker server pinned to the synced version, through the `ravendb-test-driver` crate: one server per test run, a fresh database per test. Setting `RAVENDB_TEST_URL` points them at an existing server instead.
- **Cluster tests.** A 3-node Docker Compose setup covers topology, failover, cluster-wide transactions and replication. These run nightly in CI.
- **Secured tests.** A TLS server with generated certificates covers client-certificate authentication.
- **Licensed features.** Some features, certain ETL targets for example, need a license. These tests get a RavenDB developer license from the `RAVEN_License` environment variable (a CI secret) and are gated with a feature flag or `#[ignore = "reason"]`.
- **Where ported tests come from.** We port tests from the MIT-licensed Node.js, Python and Java suites. Those are ports of the C# tests, organized by feature and by `RavenDB_XXXXX` issue number. The upstream C# tests serve only as a reference for behavior, and we write our own tests from them, because they ship under AGPL rather than MIT. This is not legal advice; see §11.
- **Differential wire tests (optional, Phase 3 onward).** `tools/wire-diff` runs the same scenario through the real C# client at the pinned version and through the Rust client, both behind a recording proxy, and compares the normalized HTTP requests. This catches small differences in RQL, batch commands and headers.
- **One server version per line.** Each branch runs its suites against its own pinned image: 6.2.24 on `v6.2`, 7.2.11 on `v7.2`.
- **Documentation samples.** The code in `book/examples` runs as integration tests too, so the guide only shows code that works.
- **Forward compatibility.** A client must keep working with newer servers. Each line's integration tests therefore also run against its `<line>-latest` image and every newer supported line: the 6.2 client is tested against a 7.2 server too. Everything also runs against `ravendb/ravendb:latest`.

## 7. Documentation website

The project has a documentation site on GitHub Pages, built and deployed by GitHub Actions. For each supported line, it holds a guide and that line's API reference.

### 7.1 Tools

| Choice | Why |
|---|---|
| **mdBook** (currently v0.5.x) for the guide | The standard for Rust projects: the Rust Book, Cargo and many crates use it. It's a single binary with no Node or Python toolchain, and it has built-in search. `{{#include file:anchor}}` lets a page pull code from files that are compiled. |
| **rustdoc** for the API reference | Built the way docs.rs builds it (nightly rustdoc, `--cfg docsrs`, all features), so feature badges match |
| Our own version menu | mdBook has no versioning. Each line's book is built into its own folder. A small script, added through mdBook's `additional-js`, reads `versions.json` and shows a menu for switching lines. |
| Our own theme | Built with Tailwind CSS from Tailwind Plus components (`book/tailwind`, rebuilt by `cargo xtask docs theme`), following `docs/style-guide.md`. It draws callouts and code blocks itself, so no mdBook preprocessors are needed. Not MIT: see `book/theme/README.md`. |
| `lychee` for link checking | Run by `cargo xtask docs check` and on every pull request (§7.4) |

*Alternatives considered:*
- **MkDocs Material with `mike`** has the best ready-made versioning across branches, but brings in a Python toolchain.
- **Docusaurus**, which RavenDB's own docs use, versions docs as snapshots inside one branch. That fights our branch-per-line model, and it brings in Node.

### 7.2 Site layout

```
https://joshclose.github.io/ravendb-rust-client/
├─ index.html          # redirects to the newest supported line's guide (no landing page)
├─ versions.json       # generated from lines.toml: line, status, latest release, path
├─ latest/             # redirects to the newest supported line
├─ 7.2/                # guide built from the v7.2 branch
│  └─ api/             # rustdoc from the same commit
└─ 6.2/
   └─ api/
```

- Lines past end of support stay on the site. They are built from their frozen branch and carry an "unsupported" banner on every page. For this, `lines.toml` gets a `status` field (`supported` or `eol`).
- Each line's pages come from the tip of its branch (see §11 for the alternative). Our frequent releases keep the tip close to the latest release, and docs fixes appear immediately. Each page header names the latest release of its line, and the API reference links to docs.rs for any specific published version.

### 7.3 Content

The guide follows the section structure of RavenDB's own documentation: client API, querying, indexes, document extensions, data subscriptions, compare exchange, sharding, AI integration and so on. That makes it easy to see where an upstream docs change belongs.

- **Getting started:** install, pick a line, connect, open a first session.
- **Choosing a version:** which crate line goes with which server, why to pin `~7.2`, and the support dates. Generated from `lines.toml`.
- **Coming from C#:** the mapping from §4.4, written for users. It covers LINQ versus the query builder, sync versus async, overloads versus builders, and exceptions versus `Error`.
- **Feature guides:**
  - the document store, conventions, security and certificates
  - sessions, querying and indexes
  - operations, the Changes API, subscriptions, bulk insert and smuggler
  - ongoing tasks and sharding
  - AI *(7.2 only)*
- **Testing your app** with `ravendb-test-driver`.
- **Feature parity:** generated for each line from its port map. It shows what is ported, and what doesn't apply and why.
- **Changelog:** included from `CHANGELOG.md`.
- **Contributing:** a short page that links to the repository.

The guide's source lives in `book/`. Contributor docs, meaning the porting guide and the ADRs, stay in `docs/` and are not published.

### 7.4 Keeping the docs correct

- **Every code sample compiles and runs.** Samples live in a workspace crate, `book/examples`, with one file per page and `// ANCHOR:` markers. Pages pull them in with `{{#include}}`. CI compiles them and runs them as tests against the pinned server, so a sample can't fall out of step with the API.
- **Docs follow the code across lines.** Docs for shared features are written on `v6.2` and merged forward. Pages only for 7.2 are added on `v7.2`. This is the same routing as for code (§3).
- **Every sync covers the docs.** The `upstream-sync` skill updates the guide when a change is visible to users. The parity, version and changelog pages regenerate themselves.
- **Upstream docs as hints.** RavenDB's documentation lives in the `ravendb/docs` repository (Docusaurus: `docs/` holds the current line, `versioned_docs/version-6.2` and so on hold older ones). `upstream drift` lists articles that changed in the matching sections, as hints for pages to review. That repository has no license, so we write our own text and never copy theirs.
- **Checks on every pull request:**
  - `mdbook build`, failing on missing files
  - a `lychee` link check
  - rustdoc with `-D warnings`, which catches broken intra-doc links and missing docs on public items

## 8. GitHub Actions workflows

Everything runs on GitHub Actions. Workflow files are shared code, so they live on `v6.2` and are merged forward like everything else. GitHub runs scheduled workflows only from the default branch, so scheduled jobs read `lines.toml` and check out each line's branch themselves.

| Workflow | Trigger | What it does |
|---|---|---|
| `ci.yml` | Pull requests and pushes to `v*` branches | fmt; clippy with `-D warnings`; unit tests on Linux, Windows and macOS; integration tests against the pinned server, running as a service container; `xtask upstream verify`; the docs checks (§7.4); an MSRV build |
| `nightly.yml` | Daily, from the default branch | For each line: cluster tests on 3 nodes, secured tests, forward-compatibility tests against newer servers, and licensed-feature tests using the developer license secret |
| `upstream-check.yml` | Daily, from the default branch | `xtask upstream check`, which opens issues or starts a Claude Code run (§5.7) |
| `docs.yml` | Pushes to any `v*` branch, published releases, manual runs | Builds the whole site and deploys it to GitHub Pages (steps below) |
| `release.yml` | Tags `v6.2.*` and `v7.2.*` | Checks that the tag matches the crate version (and the internal dependency versions) and that CI passed, and runs `cargo-semver-checks` against the last stable release of the same major version (§5.6). Publishes the crates to crates.io with trusted publishing (OIDC, so no long-lived token). Creates a GitHub Release from the CHANGELOG section, which triggers a docs rebuild. |

How `docs.yml` deploys the site:
1. Check out the default branch and read `lines.toml`.
2. For each line, supported or past end of support, check out its branch. Build the guide with mdBook into `/<line>/` and rustdoc into `/<line>/api/`.
3. Generate `index.html`, `versions.json` and the `latest/` redirect.
4. Upload with `actions/upload-pages-artifact`, then deploy with `actions/deploy-pages`.

Notes:
- **The build logic lives in `cargo xtask docs site`.** It can run locally, and the workflow stays small. The workflow always uses the default branch's version of it, whichever branch triggered the run.
- **The whole site is rebuilt on every deploy,** so it always shows the current tip of every line and nothing goes stale. `concurrency: pages` makes deploys queue rather than overlap. Caching cargo and the mdBook binaries keeps runs fast.
- **One-time setup:** in Settings → Pages, set Source to "GitHub Actions". The workflow needs `pages: write` and `id-token: write` permissions and uses the `github-pages` environment.
- **The repository should be public.** GitHub Pages is free for public repositories but needs a paid plan for private ones, and a crate published to crates.io is public anyway.
- **A custom domain is optional.** It only needs a `CNAME` file in the site artifact.

How `release.yml` publishes:
- **One-time setup, done on 2026-12-12.** On crates.io, each of the four crates has a trusted publisher: repository `JoshClose/ravendb-rust-client`, workflow `release.yml`, environment `crates-io`. On GitHub, the `crates-io` environment accepts only `v6.2.*` and `v7.2.*` tags, and the repository variable `CRATES_IO_PUBLISH` is `true`.
- **Without `CRATES_IO_PUBLISH=true`, every run is a dry run:** `cargo publish --dry-run` and no GitHub Release.
- **Pushing a tag publishes for real.** A published version can never be changed or deleted, only yanked.
- **A manual run repeats a release.** It takes an existing tag and skips the crates already published at that version, so it can finish a release that stopped part-way. Start it on the tag (`gh workflow run release.yml --ref <tag> -f tag=<tag> -f dry_run=false`): the environment refuses branch refs.

## 9. Roadmap

Each phase lists its scope and exit criteria. Phases 0 and 1 come first. Phases 2 and 3 are the critical path. Once Phase 1 is done, Phases 4, 5 and 7 can run **in parallel** with 2 and 3, because each operation is a self-contained DTO-and-command pair. That makes them a good fit for parallel Claude Code agents in separate git worktrees.

**Both lines grow together.** From Phase 1 on, `xtask route` decides where each piece of work starts (§3):
- shared and differing files start on `v6.2` and are merged forward
- 7.2-only files go straight to `v7.2`

Exit criteria apply to both lines, except for features marked *(7.2 only)*. Each phase also adds the guide pages for its features to the docs site, with tested samples; a phase isn't done until its pages are. Supporting 6.2 costs mainly the 190 files that differ between the lines, plus a second sync and test run per release. The 849 shared files are written once.

### Phase 0: Foundations and sync tooling (before any client code)
- `git init`, then a public GitHub repository named `ravendb-rust-client`. The workspace skeleton, the MIT license with a NOTICE crediting RavenDB Ltd, `CLAUDE.md`, the porting guide and an ADR template.
- The workflows `ci.yml`, `nightly.yml`, `upstream-check.yml`, `docs.yml` and a stub of `release.yml` (§8).
- The docs site: a `book/` skeleton on both lines, the version menu, `book/examples`, and `cargo xtask docs site`. GitHub Pages is enabled with GitHub Actions as its source.
- The `xtask` commands `fetch`, `drift`, `verify`, `parity` and `mark`. Generate the port map and do the first triage pass.
- `api-extractor` and the first snapshot, `upstream/api/7.2.11.json`.
- The test-driver crate: start a Docker server, create a database per test.
- Branches `v6.2` (pinned to 6.2.24) and `v7.2` (pinned to 7.2.11), both cut from the initial skeleton. `upstream/lines.toml`, a port map and an API snapshot for each line, and the `xtask route` and `merge-forward` commands.
- The `upstream-sync`, `merge-forward`, `port-area` and `port-test` skills.
- **Exit:**
  - `xtask upstream verify` passes on both branches, with every entry `todo` or `n/a`
  - a trivial change merges forward from `v6.2` to `v7.2` cleanly
  - a test creates and deletes a database on each line's server
  - the docs site is live, with a landing page and a (still empty) guide and API reference for each line

### Phase 1: Transport and document store
- Request routing and topology:
  - `ServerNode`, `Topology` and `NodeSelector`
  - `RequestExecutor`: topology discovery and refresh, failover and retry, read balancing and load balancing, fastest-node speed tests, client configuration from the server, the HTTP cache with ETag/304, aggressive-caching hooks, zstd and gzip, client certificates, timeouts, broadcast commands
  - `ClusterRequestExecutor`
- The `RavenCommand` trait (it builds the request and parses the response).
- The `Operation`, `MaintenanceOperation` and `ServerOperation` traits, each with an associated output type.
- An `Operation` handle whose `wait_for_completion` polls; Phase 6 switches it to the Changes API.
- The error dispatcher, and `DocumentConventions`, which are frozen once the store is initialized.
- The inflector and id generation: HiLo, multi-database HiLo, identities, and server-generated ids ending in `|` or `/`.
- Raw commands: get, put, delete, head and batch.
- `DocumentStore` initialization and close, and `for_database`.
- The create-database and delete-database operations, which the tests need.
- The `Raven-Client-Version` header.
- **Exit:** integration tests for raw document create, read, update and delete pass, and failover tests pass on the 3-node cluster.

### Phase 2: Session (unit of work)
- The first PR ports the ADR-001 spike's 21 scenarios to integration tests against a real server (the spike itself was done in Phase 0).
- Loading:
  - load: multiple ids, includes, starts-with and conditional load
  - store, with an id, a change vector and concurrency checks
  - delete
- `save_changes`: one batch, optimistic concurrency, `wait_for_replicas` and `wait_for_indexes`.
- The identity map and change tracking.
- Advanced operations: evict, clear, refresh, exists, metadata, change vector, last modified, `has_changes`, `what_changed`, `ignore_changes_for`, defer, request limits, no-tracking, no-caching.
- Events and listeners, plus the patch and increment helpers.
- Lazy operations and multi-get.
- Cluster-wide transactions, with compare exchange and atomic guards.
- Attachments, counters and revisions.
- Time series: raw and typed, rollups and incremental time series.
- Includes for counters, time series, compare exchange values and revisions.
- **Exit:** the session tests ported from the reference clients pass.

### Phase 3: Queries
- The RQL tokens, the `DocumentQuery` builder, and raw RQL with parameters.
- Where clauses: equals, in, between, starts with, ends with, exists, regex, contains any and contains all.
- Search, boost, fuzzy and proximity.
- Ordering by score, distance, alphanumeric, random and custom sorters.
- Paging and statistics.
- Projections: fields, JavaScript projections and loading inside a projection.
- Distinct and includes.
- Customizations: wait for non-stale results, timings, explanations, highlighting.
- Facets, suggestions, MoreLikeThis and spatial queries.
- Dynamic group-by and intersect.
- Time series and counter queries, and filter.
- Vector search *(7.2 only)*.
- Streaming and lazy queries.
- Count, any, first and single.
- Patch by query and delete by query.
- The typed field paths from `#[derive(Document)]`.
- **Exit:** the RQL-string unit tests and the query integration tests pass.

### Phase 4: Indexes and database maintenance operations
- Index definitions:
  - map, multi-map, map-reduce and JavaScript indexes
  - counter and time-series indexes
  - field options, analyzers, spatial and suggestions
  - vector fields *(7.2 only)*
  - additional sources and assemblies, configuration, deployment mode, output-reduce-to-collection
- `IndexCreationTask` and `IndexCreation`.
- Every index operation: put, get, delete, reset, enable, disable, start, stop, lock, priority, errors, statistics, has-changed, terms and test index.
- Database maintenance operations: statistics, the database record, client and studio configuration, sorters, analyzers, revisions, expiration, refresh, data archival, time-series configuration, compare exchange, identities, attachment, counter and time-series batch operations, conflicts, document compression, transactions recording, connection strings and ongoing-task operations.
- Schema validation *(7.2 only)*.
- **Exit:** the ported index and maintenance test areas pass.

### Phase 5: Server-wide, cluster and sharding
- Database lifecycle: create, delete, enable or disable, compact, promote and settings.
- Cluster topology and node operations.
- Certificates, including creating client certificates.
- Logs and traffic watch.
- Server-wide backups, replication, analyzers and sorters.
- License information, migration, and integrations (PostgreSQL).
- Sharding: sharded databases, prefixed sharding, shard-aware commands and resharding operations.
- **Exit:** the server-operation tests pass on a single node and on a cluster.

### Phase 6: Streaming subsystems
- Bulk insert: documents, counters, time series and attachments, with compression and error propagation.
- The Changes API: a WebSocket connection, every observable exposed as a `Stream`, and node-specific changes.
- Aggressive caching that the Changes API invalidates.
- Streaming of documents and queries.
- Smuggler: export and import of `.ravendbdump` files.
- Subscriptions:
  - create, read, update and delete
  - the TCP protocol with version negotiation
  - worker strategies, including concurrent workers
  - revisions, includes and batch acknowledgement
  - reconnect and failover
- **Exit:** the ported tests for each subsystem pass, including subscription failover.

### Phase 7: Ongoing tasks and integrations
- Backups and restore, to every destination.
- External replication, and hub/sink pull replication.
- ETL, for every target the pinned version supports: Raven, SQL, OLAP, Elasticsearch, Kafka, RabbitMQ, Azure Queue Storage, Amazon SQS and so on.
- Queue sinks.
- The CDC sink *(7.2 only)*.
- AI *(7.2 only)*: connection strings, embeddings generation, GenAI tasks, and AI agents and conversations.
- **Exit:** both port maps are at 100 %: every entry is `ported`, `merged`, or `n/a` with a reason.

### Phase 8: Polish and the first stable release
- The `blocking` facade, `ravendb-embedded`, and a public test-driver API.
- A docs pass: the site's theme and its redirect to the latest line, a complete "Coming from C#" guide, a review of every guide section, and rustdoc on every public item.
- Benchmarks.
- A semver baseline per line, then publish `6.2.0` and `7.2.0` together to crates.io (or whichever lines `lines.toml` lists by then). Nothing was published during the build-out. The first releases were the pre-releases `6.2.0-alpha.1` and `7.2.0-alpha.1` (§11, decision 14), so these are each line's first stable releases; set them with `cargo xtask upstream bump <version> --crate-version 6.2.0` (and `7.2.0` on `v7.2`). The first release of each line is its semver baseline: `release.yml` checks every later release of the same major version against the newest stable one before it (§5.6).

| Phase | Upstream areas | Relative size |
|---|---|---|
| 0 | Tooling only | M |
| 1 | `Http`, `Documents/Conventions`, `Documents/Commands`, `Documents/Identity`, `Exceptions` (~0.5 MB of C#) | L |
| 2 | `Documents/Session` (1.2 MB, about half once sync and async collapse) | XL |
| 3 | `Documents/Queries` and the session tokens | L |
| 4 | `Documents/Indexes` and most of `Documents/Operations` | L |
| 5 | `ServerWide/*` (~0.35 MB) | M |
| 6 | Subscriptions, Changes, BulkInsert, Smuggler, Tcp (~0.4 MB) | L |
| 7 | ETL, Backups, Replication, AI, sinks (mostly DTOs, mechanical) | L |

**Keep syncing during the build-out.** Weekly upstream patches mean the pins move while we work, on both lines. Once Phase 0 exists, every sync only costs the drift for already-ported files, so we should sync regularly instead of saving it all for the end.

**The 6.2 deadline.** RavenDB's support for 6.2 ends on 2027-06-30, and that may come before we reach parity. Building oldest-first loses little if it does, because 82 % of the 6.2 work is shared code that 7.2 needs anyway. If 6.2 support ends first, the line leaves `lines.toml` and its branch is frozen at its last release. We should check progress against that date at the end of Phase 3 (see §11).

## 10. Risks and mitigations

| Risk | Mitigation |
|---|---|
| Scale: about 1,200 upstream files | Phased plan; sync and async collapse into one API; LINQ and Newtonsoft code is excluded; operations can be ported in parallel |
| Unit-of-work semantics clash with Rust ownership | A spike and ADR at the start of Phase 2, before anything builds on it |
| Upstream keeps moving (weekly patches on two lines, 8.0 coming) | Drift tooling from Phase 0 and regular syncs. If 8.0 ships, it becomes a third line, cut from `v7.2` (§3). |
| Wire behavior that isn't documented | Port from the source, not the docs; differential wire tests |
| Newer servers send enum values or fields we don't know | Tolerant deserialization: `Unknown(String)` variants, unknown fields ignored |
| Licensed server features in tests | A developer license as a CI secret; gated tests |
| Licensing of test code | Port tests from the MIT clients; use the C# tests only as a reference |
| Crate name and trademark | Use `ravendb-client` (§4.1). The README, crate description and docs site state that the crate is unofficial and unaffiliated. Optionally ask RavenDB Ltd for their blessing. |
| Docs fall out of step with the code | Samples are compiled and run in CI; each sync updates the affected pages; parity and version pages are generated |
| Rust API stability under a version number we don't fully control | Breaking changes only when a new major line starts; `non_exhaustive` and builders; `cargo-semver-checks` on each line |
| 6.2 support ends (2027-06-30) before parity | Oldest-first routing keeps most 6.2 work shared with 7.2; check progress at the end of Phase 3 |
| Merge-forward overhead and conflicts in per-line files | A one-line-per-entry port map; `xtask merge-forward` resolves per-line files by rule; `upstream verify` after every merge |
| No reference client for 6.2 | Port 6.2-specific code straight from C#; the 7.2 reference clients still cover shared code |
| Users on a 7.2 server pick up a future 7.3 series by accident | The README tells users to pin `~7.2`; release notes repeat it |

## 11. Decisions

Decided on 2026-12-11: the recommended option for every question was accepted.

1. **Names:** crate `ravendb-client`, repository `ravendb-rust-client` (§4.1). We don't pursue the `ravendb` crate name.
2. **Version scheme:** `MAJOR.MINOR` follows the RavenDB line, and `PATCH` is our own counter (§3).
3. **How changes move between lines:** merge forward from the oldest line, as upstream does (§3, §5.8).
4. **How much the sync is automated:** the scheduled check opens an issue, and Claude opens the PR when asked (§5.7).
5. **Docs site address:** `https://joshclose.github.io/ravendb-rust-client/` (§7.2).
6. **License:** MIT, with attribution to RavenDB Ltd. A quick legal check is still worth doing, of the EULA's clause "solely in order to communicate with the RavenDB application" and of the test-porting approach.
7. **Blocking API:** after parity (Phase 8). Built in Phase 8 as ADR-0013 describes.
8. **6.2 if parity slips past 2027-06-30:** decide at the end of Phase 3, with real progress numbers.
9. **What each line's docs show:** the tip of the line's branch (§7.2).
10. **Supported lines:** every line RavenDB supports; today that is 6.2 and 7.2.
11. **Hosting:** GitHub, with CI, releases and the docs site on GitHub Actions and the site served by GitHub Pages. This needs a public repository, plus a RavenDB developer license stored as a CI secret for the licensed-feature tests.
12. **MSRV:** Rust 1.92, about 10 months behind the current stable release. Raise it deliberately, never by accident; CI checks it.
13. **Session model:** tracked handles, `Doc<T>`, with dirty flags on by default ([ADR-001](docs/adr/0001-session-model.md), accepted on 2026-12-11).
14. **First releases (2026-12-12):** `6.2.0-alpha.1` and `7.2.0-alpha.1`, not `6.2.0` and `7.2.0`. A pre-release claims the crate names and proves the release pipeline without committing to a stable API: nobody had used the client outside its tests yet. `6.2.0` and `7.2.0` follow as each line's semver baseline. `6.2.0-alpha.1` was published from a maintainer's machine with a token, since crates.io only offers trusted publishing for crates that already exist. `7.2.0-alpha.1` was the first release that `release.yml` published, and every later release goes through it (§8).

## 12. Next steps

The Phase 0 kickoff steps are done, and so is the build-out through Phase 8, except for one step:

1. Publish `6.2.0` and `7.2.0` together as each line's semver baseline (Phase 8).

The two 7.2 areas that were `deferred` at the first releases were ported on 2026-12-13, and no file is deferred on either line. Conversations with AI agents are tested against a fake model inside the test process. The CDC sink operations that read the source database's schema or try a sink out are tested against PostgreSQL in a container. Both were released in `7.2.0-alpha.2` on 2026-12-13.

The `partial` entries that were real gaps were closed on 2026-12-13 and released in `6.2.0-alpha.2` and `7.2.0-alpha.3`: attachments streamed in batches, the before-query event, time series streamed entry by entry, nested metadata and the subscription worker's missing behavior. The `partial` entries left in each line's PARITY.md are deliberate differences (LINQ and expression overloads, assembly scanning, server-side helpers) or limits of the HTTP and TLS libraries.
