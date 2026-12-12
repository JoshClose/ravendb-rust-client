# Contributing

Thanks for helping. This is an unofficial, community port of the RavenDB C# client: see the
status in the [README](README.md) and the roadmap in [PLAN.md](PLAN.md).

Before writing code, read:

- [docs/porting-guide.md](docs/porting-guide.md): how C# maps to Rust, where code and tests
  go, and how to update the port map
- [docs/adr/](docs/adr/README.md): design decisions, accepted and proposed

## Tools

- Rust stable. The minimum supported version is the workspace `rust-version` (1.92); CI
  checks it.
- Docker, for the integration tests. The test driver starts a RavenDB container itself, or
  uses the server in `RAVENDB_TEST_URL`.
- The .NET 10 SDK, only if you run `cargo xtask api-dump`.
- mdBook 0.5 and lychee, only if you run `cargo xtask docs check`.

## Which branch to target

Each RavenDB line has its own branch: `v6.2` and `v7.2`. Changes flow forward from the oldest
line, never backward.

- A change both lines need (most fixes, refactors, tooling, CI, docs for shared features)
  targets **`v6.2`**. A maintainer merges it forward to `v7.2`.
- A change only 7.2 needs (a feature 6.2 doesn't have, such as AI or vector search) targets
  **`v7.2`**.
- When porting a C# file, `cargo xtask upstream route <file>` tells you which.

Don't open the same change against both branches.

## Before opening a pull request

```sh
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo test --workspace -- --include-ignored    # integration tests; needs Docker
cargo xtask upstream verify      # if you touched the port map or ported code
cargo xtask docs check           # if you touched book/ or public docs
```

In the pull request, list the upstream C# files the change ports, if any.

## Tests

- Unit tests (no server) go next to the code. Tests that need a server go in
  `crates/ravendb-client/tests/` and are marked `#[ignore = "requires a RavenDB server"]`.
- Port tests from the MIT-licensed Node.js, Python and Java clients, and say where each came
  from. The upstream C# tests are AGPL-licensed: use them to understand behavior, but write
  your own test code.

## Benchmarks

`crates/ravendb-client/benches/client.rs` is a [criterion](https://docs.rs/criterion) suite
for the client's CPU-bound work. It needs no server:

| Group | What it measures |
|---|---|
| `rql/` | building a query with the query builder and writing its RQL |
| `index_query/` | `IndexQuery::query_hash`, the HTTP cache key of a query |
| `documents/` | writing 300 documents with `@metadata` into a batch request, and reading a load response of 300 documents back into entities |
| `session/` | storing 300 entities in a session, `what_changed` over them, and `has_changes` after editing some |

```sh
cargo bench -p ravendb-client                                  # everything
cargo bench -p ravendb-client -- session/                      # one group (a name filter)
cargo bench -p ravendb-client -- --save-baseline before        # keep a run to compare with
cargo bench -p ravendb-client -- --baseline before             # compare with it
cargo bench -p ravendb-client --no-run                         # build only
```

Results go to `target/criterion/`. Compare runs on the same machine; the numbers are for
spotting regressions in a change, not for publishing.

## Port map and parity

Ported code updates its entries in `upstream/port-map.toml` (status and Rust paths), then runs
`cargo xtask upstream mark` and `cargo xtask parity`. Don't edit blob SHAs, `PARITY.md` or the
API snapshots by hand. Details are in the porting guide.

## Documentation

User-visible changes update the guide in `book/src/` and its samples in `book/examples/`,
which are compiled and tested. Write your own text; RavenDB's documentation has no license
that allows copying.

## API compatibility

Within a major line (6.x, 7.x) a release may add API but never break it (PLAN.md §3). From
the first stable release on (`7.2.0` on this branch), `release.yml` runs
[cargo-semver-checks](https://github.com/obi1kenobi/cargo-semver-checks) against the newest
stable release of the same major version on crates.io before it publishes. To run the same
check locally, for example on a change you suspect breaks something:

```sh
cargo install cargo-semver-checks --locked
cargo semver-checks --package ravendb-client --baseline-version 7.2.0 --release-type minor --all-features
cargo semver-checks --package ravendb-test-driver --baseline-version 7.2.0 --release-type minor --all-features
```

`--release-type minor` is deliberate: `PATCH` is our own counter and a routine sync may add
API, so every release is checked for breaking changes only. Until `7.2.0` is published there
is no baseline on crates.io; compare with a git revision instead, such as the branch you
started from:

```sh
cargo semver-checks --package ravendb-client --baseline-rev v7.2 --release-type minor --all-features
```

`ravendb-client-derive` is a proc-macro crate, which cargo-semver-checks can't analyze; its
behavior is covered by the client's tests.

## Design changes

A change to a public design decision (session model, query API, conventions and so on) needs
an ADR. Copy [docs/adr/template.md](docs/adr/template.md), take the next number, and open it
as "Proposed" in the pull request.

## License

By contributing, you agree that your contributions are licensed under the [MIT license](LICENSE).
