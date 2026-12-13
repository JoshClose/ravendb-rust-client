# Data subscriptions

A data subscription is a query the server keeps running for you. A subscription worker
connects to it, receives the matching documents in batches, and acknowledges each batch once
your code has processed it. The server remembers where each subscription is, so a worker that
reconnects (or a new worker on the same subscription) continues from the first document that
wasn't acknowledged, and documents created or changed later arrive in new batches.

`store.subscriptions()` creates and manages subscriptions and opens workers on them. Its
methods work on the store's default database; `store.subscriptions().for_database("other")`
picks another one.

The samples on this page use this entity:

```rust
{{#include ../examples/src/subscriptions.rs:model}}
```

## Creating a subscription

`create_for::<T>()` creates a subscription on `T`'s collection. `create()` takes the query
in RQL, which can filter documents and project them with `select`. Both return the
subscription's name; the server picks one unless the options set it:

```rust
{{#include ../examples/src/subscriptions.rs:create}}
```

`SubscriptionCreationOptions` also sets the change vector to start from (`change_vector`),
the node responsible for the subscription (`mentor_node`, with `pin_to_mentor_node` to keep it
there), whether it starts disabled, and how archived documents are processed
(`archived_data_processing_behavior`).

### Including related data

Includes send related documents, counters and time series along with each batch, so the
batch's session can use them without asking the server. With `create_for`, set them with
`includes`, which appends an `include` clause to the query; in RQL, write the clause yourself
(`from Orders include Company`):

```rust
{{#include ../examples/src/subscriptions.rs:includes}}
```

A session opened from the batch holds the included documents, counters and time series, so
reading them makes no request. The batch also exposes them as `includes()`,
`counter_includes()` and `time_series_includes()`.

## Processing batches with a worker

`subscription_worker::<T>(options)` returns a worker; `run` starts it with a batch processor.
The processor is a closure that returns a future, called once per batch. When the future
completes with `Ok`, the worker acknowledges the batch. It reads the next batch while the
processor works on the current one.

```rust
{{#include ../examples/src/subscriptions.rs:worker}}
```

Each item of `batch.items()` has the document's `id()`, `change_vector()`, `metadata()` and
the server's JSON in `raw_result()`. `result()` gives the document as a `Doc<T>`, the same
handle a session uses, with the id field filled in. It fails for a document the
subscription's script couldn't process; `exception_message()` says why.

`batch.open_session()` opens a session on the node the worker is connected to. The session
already tracks the batch's documents and included documents, so loading them makes no
request, and changing an item's `Doc` and calling `save_changes` saves it. A batch opens one
session. Its options can't set a database or a request executor, and only single-node
transactions are supported. A session opened with `no_tracking` gets nothing from the batch.
With RavenDB 7.2's `OptimisticConcurrencyMode::WritesAndReads`
(`batch.open_session_with(options)`), `save_changes` also fails if one of the batch's
documents, or a document the session found missing, changed on the server in the meantime.

The session's requests go through a request executor the worker creates for its node. The
handlers of `store.on_request_executor_created` run for that executor too, so request events
registered there (`on_before_request` and the others) also see what batch sessions send.

Use `serde_json::Value` as `T` to receive documents of any shape, such as projections.

`run` returns a `SubscriptionRun` future that completes when the worker stops. The worker runs
in the background whether you await it or not. `worker.close().await` stops the worker,
closes its connection and waits (up to a minute) for the batch being processed;
`close_without_waiting()` doesn't wait. Dropping the worker and its `SubscriptionRun` stops it
too, and closing the store closes all its workers. A worker runs once; open a new one to run
again.

### Worker options

`SubscriptionWorkerOptions::new(name)` takes the subscription's name; a `&str` or `String`
works too. The other options keep the C# client's defaults:

