# Blocking API

The client is async. For programs that don't run an async runtime (command-line tools,
scripts, synchronous web frameworks, tests), the `blocking` cargo feature adds
`ravendb_client::blocking`: the same API with synchronous methods, the way
`reqwest::blocking` wraps reqwest.

```toml
[dependencies]
ravendb-client = { version = "7.2", features = ["blocking"] }
```

```rust
{{#include ../../examples/src/blocking.rs:first_steps}}
```

`use ravendb_client::blocking::prelude::*` brings in the blocking store, session and query
types, with the shared types of [`ravendb_client::prelude`](../api-reference.md).

## Don't call it from async code

A blocking call **panics** when the thread runs inside a Tokio runtime: in an `async fn`, in
a task, in `tokio::task::spawn_blocking` or in a `Handle::enter` scope. Blocking there would
stall the runtime's thread (or deadlock it). In async code, use the async API and `.await`
it. Tests of blocking code are plain `#[test]` functions, not `#[tokio::test]`.

## How the async API maps to it

The types have the same names as their async twins, at the same paths under `blocking`:
`blocking::DocumentStore`, `blocking::documents::session::DocumentQuery`,
`blocking::documents::changes::ChangesSubscription`. Types that have no async methods are
shared: `Doc<T>`, `SessionOptions`, `IncludeBuilder`, operations and commands, options and
results all come from the async modules.

| Async API | Blocking API |
|---|---|
| `session.save_changes().await?` | `session.save_changes()?` |
| `session.load::<T>(id).include(path).await?` | `session.load::<T>(id).include(path).wait()?` |
| `session.query::<T>().to_list().await?` | `session.query::<T>().to_list()?` |
| `query.await?` (a query builder) | `query.to_list()?` |
| `facet_query.await?` | `facet_query.execute()?` |
| a `Stream` of results | an `Iterator` of results |
| an `AsyncWrite` or `AsyncRead` argument | a `std::io::Write` or `std::io::Read` |
| `ChangesSubscription` (a `Stream`) | `ChangesSubscription` (an `Iterator`), or a callback |
| `worker.run(\|batch\| async { … })` | `worker.run(\|batch\| { … })` |

### Builders finish with `wait()`

A request that the async API builds and then awaits keeps its option methods and finishes
with `wait()`:

```rust
{{#include ../../examples/src/blocking.rs:builders}}
```

### Queries run with their terminal methods

`to_list`, `first`, `first_or_none`, `single`, `single_or_none`, `count`, `long_count`,
`any` and `stream` run the query. Group-by queries, facets (`aggregate_by(…).execute()`)
and suggestions (`suggest_using(…).execute()`) work the same way.

```rust
{{#include ../../examples/src/blocking.rs:queries}}
```

### Lazy operations

`Lazy::value` takes the session and runs every pending lazy operation in one request:

```rust
{{#include ../../examples/src/blocking.rs:lazy}}
```

### Streams are iterators

Query and document streams are iterators of `Result<StreamResult<T>>`; `next()` blocks
until the next result arrives. Time-series streams are iterators too: `stream().wait()?` on
a time-series handle iterates over entries, and `stream_time_series()?` on a query iterates
over results whose `entries` are iterators. Attachment contents are both iterators of chunks and
`std::io::Read`, and `stream_into` and `load_into_stream` write to any `std::io::Write`.

Going the other way, `attachments().store_stream` takes a `std::io::Read` (an open
`std::fs::File`, say). It reads nothing when called: `save_changes` reads it on the
runtime's blocking threads while it sends the batch, so the reader must be
`Send + 'static`. See
[Storing from a stream](../document-extensions/attachments.md#storing-from-a-stream) for
what reading a stream once means for failover.

```rust
{{#include ../../examples/src/blocking.rs:streaming}}
```

### Bulk insert

```rust
{{#include ../../examples/src/blocking.rs:bulk_insert}}
```

Call `finish()` to learn whether the bulk insert worked. Dropping the operation without
finishing it finishes it anyway, blocking, and ignores the result, as `std::io::BufWriter`
does when it flushes on drop.

## The Changes API

A subscription is an iterator: `next()` blocks until a change arrives, `next_timeout(…)`
waits a limited time and `try_next()` doesn't wait.

```rust
{{#include ../../examples/src/blocking.rs:changes_iterator}}
```

`subscribe(callback)` instead runs the callback for each change on a thread of its own, and
returns a `ChangesObserver`. Dropping the observer, or calling `close()`, stops the thread
and unsubscribes. The callback runs outside the runtime, so it can use the blocking API:

```rust
{{#include ../../examples/src/blocking.rs:changes_callback}}
```

## Data subscriptions

A worker's processor is a plain closure that returns a `Result`. It runs on a thread of its
own, and the batch is acknowledged when it returns `Ok`. `batch.open_session()` opens a
blocking session that tracks the batch's documents. `run` returns right away; `wait()` on
the returned `SubscriptionRun` blocks until the worker stops, and `wait_timeout(…)` waits a
limited time.

```rust
{{#include ../../examples/src/blocking.rs:subscription}}
```

## The runtime

Each blocking `DocumentStore` starts a Tokio runtime with two worker threads. Sessions,
executors, Changes API subscriptions, subscription workers, bulk inserts and streams made
from the store share it. Each blocking call runs its request on the calling thread, while
the runtime's threads keep the store's background work going between calls: connection
pools, topology updates, the Changes API connection and subscription workers. Clones of the
store are cheap and share everything. When the last of these objects is dropped (or
`store.close()` is called), the store is closed and the runtime stops.

Handlers that the async API runs inside its runtime run there in the blocking API too:
session events (`on_before_store`, …), `on_error` and `on_connection_status_changed`,
`on_progress`, and the subscription worker's hooks. They get the async types and must not
call the blocking API.

## Parts of the async API without a blocking form

The smuggler, raw commands through the `RequestExecutor` and the HiLo id generator have no
blocking form. RavenDB 7.2's additions are wrapped (`store.ai()` for AI agents, vector
search, query tags, optimistic concurrency modes, remote attachments), except the HiLo ids
by collection and type. `store.as_async()` returns the async store, and `store.block_on(future)` runs
any of its futures on the store's runtime:

```rust
{{#include ../../examples/src/blocking.rs:escape_hatch}}
```

`DocumentStoreBuilder::from(async_builder)` turns an async store builder into a blocking
one, for code that receives one (a test harness, for example).
