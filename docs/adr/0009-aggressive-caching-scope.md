# ADR-0009: Aggressive caching scope

- **Status:** Accepted
- **Date:** 2026-12-11
- **Related:** PLAN.md Phase 2; ADR-0001 (session model), ADR-0007 (transport, commands and
  operations), ADR-0008 (Changes API transport)

## Context

Aggressive caching serves cached GET responses without asking the server while they are
younger than a duration, and (in `TrackChanges` mode) until the Changes API reports a change.
C# turns it on with `store.AggressivelyCacheFor(duration)` (`DocumentStore.cs`), which sets
`RequestExecutor.AggressiveCaching`, an `AsyncLocal<AggressiveCacheOptions>`, and returns an
`IDisposable` that restores the previous value. `DisableAggressiveCaching` sets it to `null`
the same way. Because the value is an `AsyncLocal`, it applies to the code that awaits inside
the `using` block, and to tasks started from it, but not to other requests the application
makes on the same executor at the same time.

`RequestExecutor.TryGetFromCache`, `MultiGetCommand.CreateRequest` (which answers a whole
multi-get from the cache, sending nothing) and `HttpCache.SetNotFound` read the value.

Rust has no `AsyncLocal`. The options:

## Options

### Option 1: executor-wide value only

`aggressively_cache_for(d).await` sets `RequestExecutor::aggressive_caching` and returns a
guard that restores the previous value on drop. Simple, but every concurrent request of the
executor is affected while the guard lives, which is not what C# code expects (a web server
handling one request aggressively would cache every other request too).

### Option 2: tokio task id

Key the options by `tokio::task::try_id()`. It returns `None` inside `block_on` (the body of
`#[tokio::main]` and `#[tokio::test]`), and a value set by one task is invisible to the tasks
it spawns and to futures polled by `join!` in other tasks. Rejected.

### Option 3: `tokio::task_local!` scope, plus the guard

A task-local holds a stack of `(executor, options)` pairs. `scope.run(future)` runs a future
with the options pushed for one executor; `RequestExecutor::aggressive_caching()` returns the
innermost scope's options for that executor, else the executor-wide value. Awaiting the scope
instead gives Option 1's guard, for applications that want it process-wide.

```rust
let user = store
    .aggressively_cache_for(Duration::from_secs(300))
    .run(async { session.load::<User>("users/1").await })
    .await?;

let _guard = store.aggressively_cache().await?; // whole executor, until dropped
```

## Decision

Option 3. `DocumentStore::aggressively_cache_for`, `aggressively_cache` and
`disable_aggressive_caching` return an `AggressiveCacheScope` (with `mode` and
`for_database`). `run(future)` is the `AsyncLocal` equivalent; `.await` returns an
`AggressiveCachingGuard`. In `TrackChanges` mode both first await
`listen_to_changes_and_update_the_cache` (C#'s `FinalizeAggressiveCacheAsync`).
`MultiGetCommand` captures the options when it is created, in the caller's scope.

## Consequences

- Requests outside the scope are not affected, as in C#.
- Unlike `AsyncLocal`, a task-local does not flow into `tokio::spawn`: a task spawned inside
  `run` runs without the scope. Spawned work that should be cached aggressively wraps its own
  future in `run` (or uses the guard). Documented on `run`.
- Scopes nest; the innermost wins, so `disable_aggressive_caching().run(…)` inside an
  aggressive scope turns it off for its future, like C#'s nested `using` blocks.
- The executor keeps its executor-wide `Mutex<Option<AggressiveCacheOptions>>` for the guard;
  `aggressive_caching()` is the one place commands read.
- Not in C#: once the store listens to the changes, it bumps the cache generation, so
  responses cached before then are revalidated once. C# serves them until they expire even if
  the documents changed before it listened.

## Validation

Unit tests in `http/aggressive_cache.rs` and `documents/aggressive_caching.rs` (nesting, other
executors unaffected, guards restore the previous value) and integration tests in
`tests/session/aggressive_caching.rs` (loads, lazy multi-gets answered without requests,
invalidation by changes in `TrackChanges` mode).