| Option | Default | Meaning |
|---|---|---|
| `strategy` | `OpenIfFree` | what to do when another worker holds the subscription (below) |
| `max_docs_per_batch` | 4096 | the most documents in a batch |
| `time_to_wait_before_connection_retry` | 5 seconds | how long to wait before reconnecting |
| `max_erroneous_period` | 5 minutes | how long the worker keeps retrying before it gives up |
| `ignore_subscriber_errors` | false | acknowledge batches whose processor failed, and go on |
| `close_when_no_docs_left` | false | stop once the subscription has sent every document |
| `with_connection_stream_timeout` | 30 seconds | how long a read waits; at least 15 seconds |
| `send_buffer_size_in_bytes`, `receive_buffer_size_in_bytes` | 32 KiB | socket buffer sizes |

The opening strategies are `OpenIfFree` (fail if the subscription is in use), `TakeOver`
(take it from the worker that holds it), `WaitForFree` (wait until it's free, for a standby
worker) and `Concurrent` (several workers share the subscription's documents; the subscription
must allow it).

```rust
{{#include ../examples/src/subscriptions.rs:options}}
```

### When a worker stops

The worker reconnects on its own after errors it can recover from: the connection dropped,
the node went down or the subscription moved to another node of the cluster. It stops, and
`SubscriptionRun` completes with the error, when it can't go on:

- `Error::SubscriptionInUse`: another worker holds the subscription (with `OpenIfFree`);
- `Error::SubscriptionDoesNotExist`, `Error::SubscriptionInvalidState`,
  `Error::DatabaseDoesNotExist`, `Error::Authorization`;
- `Error::SubscriptionClosed`: the server closed the subscription, for example after
  `drop_connection`, or once every document was sent with `close_when_no_docs_left` (then
  its `no_docs_left` is `true`);
- `Error::SubscriberError`: the batch processor returned an error (or panicked); the
  processor's error is the `source`. With `ignore_subscriber_errors`, the worker acknowledges
  the batch and goes on instead;
- `Error::Aggregate`: the worker kept failing for longer than `max_erroneous_period`; the
  inner errors are the most recent failures.

```rust
{{#include ../examples/src/subscriptions.rs:errors}}
```

### Hooks

Workers take closures for their events. Each registration returns an `EventRegistration`;
call `unregister()` on it to remove the handler.

- `on_after_acknowledgment`: the server confirmed a batch, so its documents won't come again.
  The handler returns a future, which the worker awaits before it goes on;
- `on_subscription_connection_retry`: the worker is about to reconnect after an error;
- `on_unexpected_subscription_error`: an error the worker doesn't recognize (it reconnects);
- `on_established_subscription_connection`: the server accepted the worker's connection;
- `on_closed`: the worker was closed, by `close`, `close_without_waiting` or the store
  closing. It runs once. Dropping a worker without closing it doesn't run it;
- `on_state_changed`: the worker's status changed (below).

```rust
{{#include ../examples/src/subscriptions.rs:hooks}}
```

### Status

`worker.status()` (RavenDB 7.2) tells what the worker is doing: its `state()`, the `error()`
that led there, when it entered the state (`since_utc()`), and since when it has been
failing (`failing_since_utc()`). The states are `NotStarted`, `Connecting`,
`WaitingForDocuments` (connected, with nothing to process), `Processing` (the batch processor
has a batch), `Retrying` (the connection failed and the worker will reconnect), `Faulted`
(it gave up; `SubscriptionRun` completed with the error) and `Stopped` (closed).

