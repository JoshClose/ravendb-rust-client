---
name: merge-forward
description: Merge an older RavenDB line's branch into the next newer one (for example v6.2 into v7.2) with cargo xtask upstream merge-forward, check the result and open the merge PR (PLAN.md §5.8). Use after changes land on an older line branch, between syncs on release day, or when asked to merge forward.
---

# Merge forward

Changes that both lines need land on the oldest branch and flow forward:
`v6.2` → `v7.2` → later lines. This skill performs one step of that chain. Spec: PLAN.md §3
and §5.8.

**Never merge a newer line into an older one** (no `v7.2` → `v6.2`, no cherry-picks
backward). If a fix is needed on `v6.2`, it is made on `v6.2` and merged forward.

## Steps

1. **Update both branches.**
   ```sh
   git fetch origin
   git switch v6.2 && git pull --ff-only
   git switch v7.2 && git pull --ff-only
   ```
   `merge-forward` merges the **local** `v6.2`, so it must match `origin/v6.2`. If
   `git log v7.2..v6.2` is empty, there is nothing to merge; stop.

2. **Work on a branch for the PR.**
   `git switch -c merge/v6.2-into-v7.2 v7.2` (add a date or version suffix if the name is
   taken).

3. **Run the merge.** `cargo xtask upstream merge-forward` (the working tree must be clean;
   `--from <branch>` overrides the next older line, `--skip-tests` skips `cargo test`). It:
   - runs `git merge --no-ff --no-commit v6.2`
   - keeps this branch's version of per-line files: `upstream/upstream.toml`, the crate
     versions (`[workspace.package]` and the internal dependency versions in
     `[workspace.dependencies]`), `CHANGELOG.md` (API snapshots are named by version and
     never conflict)
   - merges `upstream/port-map.toml` entry by entry: it takes the incoming entry only when
     its blob equals the file's blob at this branch's pinned commit (the file is identical in
     both lines); otherwise it keeps this branch's entry, and an incoming `todo` never
     replaces an entry that is further along
   - regenerates `PARITY.md` and runs `cargo xtask upstream verify` and the tests
   - leaves the merge staged for review (with `--commit` it commits when nothing conflicts
     and verify and the tests pass)

4. **Read its report** (printed to stdout: port-map entries taken, kept, kept over `todo`,
   and dropped). Check:
   - **Conflicts it could not resolve** in Rust code. Resolve them by hand, keeping this
     line's behavior where the C# files differ between lines (`cargo xtask upstream route
     <file>` tells you), then `git add` them.
   - **Entries kept from this branch** whose Rust code the merge changed. The 6.2 change
     reached shared Rust code, but the 7.2 C# file differs. Check whether the 7.2 behavior
     still holds; adapt the code in this PR if it is small, or record it for the next `v7.2`
     sync (`deferred` with a note and an issue).
   - **Dropped entries**: incoming entries for files that differ or don't exist at this
     branch's pin. Make sure this branch's map still covers those files.
   - **Verify failures and drift.** These are handled by the normal sync procedure (skill
     `upstream-sync`), not by editing blobs.

5. **Test on this line's server.**
   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --all-features -- -D warnings
   cargo test --workspace
   cargo test --workspace -- --include-ignored    # driver starts this branch's pinned image
   cargo xtask upstream verify
   cargo xtask docs check
   ```
   Then finish the merge with `git commit --no-edit` (keep the merge commit; never rebase
   or squash it).

6. **Open the PR.**
   ```sh
   git push -u origin merge/v6.2-into-v7.2
   gh pr create --base v7.2 --title "Merge v6.2 into v7.2" --body "<the merge-forward report>"
   ```
   State in the body: **merge with a merge commit; do not squash or rebase.** Squashing
   loses the merge parent, and the next merge forward would conflict on the same changes.
   A person reviews and merges.

7. **Later lines.** If there is a line newer than the target (for example `v8.0`), repeat
   from step 1 with `v7.2` → `v8.0` after this PR is merged.

## Release day

Upstream usually releases both lines together. The order is: sync `v6.2` and release, merge
forward into `v7.2`, then sync `v7.2` and release.
