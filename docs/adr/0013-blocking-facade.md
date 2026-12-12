# ADR-0013: The blocking facade

- **Status:** Accepted
- **Date:** 2026-12-11
- **Related:** PLAN.md §1, §4.5 item 5, §4.6, §11 decision 7, Phase 8; ADR-0005 (blocking
  API), ADR-0001 (`Doc<T>` handles), ADR-0002 (queries), ADR-0008 (Changes API), ADR-0011
  (subscriptions)

## Context

ADR-0005 decided that the client stays async until parity and that Phase 8 adds a
`blocking` cargo feature with a `ravendb_client::blocking` module wrapping the async API,
the way `reqwest::blocking` wraps reqwest: same names, synchronous methods, an internal
runtime, and a panic when it is called from inside an async runtime. It left open how the
Changes API and subscriptions look in the facade. This ADR records how the facade is built.

The async API it wraps has these shapes:

- **Plain `async fn`s** (`save_changes`, `store`, `operations().send`, `close`).
- **Request builders that implement `IntoFuture`** (`session.load::<T>(id).include(…)`,
  queries, revisions, time-series reads, stream requests, index creation). Most of them
  borrow the session mutably for `'s` (ADR-0001, ADR-0002), so their futures are not
  `'static`.
- **Synchronous methods that only record state** (most of the session: `store_with_id`,
  `delete`, attachments, counters, patches, cluster-transaction values, query building).
- **`Stream`s**: query and document streams, Changes API subscriptions, attachment content.
- **Background tasks**: reqwest's connection tasks, the request executor's topology and
  health-check timers, the Changes API WebSocket worker (ADR-0008), the subscription worker
  and its TCP reader and writer (ADR-0011), the bulk-insert writer and heartbeat. Several of
  them are spawned with `Handle::try_current()` from synchronous methods
  (`changes().for_document`, `SubscriptionWorker::run`, `bulk_insert`).

`reqwest::blocking` runs a current-thread runtime on a dedicated thread and sends each
request to it over a channel, so its futures must be `Send + 'static`. Our futures borrow
the session and the query's out parameters (`&'s mut QueryStatistics`), so that design
doesn't fit without making every builder own its session.

## Options

### Runtime

1. **A current-thread runtime on a dedicated thread, requests sent over a channel**
   (reqwest). Needs `Send + 'static` futures: every builder would have to own an
   `Arc<Mutex<…>>` of its session instead of borrowing it. Rejected.
2. **A current-thread runtime driven only inside `block_on`.** Borrowed futures work, but
   nothing runs between calls: the Changes API socket isn't read, subscription batches
   aren't processed, connection keep-alives and topology timers stall while the caller's
   thread does something else. Rejected.
3. **A multi-thread runtime owned by the store, entered with `Runtime::block_on`**
   (chosen). Tokio's multi-thread `block_on` polls the future on the calling thread, so
   futures that borrow the session work unchanged, while the runtime's worker threads keep
   driving I/O, timers and every background task between calls. ADR-0005 mentioned a
   current-thread runtime; this is the closest design that keeps background work alive.

### Finishing builders

1. **A blanket `.wait()` on every `IntoFuture`, with a global runtime.** Tiny, but it isn't
   a blocking API: every call still returns a future and `.await` becomes `.wait()`
   everywhere, including `save_changes`. Rejected.
2. **Facade types that mirror the async types** (chosen). Plain `async fn`s become plain
   `fn`s. Builders keep their option methods (forwarded by a small macro) and finish with
   `.wait()`, which reads like the `.await` it replaces. Terminal methods of queries
   (`to_list`, `first`, `single`, `count`, `any`, `execute`) run the query directly.

## Decision

