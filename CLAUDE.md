# CLAUDE.md

Unofficial Rust port of the RavenDB C# client (`RavenDB.Client`). Crate `ravendb-client`,
import path `ravendb_client`. **[PLAN.md](PLAN.md) is the spec**; §11 records the decisions.
Contributor conventions are in [docs/porting-guide.md](docs/porting-guide.md); design records
in [docs/adr/](docs/adr/README.md).

## Commands

```sh
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace                                  # unit tests, no server
cargo test --workspace -- --include-ignored             # + integration tests (Docker, see Tests)
cargo test --workspace --features licensed-tests -- --include-ignored    # + licensed-server tests
cargo test -p ravendb-embedded -- --include-ignored     # downloads and runs the server binary
cargo xtask test-server up [--cluster] [--secure]       # long-lived server; prints RAVENDB_TEST_URL=…
cargo xtask test-server status | down

cargo xtask upstream fetch                # partial clones into .upstream/ (gitignored)
cargo xtask upstream verify               # CI guard: port map matches the pin
cargo xtask upstream check                # anything due on any line? exit 0 = no, 3 = yes
cargo xtask upstream route <file>         # which branch work on a C# file starts on
cargo xtask upstream drift <version>      # writes upstream/sync/<version>.md
cargo xtask upstream mark <paths>...      # stamp port-map entries after porting
cargo xtask upstream bump <version>       # move the pin, test image, crate metadata
cargo xtask upstream merge-forward        # merge the next older line into this branch
cargo xtask parity                        # regenerate PARITY.md
cargo xtask api-dump <version>            # NuGet -> upstream/api/<version>.json (.NET 10 SDK)
cargo xtask api-diff <from> <to>
cargo xtask docs check                    # book build, link check, rustdoc -D warnings, theme
cargo xtask docs theme                    # rebuild book/theme's CSS, highlight.js, fonts (npm)
cargo test -p ravendb-book-examples       # docs samples
```

## Where things live

| Path | What |
|---|---|
| `crates/ravendb-client/src/` | The client. Modules mirror C# namespaces (`documents::operations::counters`). |
| `crates/ravendb-client/tests/` | Integration tests (need a server) |
| `crates/ravendb-client-derive/` | `#[derive(Document)]` |
| `crates/ravendb-test-driver/` | Test servers and a fresh database per test (public `TestDriver` API) |
| `crates/ravendb-embedded/` | Downloads and runs the official server binary (`EmbeddedServer`) |
| `xtask/` | All `cargo xtask` commands |
| `tools/api-extractor/` | .NET app behind `api-dump` |
| `upstream/` | `lines.toml` (read from the default branch), `upstream.toml` (this branch's pin), `port-map.toml`, `api/`, `sync/` |
| `.upstream/` | Upstream and reference-client clones (gitignored) |
| `book/src/`, `book/examples/` | Docs site pages and their compiled, tested samples |
| `book/theme/`, `book/tailwind/` | The site's mdBook theme; its CSS, highlight.js, elements.js and fonts are built from `book/tailwind`. Based on Tailwind Plus, so not MIT: see `book/theme/README.md` |
| `book/src/brand/` | The logos (SVG masters), also served by the site at `/brand/` |
| `docs/` | Porting guide, ADRs and the style guide (not published) |
| `.github/workflows/` | ci, nightly, upstream-check, docs, release |

## Branches

- One branch per RavenDB line: `v6.2`, `v7.2` (default). Each has its own pin, port map,
  CHANGELOG and crate version (`6.2.x` from `v6.2`, `7.2.x` from `v7.2`).
- Routing: run `cargo xtask upstream route <file>`. Identical or different in both lines →
  work on `v6.2`, then merge forward. Only in 7.2 → work on `v7.2`.
- Changes flow `v6.2` → `v7.2` through `cargo xtask upstream merge-forward` and a PR merged
  with a merge commit. Line-specific code lives on its branch; no `cfg` switches between lines.

## Conventions (full rules: docs/porting-guide.md)

- Rust naming: no `I` prefix, no `Async` suffix, acronyms as words (`EtlConfiguration`),
  snake_case methods, getters without `get_`. Keep upstream suffixes (`…Operation`, `…Command`).
- One async API; sync and async C# twins map to the same Rust module (status `merged`).
- Overloads and option classes become builders (request builders implement `IntoFuture`).
- Errors: one `#[non_exhaustive]` `Error` enum; server types mapped as in `ExceptionDispatcher.cs`.
- Server enums: `#[non_exhaustive]` plus `Unknown(String)`. DTOs: `rename_all = "PascalCase"`,
  unknown fields ignored.
- Not ported 1:1: LINQ, Newtonsoft glue, `Lambda2Js`, sync duplicates (port-map status `n/a`
  with a reason). `Raven.Embedded` is ported into the `ravendb-embedded` crate (ADR-0012).

## Hard rules

- Never mark a file as synced without tests.
- Never edit `PARITY.md`, `upstream/api/*.json` or blob SHAs in `port-map.toml` by hand; use
  `parity`, `api-dump` and `upstream mark`.
- Keep `[tracked_paths]` in `upstream/upstream.toml` current.
- A change both lines need starts on the oldest branch (ask `upstream route`). **Never merge a
  newer line into an older one.**
- Port tests from the MIT Node.js, Python and Java clients. Upstream C# tests are AGPL: read
  them for behavior, never copy them. Never copy text from `ravendb/docs`.
- Don't merge PRs yourself; a person reviews and merges.

## Tests

- Unit tests need no server and live next to the code (`#[cfg(test)]`).
- Tests that need a server are marked `#[ignore = "requires a RavenDB server"]` and get a
  fresh database from `ravendb_test_driver::database()`. The driver uses `RAVENDB_TEST_URL`
  if set, otherwise starts a Docker container from this branch's pinned image. CI runs them
  with `-- --include-ignored` against a service container.
- Tests that fail on an unlicensed server (`LicenseLimit`) are also marked
  `#[cfg(feature = "licensed-tests")]` (test-only features of `ravendb-client` and
  `ravendb-book-examples`). CI passes `--features licensed-tests` only when the
  `RAVEN_License` secret exists; fork PRs compile them out.
- A RavenDB license is in the gitignored `ravendb-license.json` (read through
  `RAVENDB_TEST_LICENSE_FILE`, set in `.cargo/config.toml`). It enables `test-server up
  --cluster` and licensed features. Never print, copy or commit its contents.
- User-visible changes update the guide page and its sample in `book/examples`.
- Visual work (the site, README, diagrams, images) follows
  [docs/style-guide.md](docs/style-guide.md): its logos, colours and type. Don't redraw
  the logos or add colours outside its scales.

## Skills (`.claude/skills/`)

- `upstream-sync`: sync a line to a new upstream release (oldest line first), ending in a PR.
- `merge-forward`: merge an older line's branch into the next newer one.
- `port-area`: port a C# area during the build-out.
- `port-test`: turn a C# or Node.js test into a Rust integration test.
