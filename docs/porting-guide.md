# Porting guide

How to port code from the official C# client (`RavenDB.Client`) to `ravendb-client`. It
expands PLAN.md §4.1, §4.4, §4.6, §5.2 and §6. Design decisions that are still open live in
[docs/adr/](adr/README.md); where an ADR and this guide disagree, the accepted ADR wins.

## 1. Sources

- **The spec** is the C# client at this branch's pinned commit (`upstream/upstream.toml`).
  `cargo xtask upstream fetch` puts a partial clone in `.upstream/ravendb`, checked out at
  the pin. Port from the source, not from RavenDB's documentation: the source is what the
  server actually sees.
- **Reference clients.** The Node.js, Python and Java clients (all MIT) are ports of the same
  C# code. Read them to see how others translated C#-isms without LINQ. Their versions are
  pinned in `upstream.toml` under `[reference_clients]`, and `fetch` clones them into
  `.upstream/nodejs`, `.upstream/python` and `.upstream/java`. None of them has a 6.2 release, so
  6.2-only code is ported straight from C#.
- **Work on the right branch.** Before porting a file, run
  `cargo xtask upstream route <file>`. Files that exist in both lines, identical or not, are
  ported on `v6.2` in their 6.2 form and merged forward. Files only in 7.2 are ported on
  `v7.2`. Never use `cfg` switches for line differences: each branch has its own code.

## 2. Module layout

Modules mirror C# namespaces, so either side can be found from the other.

| C# | Rust |
|---|---|
| `Raven.Client.Http` | `ravendb_client::http` |
| `Raven.Client.Documents.Session` | `ravendb_client::documents::session` |
| `Raven.Client.Documents.Operations.Counters` | `ravendb_client::documents::operations::counters` |
| `Raven.Client.ServerWide.Operations` | `ravendb_client::server_wide::operations` |
| `Raven.Client.Exceptions` | `ravendb_client::exceptions` |

- A C# namespace folder becomes a Rust directory module with a `mod.rs`, so folders match
  one to one.
- Name files in snake_case for what they hold, dropping words the module path already says:
  `Operations/Counters/CounterBatchOperation.cs` →
  `documents/operations/counters/batch.rs`. Small related C# files (a command, its result
  and its options) may share one Rust file. Every C# file still gets its own port-map entry.
- Type names keep their upstream form apart from the naming rules below, so
  `CounterBatchOperation` stays `CounterBatchOperation`.
- The deep paths are for traceability. Users get short paths from re-exports at the crate
  root and in `ravendb_client::prelude`. Re-export the types users name in everyday code;
  leave DTOs and commands at their full path.

## 3. Naming

Follow the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/naming.html).

| C# | Rust | Rule |
|---|---|---|
| `IDocumentSession` | `DocumentSession` | No `I` prefix on traits or types |
| `ETL`, `TCP`, `AI` in names (`GetTcpInfoCommand`, `GenAiConfiguration`) | `GetTcpInfoCommand`, `GenAiConfiguration`, `RqlToken` | Acronyms count as one word |
| `LoadAsync`, `SaveChangesAsync` | `load`, `save_changes` | No `Async` suffix; snake_case |
| `GetStatistics()`, `GetMetadataFor(x)` | `statistics()`, `metadata_for(x)` | Getters drop `Get` |
| `IsLoaded(id)` | `is_loaded(id)` | Boolean queries keep `is_` / `has_` |
| `MaxNumberOfRequestsPerSession` | `max_number_of_requests_per_session` | Field and method names in snake_case |
| `Constants.Documents.Metadata.Collection` | `constants::documents::metadata::COLLECTION` | Constants in SCREAMING_SNAKE_CASE |
| `PutIndexesOperation`, `GetDocumentsCommand` | same | Keep `…Operation`, `…Command`, `…Result` suffixes |

Wire names never change: JSON property names, query-string parameters, header names and RQL
keywords stay exactly as C# sends them, through serde renames where needed.

## 4. Mapping C# constructs