A `blocking` feature (enabling tokio's `rt-multi-thread`) adds `ravendb_client::blocking`:

- **Runtime.** `blocking::DocumentStoreBuilder::initialize` starts a multi-thread Tokio
  runtime with two worker threads (named `ravendb-blocking`) and the async store. Every
  facade object made from the store (sessions, queries, executors, changes, workers, bulk
  inserts, streams) holds an `Arc` of both, so the runtime outlives every call and every
  background task runs on it. Each blocking call is `Runtime::block_on` on the caller's
  thread. Synchronous calls that may spawn (`changes().for_*`, `run`, `bulk_insert`) run
  inside `Runtime::enter`. When the last facade object is dropped, the store is closed (as
  C#'s `Dispose` does; `close()` does it explicitly) and the runtime is shut down, waiting
  up to five seconds.
- **The guard.** Every blocking call panics with a message naming
  `ravendb_client::blocking` when the thread has a Tokio runtime context
  (`Handle::try_current()` is `Ok`): an async function, a task, `spawn_blocking` or a
  `Handle::enter` scope. This is stricter than Tokio's own check, which allows
  `spawn_blocking`; Tokio has no public way to ask whether blocking is allowed, and one rule
  ("not from a thread inside a Tokio runtime") is easy to state. Code running in a runtime
  uses the async API.
- **Shape.** Facade types have the same names, at the same paths under `blocking`, as their
  async twins (`documents::session::DocumentQuery` →
  `blocking::documents::session::DocumentQuery`), with the everyday ones re-exported at
  `blocking`'s root and in `blocking::prelude`. Types without async methods (DTOs,
  operations and commands, `Doc<T>`, `SessionOptions`, `IncludeBuilder`, the session events,
  results) are shared with the async API. `AsyncWrite` and `AsyncRead` arguments become
  `std::io::Write` and `Read`: the writers are polled on the caller's thread inside
  `block_on`, so a blocking write is fine there, and a bulk-insert attachment is read from
  its `Read` on the runtime's blocking threads. `blocking::DocumentStoreBuilder` converts
  from the async builder (`From`), so code that receives one (a test harness) can build
  either store.
- **Streams are `Iterator`s.** `StreamResults<T>`, `ChangesSubscription<T>` and the
  attachment streams (which are also `std::io::Read`) block in `next()`.
- **Changes API: both iterators and callbacks.** A `ChangesSubscription<T>` is an
  `Iterator<Item = Result<T>>`, with `next_timeout` and `try_next` for polling loops (they
  report a timeout or the end with `std::sync::mpsc`'s `RecvTimeoutError` and
  `TryRecvError`, as a channel receiver does).
  `subscribe(callback)` instead runs the callback on a dedicated thread for each change and
  returns a `ChangesObserver`; dropping it (or `close()`) unsubscribes and joins the thread.
  The callback thread is outside the runtime, so it may call the blocking API (load the
  changed document, for example).
- **Subscriptions: a synchronous processor on a dedicated thread.**
  `SubscriptionWorker::run(|batch| …)` takes a `FnMut(SubscriptionBatch<T>) -> Result<(), E>`.
  The async worker still owns the connection, the read-ahead, the acknowledgments and the
  reconnects; its processor hands each batch to a thread that runs the closure and reports
  back, so a batch is acknowledged when the closure returns, as in C#'s `Run(Action<…>)`.
  `batch.open_session()` gives a blocking session that tracks the batch's documents. A
  panicking closure counts as a processor error, as in the async API. `run` returns a
  `SubscriptionRun` with `wait()` and `wait_timeout()`. There is no iterator of batches, for
  the reason ADR-0011 gives for the async API: acknowledgment depends on the processor
  finishing.
- **Handlers stay where the async API runs them.** Session events, `on_error`,
  `on_connection_status_changed`, `on_progress` and the subscription hooks run inside the
  runtime (or inside the blocking call that triggers them), so they must not call the
  blocking API; they get the async types, as before. `on_after_acknowledgment` takes a
  plain closure instead of one returning a future, and gets the async batch.
- **Bulk insert finishes on drop.** `finish()` reports the outcome. Dropping an unfinished
  `BulkInsertOperation` finishes it, blocking and ignoring the result, the way
  `std::io::BufWriter` flushes on drop (the async operation can only finish in the
  background); dropped inside a runtime, it falls back to the async background finish.
- **An escape hatch.** `blocking::DocumentStore::as_async()` and `block_on(future)` run any
  async API on the store's runtime, for the parts the facade doesn't wrap.

## Consequences

- The facade is a mechanical layer: no request, retry or session logic of its own. A new
  async builder method needs a one-line forward in the facade; a new `async fn` needs a
  wrapper. Reviews of async API changes should check the facade.
- The sync C# twins (`DocumentSession.cs`, `IDocumentSession.cs`, …) stay `merged` into the
  async port in the port map; the facade isn't a port of any file.
- Not wrapped (reachable through `as_async()` and `block_on`): the smuggler (its exports
  and imports take files and `AsyncRead`/`AsyncWrite` streams), raw commands through
  `RequestExecutor` (the executor is returned as is), the HiLo generator
  (`hilo_id_generator`), `AggressiveCacheScope::run` (its task-local scope only covers one
  future; the guard form is wrapped), and the arguments of event handlers, which stay the
  async types. Results of operations that hold a stream (`GetAttachmentOperation`) come back
  as the async type; `blocking::documents::operations::attachments::AttachmentResult::from_async`
  makes them readable with `std::io::Read`.
- Both lines: the facade wraps the shared API on `v6.2`; 7.2-only APIs get their wrappers on
  `v7.2`. On `v7.2` they are: `store.ai()` (`blocking::documents::ai::AiOperations`); the
  query builder's vector search (`vector_search`, `vector_search_with`), `with_tag` (also
  on raw queries), `nulls` and the `where_*_method` comparisons; the session's
  `optimistic_concurrency_mode`, `set_optimistic_concurrency_mode` and
  `register_for_concurrency_check` (the deprecated `use_optimistic_concurrency` pair stays,
  deprecated as in the async API); `store_with_parameters` for remote attachments in the
  session and `remote_parameters` on bulk-insert attachments; and the subscription worker's
  `status` and `on_state_changed`. Not wrapped on `v7.2`: the multi-database and
  multi-type HiLo generators' `generate_document_id_for_*` (the HiLo generator isn't
  wrapped, as above); AI agent conversations aren't ported in the async API yet.

## Validation

- Unit tests: the guard panics inside a Tokio runtime (current-thread and multi-thread, in
  `spawn_blocking` and `Handle::enter` scopes too) and works from plain threads; background
  tasks run between calls; dropping the last handle closes the store, and doesn't block
  inside a runtime.
- `crates/ravendb-client/tests/blocking.rs` runs a representative subset of the integration
  scenarios through the facade with plain `#[test]`s: CRUD and includes, queries and
  aggregation, lazy operations, attachments, counters, time series, revisions, cluster
  transactions, streaming, bulk insert, indexes, operations, the Changes API (iterator and
  callback), subscription workers (a processor that uses a blocking session, and a failing
  one), a session outliving its store handle, and the panic from inside a runtime.
- The book's "Blocking API" page has tested samples in `book/examples`.

## Open questions

- Whether the number of worker threads should be configurable.
