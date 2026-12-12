---
name: upstream-sync
description: Sync a RavenDB line's branch to a new upstream RavenDB.Client release (PLAN.md §5.5), oldest line first, ending in one pull request per line. Use when the upstream-check workflow opened an issue about a new release, or when asked to sync to a RavenDB version.
---

# Upstream sync

Brings one line's branch (`v6.2`, `v7.2`) up to a new upstream release, then repeats for the
next line. The spec is PLAN.md §5.5 and §5.8; conventions are in `docs/porting-guide.md`.

## Order across lines

Always oldest line first, with a merge forward in between:

1. Sync `v6.2` (this skill) → PR → a person merges it (and releases, if asked).
2. Merge `v6.2` into `v7.2` (skill `merge-forward`) → PR → merged.
3. Sync `v7.2` (this skill) → PR → merged.

Never merge a newer line into an older one. If only one line has a new release, sync only
that line, but still merge forward first if `v6.2` has unmerged changes.

## Before you start

- Clean working tree; `gh auth status` works; Docker is running; the .NET 10 SDK is
  installed (for `api-dump`).
- `git fetch origin`, then make sure the line branch is current:
  `git switch v6.2 && git pull --ff-only`.

## Steps for one line

1. **Is anything due?** Run `cargo xtask upstream check`. Exit code 0: nothing due; stop.
   Exit code 3: read which line and version it reports. Pick the **newest** stable release
   for this line; skipping intermediate patch releases is fine because drift compares the
   pin with the target directly.

2. **Branch.** `git switch -c sync/<version> v<line>`, for example `sync/6.2.25` from `v6.2`.

3. **Gather the work list.**
   ```sh
   cargo xtask upstream fetch        # clones/updates .upstream/ (all tags), checks out the pin
   cargo xtask api-dump <version>
   cargo xtask upstream drift <version>
   ```
   Read `upstream/sync/<version>.md` in full. It lists changed, added and deleted upstream
   files with their Rust targets and diffs, the API snapshot diff, changed upstream tests, the
   reference clients' commits in the range, changes already ported on an older line, sensitive
   spots (TCP protocol versions, exception types, `Constants.cs`, convention defaults), and
   whether the Docker image exists.

4. **Triage every item.** For each one, decide: port it, mark it `n/a` with a reason, or
   `deferred` with a reason and an issue (`gh issue create`). Write the decision into the
   sync report under the item. Common cases:
   - Only `VersionInfo.cs` changed: the sync is just a version bump (go to step 6).
   - The file's entry is `todo` (not ported yet): nothing to port now; whoever ports the
     file later ports the new version.
   - "Already ported on v6.2": confirm the Rust code already does it; don't port it twice.
   - The file is `n/a` (LINQ, Newtonsoft glue, …): read the diff anyway in case it hides a
     wire change, then keep it `n/a`.
   - New upstream files appear in the report as unmapped: add port-map entries
     (`cargo xtask upstream init-map` refreshes the map) and set their status.
   - A new tracked directory upstream: add it to `[tracked_paths]` in `upstream.toml`.

5. **Port each item.**
   - Read the C# diff (in the report, or `git -C .upstream/ravendb diff <pin>..<version> -- <path>`).
   - Check how the Node.js and Python clients ported the same change: their commits in the
     range are listed in the report; the clones are `.upstream/nodejs`, `.upstream/python`
     and `.upstream/java`. For 6.2-only code there is no reference client.
   - Write the Rust change following `docs/porting-guide.md`. Keep wire behavior identical
     to C#.
   - Port or write tests (skill `port-test`). Never mark a file as synced without tests.
   - If users will notice the change, update the guide page in `book/src/` and its sample in
     `book/examples/`.

6. **Bump and test.**
   ```sh
   cargo xtask upstream bump <version> --crate-version <next crate version>
                                            # pin, test image, crate metadata, version constant,
                                            # crate version and internal dependency versions
   cargo fmt --all
   cargo clippy --workspace --all-targets --all-features -- -D warnings
   cargo test --workspace
   cargo test --workspace -- --include-ignored    # the test driver starts the new image
   ```
   Unset `RAVENDB_TEST_URL` (or restart `cargo xtask test-server`) so the tests don't run
   against an old server. If cluster code changed (topology, failover, request executor,
   cluster transactions), also run the cluster suite (`cargo xtask test-server up --cluster`).

7. **Record the sync.**
   - Stamp the entries you ported:
     `cargo xtask upstream mark <paths>... [--status ported] [--rust <file>]...`. It sets the
     status and Rust paths if given, and the blob SHAs (never edit those by hand). Entries
     still `todo` need nothing: `verify` doesn't compare their blobs.
   - `cargo xtask parity` (never edit `PARITY.md` by hand).
   - `cargo xtask upstream verify` must pass.
   - The crate version (`--crate-version` in step 6): the patch number after parity
     (`6.2.3` → `6.2.4`), the pre-release number before it (`6.2.0-alpha.3` → `6.2.0-alpha.4`).
     `bump` writes it to `[workspace.package]` and to the internal dependencies in
     `[workspace.dependencies]`, which `cargo publish` needs to match. Keep `Cargo.lock` in
     step (`cargo update --workspace`).
   - Add a CHANGELOG entry: `## <crate version> (<date>)` with
     "Synced to RavenDB.Client <version>." and the user-visible changes. The release
     workflow copies this section into the GitHub Release.
   - `cargo xtask docs check`.

8. **Open the pull request** against the line's branch:
   ```sh
   git add -A && git commit -m "Sync to RavenDB.Client <version>"
   git push -u origin sync/<version>
   gh pr create --base v<line> --title "Sync v<line> to RavenDB.Client <version>" \
     --body-file upstream/sync/<version>.md
   ```
   Append `Closes #<n>` (the upstream-check issue) to the PR body. A person reviews and
   merges; don't merge it yourself.

9. **Next line.** After the PR is merged, run the `merge-forward` skill into the next line,
   then repeat this skill for that line.

## Releasing (only when asked)

After the sync PR is merged: on the line branch, tag the merge commit `v<crate version>` and
push the tag. `release.yml` checks the tag against the crate version, CHANGELOG and CI, then
publishes. Release `v6.2` before merging forward into `v7.2`.

## What `bump` changes

`cargo xtask upstream bump <version>` rewrites the pin in `upstream/upstream.toml`
(version, commit, `synced_on`, `test_image` looked up on Docker Hub; `--image` overrides),
`[package.metadata.ravendb]` in `crates/ravendb-client/Cargo.toml` and
`RAVENDB_CLIENT_VERSION`, the test driver's `DEFAULT_IMAGE` and `ravendb-embedded`'s
`SERVER_VERSION` (the server release it downloads). With `--crate-version` it also sets
`[workspace.package] version` and the versions of the internal dependencies in
`[workspace.dependencies]`; without it, it keeps the crate version (which must be on the pinned
line) and re-syncs the dependencies to it. `cargo test --workspace` checks that `DEFAULT_IMAGE`
and `SERVER_VERSION` match the pin and that the internal dependency versions equal the crate
version. The CHANGELOG is yours to update (step 7).