| C# | Rust |
|---|---|
| `IDocumentSession` + `IAsyncDocumentSession` (two files per feature) | One async `DocumentSession`. Both C# files list the same Rust module; the twin you didn't port from gets status `merged`. |
| Method overloads | Distinct method names, or a request builder that implements `IntoFuture`: `session.load::<User>(id).include("CompanyId").await` |
| Option classes, optional parameters | A builder, or a struct with `Default` plus setters. Option structs are `#[non_exhaustive]` so fields can be added. |
| `Task<T>`, `CancellationToken` | `async fn`. Callers cancel by dropping the future; timeouts go in options. |
| `IDisposable` | `Drop` as a best effort, plus an explicit `async fn close()` for subscriptions, the Changes API and bulk insert |
| Events (`OnBeforeStore`, …) | Closures registered on the store or session; registration returns a handle that unregisters |
| `object`, `dynamic`, blittable JSON | `serde_json::Value`, or `Box<RawValue>` to keep documents unparsed until needed |
| Finding `Id` by reflection | `#[derive(Document)]` implements the identity trait and respects serde renames. Types without it use the explicit-id APIs. |
| `TimeSpan`, `DateTime`, `DateTimeOffset` | `std::time::Duration` and chrono types, serialized in RavenDB's wire formats (ADR-0006) |
| Enums the server sends | `#[non_exhaustive]` with an `Unknown(String)` variant, so a newer server can't break deserialization |
| Result and configuration DTOs | Plain structs, `#[serde(rename_all = "PascalCase")]`, `Option<T>` for nullable fields, unknown fields ignored (never `deny_unknown_fields`). Results are `#[non_exhaustive]`. |
| `Raven-Clr-Type` metadata | `Raven-Rust-Type` by default; configurable in conventions for .NET interop (ADR-0004) |
| LINQ queries | The query builder or raw RQL (ADR-0002) |
| `static` mutable state, `ConcurrentDictionary` caches | Per-store state behind `Arc`; no global mutable state |

Further rules:

- **Behavior matches C#.** Port defaults, URL building, query-string order, header values and
  retry rules exactly. The generated RQL must match C# byte for byte. If C# has a bug that
  affects the wire, port it and leave a comment pointing at the C# code.
- **DTO parity.** Tag DTOs with their upstream type, for example
  `#[ravendb(upstream = "Raven.Client.Documents.Operations.ETL.RavenEtlConfiguration")]`. A
  test compares their serialized field names with the API snapshot, so a missed property fails
  CI (PLAN §5.6).
- **Commands and operations.** Each C# `RavenCommand<T>` becomes a type that implements the
  `RavenCommand` trait: it builds the HTTP request and parses the response. Operations wrap
  commands, as in C#.
- **Locks and `.await`.** Never hold a lock guard across `.await`; clippy's
  `await_holding_lock` lint is set to deny.
- **Public API stability.** Breaking changes happen only when a new major line starts.
  Use `#[non_exhaustive]` on results, enums and errors, and builders or `Default` for options,
  so later minor lines can add to them.
- **Comments.** Link back to upstream where it helps a reviewer:
  `// Port of Raven.Client/Http/RequestExecutor.cs: ChooseNodeForRequest`.

## 5. Errors

- The crate has one error type, `ravendb_client::Error`, an enum marked `#[non_exhaustive]`.
  Its variants follow RavenDB's exception hierarchy (`Raven.Client.Exceptions.*`), named
  without the `Exception` suffix: `ConcurrencyException` becomes `Error::Concurrency`,
  `DatabaseDoesNotExistException` becomes `Error::DatabaseDoesNotExist`, and so on.
- **Server errors.** The server sends a JSON body with a `Type` field holding the .NET
  exception type name. The mapping from that name to a variant is ported from
  `Exceptions/ExceptionDispatcher.cs`. A type name with no variant becomes
  `Error::Server { type_name, message, .. }`, so a newer server never produces an
  unreadable error.
- **Adding a server exception.** Add the variant, add its type name to the dispatcher port,
  and add a unit test that feeds the dispatcher a captured error body. `upstream drift` flags
  changes to exception types as sensitive.
- **Base-class catches.** C# code often catches a base class (`ConflictException` covers
  `ConcurrencyException`). The Rust enum is flat; where C# relies on a base class, add a
  helper such as `Error::is_conflict()`.
- **Client-side errors.** C# argument and state checks (`ArgumentException`,
  `InvalidOperationException`) become error variants, not panics. Panic only on broken
  internal invariants. Checks that only exist because C# allows `null` usually disappear
  because the Rust types rule the case out.
- **Transport errors** (connection failures, TLS, timeouts) wrap the underlying error as a
  source, after the request executor's retry and failover logic has run, as in C#.

## 6. What isn't ported 1:1

