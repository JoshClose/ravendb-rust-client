---
name: port-area
description: Port an area of the RavenDB C# client (a namespace or feature such as Documents/Operations/Counters) to ravendb-client during the build-out, including routing to the right line branch, tests, docs and port-map updates. Use when asked to port, implement or build a C# area, operation or feature.
---

# Port a C# area

The full conventions are in `docs/porting-guide.md`; read it first. This skill is the
procedure. One area per branch and PR keeps reviews small; independent areas can be ported
in parallel in separate git worktrees.

## 1. Scope the area

- Find its port-map entries:
  `grep '"src/Raven.Client/Documents/Operations/Counters/' upstream/port-map.toml`.
- Note which are `todo`, which are already `n/a` or `merged`, and which C# files are sync
  twins of async ones (`merged`).
- Check PLAN.md §9 for the phase the area belongs to and its dependencies (for example,
  operations need the Phase 1 `RavenCommand` and `Operation` traits).
- Check `docs/adr/` for decisions that apply (session model, queries, indexes, conventions).

## 2. Route it

For each file, run `cargo xtask upstream route <file>`:

- identical or different in both lines → work on **`v6.2`** (port the 6.2 form), merge
  forward later
- only in 7.2 → work on **`v7.2`**

If an area mixes both, port the shared files on `v6.2` first; the 7.2-only files follow on
`v7.2` after the merge forward. Create a branch from the routed line branch:
`git switch -c port/<area> v6.2`.

## 3. Read the sources

- `cargo xtask upstream fetch`, then read the C# files in `.upstream/ravendb`, which is
  checked out at this branch's pinned commit.
- Read how the Node.js, Python and Java clients ported the same files (`.upstream/nodejs`,
  `.upstream/python`, `.upstream/java`), for ways to express C#-isms without LINQ,
  overloads or reflection. Port behavior from C#, not from them.

## 4. Write the Rust code

- Module path mirrors the C# namespace (`documents::operations::counters`), one directory
  with a `mod.rs` per namespace folder.
- Naming, builders, errors, DTO rules and enum rules as in the porting guide §3 to §5.
- DTOs: `#[serde(rename_all = "PascalCase")]`, `#[non_exhaustive]` on results, and the
  `#[ravendb(upstream = "Raven.Client.…")]` tag for the DTO parity test.
- Wire format identical to C#: URL, query-string order, method, headers, body.
- Re-export everyday types at the crate root or in `prelude`.
- Doc comments on every public item (rustdoc runs with `-D warnings`).

## 5. Tests

- Unit tests in the same file: request building against expected URL and body, parsing of
  captured JSON fixtures (`crates/ravendb-client/tests/fixtures/<area>/`), RQL strings.
- Integration tests in `crates/ravendb-client/tests/`, marked
  `#[ignore = "requires a RavenDB server"]`, ported from the Node.js, Python or Java suites
  (skill `port-test`). C# tests are AGPL: reference only.

## 6. Docs

If users will call it, add or extend the guide page in `book/src/` (following the section
structure of RavenDB's docs) with samples in `book/examples/` included through `// ANCHOR:`
markers. Write our own text.

## 7. Update the port map

1. For each file, set the status (`ported`, `partial` with a note and issue, `merged`,
   `n/a` with a reason, `deferred` with a note and issue) and the Rust paths, and stamp the
   blob SHA, in one step:
   `cargo xtask upstream mark <paths>... --status ported --rust <rust file>...`
   (paths may be relative to `src/Raven.Client` and may be globs). Notes are edited by hand
   in `port-map.toml`; blob SHAs never are.
2. `cargo xtask parity` regenerates `PARITY.md`.

## 8. Check and open the PR

```sh
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo test --workspace -- --include-ignored
cargo xtask upstream verify
cargo xtask docs check
gh pr create --base v6.2 --title "Port <area>" --body "<C# files ported, statuses, tests>"
```

Use the routed branch as `--base`. A person reviews and merges; shared work then reaches
`v7.2` through the `merge-forward` skill.