A worker that can't reach the server alternates between `Connecting` and `Retrying`, so
`since_utc` moves on each attempt; `failing_since_utc` keeps the time of the first failure
until the worker is connected again, which makes it the value to alert on. A status displays
like the C# client's: `Retrying since 2026-12-11T10:00:00.0000000Z, failing since … because
of SubscriptionClosed: …`.

`on_state_changed` runs a handler with each new status, on the worker's task, so keep it
short:

```rust
{{#include ../examples/src/subscriptions.rs:status}}
```

`Error` can't be cloned, so the error of a `Faulted` status is a copy of the one
`SubscriptionRun` returns: the same variant and message, with a source error reduced to its
text.

## Managing subscriptions

```rust
{{#include ../examples/src/subscriptions.rs:manage}}
```

- `update` changes a subscription found by name (`SubscriptionUpdateOptions::new(name)`) or
  by id (`with_id(id)`): its query, change vector, mentor node, or whether it's disabled.
  With `create_new(true)`, it creates the subscription if it doesn't exist.
- `subscription_state(name)` and `subscriptions(start, take)` return the definition and state:
  the query, the change vector the next batch starts from, the responsible node, the last
  acknowledgment and connection times.
- `disable` and `enable` pause and resume a subscription; its workers are disconnected while
  it's disabled.
- `drop_connection(name)` closes every worker's connection to a subscription, and
  `drop_subscription_worker(&worker)` closes one worker's.
- `delete(name)` deletes the subscription.

### Trying a query

The server can run a subscription query without creating a subscription and return the
documents it would send; the Studio's subscription test uses this. The request body is a
`SubscriptionTryout`: the query, optionally the change vector to start from and how archived
documents are treated. Like the C# client, this client has the type but no command for the
endpoint. A command of your own can send it:

```rust
{{#include ../examples/src/subscriptions.rs:tryout}}
```

## Revisions

With revisions turned on for a collection, a subscription can process changes rather than
documents: each item is a `Revision<T>` with the `previous` and `current` versions of a
document (`previous` is `None` for a new document, `current` for a deleted one). Create the
subscription with `create_for_revisions::<T>()` (or in RQL with
`from Orders (Revisions = true)`) and open the worker with
`subscription_worker_for_revisions::<T>()`:

```rust
{{#include ../examples/src/subscriptions.rs:revisions}}
```

## Connections and security

A worker doesn't use HTTP: it asks the server for its TCP address and keeps one TCP
connection to it. On a secured server, the connection uses TLS with the store's client
certificate, and the server must present the certificate it announced. The worker
compresses the connection with zstd when the server supports it; turn compression off with
the `disable_tcp_compression` convention.

On a [sharded database](sharding.md), the worker connects to an orchestrator node, which
reads from the shards and sends the documents on. The worker, its batches and their sessions
work as on any other database. A subscription that uses something the server doesn't support
with sharding stops its worker with `Error::NotSupportedInSharding`.

Subscriptions work the same way on RavenDB 6.2 and 7.2; the worker's status is new in
7.2.

## Coming from C#

| C# | Rust |
|---|---|
| `store.Subscriptions.CreateAsync<Order>()` | `store.subscriptions().create_for::<Order>(options)` |
| `CreateAsync(new SubscriptionCreationOptions { Query = … })` | `create(SubscriptionCreationOptions::new().query(…))` |
| `CreateAsync<Order>(x => x.Total > 100)` | RQL in `query(…)` (no LINQ) |
| `GetSubscriptionWorker<Order>(name)` | `subscription_worker::<Order>(name)` |
| `GetSubscriptionWorker<Revision<Order>>(name)` | `subscription_worker_for_revisions::<Order>(name)` |
| `worker.Run(batch => …)` | `worker.run(\|batch\| async move { … })` |
| `await worker.DisposeAsync()` | `worker.close().await` |
| `worker.AfterAcknowledgment += …` | `worker.on_after_acknowledgment(…)` |
| `worker.OnDisposed += …` | `worker.on_closed(…)` |
| `worker.Status`, `worker.OnStateChanged += (worker, status) => …` | `worker.status()`, `worker.on_state_changed(\|status\| …)` |
| `GetSubscriptionStateAsync`, `GetSubscriptionsAsync` | `subscription_state`, `subscriptions` |
| `DropConnectionAsync`, `DropSubscriptionWorkerAsync` | `drop_connection`, `drop_subscription_worker` |