| Upstream | Why not | Replacement |
|---|---|---|
| `Documents/Linq` (the LINQ provider) | Needs expression trees | The query builder and raw RQL |
| Index definitions written as LINQ expressions | Same | String maps (C# LINQ syntax) and JavaScript indexes (ADR-0003) |
| `Json/Serialization` (Newtonsoft glue), Sparrow's blittable format | .NET serialization stack | serde |
| Patch expressions translated by `Lambda2Js` | Needs expression trees | JavaScript patch scripts and path-based helpers |
| Sync API duplicates | One async API is enough | The async API, plus the `blocking` facade (ADR-0005, ADR-0013) |
| `Raven.Embedded` | Ships a .NET server | A later `ravendb-embedded` crate that downloads and runs the server |

These files still have port-map entries, with status `n/a` and a note, so upstream changes to
them still show up in drift reports.

## 7. The port map

`upstream/port-map.toml` has one entry per upstream file under the tracked paths, one entry
per line, sorted by path (which keeps merges between branches clean):

```toml
"src/Raven.Client/Documents/Operations/Counters/CounterBatchOperation.cs" = { rust = ["crates/ravendb-client/src/documents/operations/counters/batch.rs"], status = "ported", blob = "3f9c…" }
```

| Status | Meaning | Needs a note |
|---|---|---|
| `todo` | Not started | No |
| `ported` | Fully ported and tested | No |
| `partial` | Some of it ported; the note says what is missing | Yes: what is missing and the phase or issue that completes it |
| `merged` | Covered by another entry's Rust code (for example the sync twin of an async file) | No, but `rust` lists the shared path |
| `n/a` | Deliberately not ported (§6) | Yes |
| `deferred` | Will be ported later, or a sync change postponed | Yes: why, and the phase or issue that will port it |

Updating it after you port something:

1. Set the status and Rust files and stamp the blob SHA at the pinned commit:
   `cargo xtask upstream mark <paths>… --status ported --rust <rust file>…`. Paths may be
   relative to `src/Raven.Client` and may be globs. Without `--status`, `mark` refuses
   entries still marked `todo`. **Never edit `blob` by hand.**
2. Add `note = "…"` to the entry by hand where the table above asks for one.
3. Run `cargo xtask parity` to regenerate `PARITY.md`. Never edit `PARITY.md` by hand.
4. Run `cargo xtask upstream verify`. It fails if a `ported`, `partial` or `merged` entry's
   blob differs from the pinned commit, if an entry that needs a note has none, if a listed
   Rust file doesn't exist, or if the map and the files at the pinned commit don't match
   one to one.

Never mark a file as synced without tests that cover the ported behavior. If a new upstream
directory should be tracked, add it to `[tracked_paths]` in `upstream/upstream.toml` and run
`cargo xtask upstream init-map`.

## 8. Tests

### Where they go

| Kind | Location | Server |
|---|---|---|
| Unit tests: request building (URL, method, headers, body), response parsing, RQL generation, conventions, serde round trips | `#[cfg(test)] mod tests` in the same file | No |
| Captured JSON fixtures for unit tests | `crates/ravendb-client/tests/fixtures/<area>/`, loaded with `include_str!` | No |
| Integration tests | `crates/ravendb-client/tests/`, grouped by area | Yes |
| Cluster, secured and licensed-feature tests | Later phases; gated like integration tests and run nightly | Yes |
| Docs samples | `book/examples/` (§9) | Mostly yes |

Every test that needs a server is marked `#[ignore = "requires a RavenDB server"]` and gets
a fresh database from `ravendb_test_driver::database()`. The driver uses the server in
`RAVENDB_TEST_URL` if set; otherwise it starts one Docker container per test process from
this branch's pinned image. Plain `cargo test` therefore never needs a server; CI runs the
ignored tests with `-- --include-ignored` against a service container running the pinned
image, and nightly against newer servers as well.

```sh
cargo test --workspace -- --include-ignored
# or keep one server running between runs:
cargo xtask test-server up      # prints the RAVENDB_TEST_URL=… line to export
```

Cluster and licensed-feature tests need a RavenDB license; a free developer license works. Save
it as `ravendb-license.json` in the workspace root. The file is gitignored, and
`.cargo/config.toml` points `RAVENDB_TEST_LICENSE_FILE` at it, so `cargo test` and
`cargo xtask test-server up --cluster` both pick it up. `RAVEN_License` (the license JSON
itself) takes precedence when set; CI sets it from the `RAVEN_License` repository secret.

### AI agent tests and the fake model

Tests that need the server to call an AI model use the fake OpenAI-compatible model in
`crates/ravendb-client/tests/support/fake_model.rs` (`mod support;` in the test file; see
`tests/ai_conversations.rs`). It runs in the test process on `0.0.0.0` and an ephemeral port,
answers the server's `POST <endpoint>/chat/completions` calls from a script of replies
(content, tool calls, or a raw HTTP response; streamed as server-sent events when the server
asks for `stream: true`), and records every request. Its connection string carries a dummy
API key; no real provider or key is ever involved.

```rust
let model = FakeModel::start().await?;
model.put_connection_string(&store, "fake-model").await?; // OpenAI settings, plain http
model.reply(Reply::json(&json!({ "Answer": "Sunny" })));
model.reply(Reply::tool_call("call_1", "GetTemperature", &json!({ "City": "Paris" })));
// ... run conversation steps for an agent on "fake-model" ...
let calls = model.chat_requests(); // the bodies the server sent
```

The server reaches the model at `http://$RAVENDB_TEST_MODEL_HOST:<port>/v1`. The default host,
`host.docker.internal`, reaches the host from a container: Docker Desktop provides the name,
and on Linux the containers get `--add-host=host.docker.internal:host-gateway` (the test
driver, `cargo xtask test-server up` and the CI service containers pass it). Set
`RAVENDB_TEST_MODEL_HOST=127.0.0.1` for a server that runs on the host itself, or another
address the server can reach.

AI agents need a licensed server, so these tests are behind `licensed-tests`. With
`RAVENDB_RECORD_FIXTURES=1` they record their wire traffic into
`tests/fixtures/ai_conversations/` (see the README there).

### CDC sink tests and the PostgreSQL container

Tests that need a source database for a CDC sink use
`crates/ravendb-client/tests/support/postgres.rs` (`#[path = "support/postgres.rs"] mod
postgres;`; see `tests/cdc_sink_source.rs`). `Postgres::start()` runs a `postgres` container
with `wal_level=logical` and a published port, shared by the tests that run at the same time
and removed after the last one. Each test gets its own database in it:

```rust
let source = Postgres::start()?.database("create table orders (id serial primary key);")?;
source.execute("insert into orders default values")?;        // psql in the container
let connection = source.connection_string("shop");           // an Npgsql SqlConnectionString
```

The tests need the `docker` command, also when `RAVENDB_TEST_URL` points at a server that
runs elsewhere, but no PostgreSQL client: SQL runs through `psql` inside the container. The
RavenDB server reaches the container at `$RAVENDB_TEST_POSTGRES_HOST:<published port>`, by
default at `host.docker.internal` (as for the fake model above); set
`RAVENDB_TEST_POSTGRES_HOST=127.0.0.1` for a server on the host itself.

Reading a schema, previewing a mapping and a dry run work without a license. Adding a sink
doesn't, so only the test that runs a real sink is behind `licensed-tests`.

### Where ported tests come from

- Port tests from the **Node.js, Python and Java** clients. They are MIT-licensed ports of
  the C# tests, organized by feature and by `RavenDB_XXXXX` issue number. Put a comment at
  the top of each ported test naming its source file and client.
- The **upstream C# tests** (`test/FastTests`, `test/SlowTests`, `test/SlowTests.Issues`) are
  AGPL-licensed. Read them to learn what behavior to test, then write your own test. Never
  copy their code or comments.
- Expected RQL strings come from the reference clients' tests, which makes them good unit
  tests: build the query and compare the RQL and parameters, with no server.
- Keep the upstream names where they help tracing: Node's `RavenDB_14989.ts` becomes a module
  `ravendb_14989` under `tests/…/issues/`.

The `port-test` skill (`.claude/skills/port-test/SKILL.md`) walks through one test.

## 9. Documentation samples

- Guide pages live in `book/src/`. Their code samples live in the `ravendb-book-examples`
  crate (`book/examples/`), one Rust file per page, so every sample is compiled and tested.
- Mark the part a page shows with anchors and include it from the page:

  ```rust
  // ANCHOR: open_session
  let session = store.open_session();
  // ANCHOR_END: open_session
  ```

  ```markdown
  {{#include ../examples/src/sessions.rs:open_session}}
  ```

  The include path is relative to the page.
- Samples that talk to a server run as tests marked `#[ignore = "requires a RavenDB server"]`,
  so CI runs them in the integration job. `cargo test -p ravendb-book-examples` runs the rest.
- A change users will notice updates its page and sample in the same pull request. Docs for
  shared features are written on `v6.2` and merged forward; 7.2-only pages go on `v7.2`.
- `cargo xtask docs check` builds the book, checks links and runs rustdoc with
  `-D warnings`. Public items need doc comments.
- RavenDB's own docs (`ravendb/docs`) have no license: use them as hints for what to cover,
  and write our own text.

## 10. Checklist

- [ ] Worked on the branch `upstream route` named
- [ ] Module path mirrors the C# namespace; names follow §3
- [ ] Wire format matches C# (field names, URL, query string, headers, RQL)
- [ ] Unit tests, and integration tests marked `#[ignore = "requires a RavenDB server"]`
- [ ] Port-map entries updated, `upstream mark`, `parity`, `upstream verify`
- [ ] Guide page and sample updated if users will notice
- [ ] New public async methods and builder options forwarded in `ravendb_client::blocking`
  (ADR-0013): an `async fn` gets a blocking `fn`, a builder option a forward
- [ ] `cargo fmt`, `cargo clippy -- -D warnings`, `cargo xtask docs check`
