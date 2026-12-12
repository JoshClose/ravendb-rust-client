# Changes API

The Changes API pushes notifications from the server as soon as something changes: a
document is saved or deleted, an index is added or finishes a batch, a counter or time
series is updated, or a long-running operation makes progress. The client keeps one
WebSocket per database open, and each subscription is a
[`Stream`](https://docs.rs/futures/latest/futures/stream/trait.Stream.html).

## Subscribing

`store.changes(database)` returns the store's `DatabaseChanges` for a database (`None` for
the default one). The store creates it on first use, shares it afterwards, and closes it when
the store closes. Each `for_*` method returns a `ChangesSubscription`, a stream of
`Result<change>`:

```rust
{{#include ../../examples/src/changes.rs:single_document}}
```

The connection opens with the first subscription. Use `ensure_subscribed_now()` to wait
until the server confirms a subscription; changes made before the confirmation are not
reported. `changes.ensure_connected_now()` waits for the connection only.

Read the streams with `StreamExt` from the `futures` or `futures-util` crate:

```rust
{{#include ../../examples/src/changes.rs:collection}}
```

## What you can watch

| Method | Changes | Item |
|---|---|---|
| `for_document(id)` | one document | `DocumentChange` |
| `for_all_documents()` | every document | `DocumentChange` |
| `for_documents_starting_with(prefix)` | documents whose id starts with `prefix` | `DocumentChange` |
| `for_documents_in_collection(name)` | documents of a collection | `DocumentChange` |
| `for_documents_in_collection_of::<T>()` | the collection the conventions give `T` | `DocumentChange` |
| `for_index(name)`, `for_all_indexes()` | one index, or every index | `IndexChange` |
| `for_counter(name)`, `for_all_counters()` | counters with that name in any document, or every counter | `CounterChange` |
| `for_counter_of_document(id, name)`, `for_counters_of_document(id)` | counters of one document | `CounterChange` |
| `for_time_series(name)`, `for_all_time_series()` | time series with that name, or every time series | `TimeSeriesChange` |
| `for_time_series_of_document(id, name)`, `for_all_time_series_of_document(id)` | time series of one document | `TimeSeriesChange` |

Ids, prefixes and names are compared case-insensitively, as the server compares them. Each
change says what happened in `change_type` (`DocumentChangeTypes::Put`,
`IndexChangeTypes::BatchCompleted`, `CounterChangeTypes::Increment`, and so on). A type that
this version of the client doesn't know arrives as `Unknown(name)`.

```rust
{{#include ../../examples/src/changes.rs:counters}}
```

## Subscriptions and the connection

- Subscriptions for the same thing share one server-side subscription. The client asks the
  server for the changes when the first subscription is created, and tells it to stop when
  the last one is dropped. To unsubscribe, drop the stream.
- Changes are buffered until you read them. Read each stream, or drop it, so the buffer
  doesn't grow without limit.
- When the connection drops, the client reconnects with a back-off: 2 seconds, then 4, 8 and
  so on, up to a minute. After it reconnects it subscribes again to everything that is still
  subscribed. Changes made while it was disconnected are not replayed.
- `on_connection_status_changed(handler)` runs `handler(true)` each time the WebSocket
  connects and `handler(false)` when it drops. `on_error(handler)` runs for each error the
  connection reports. Both return an `EventRegistration`; call `unregister()` on it to remove
  the handler.
- Streams yield `Err` items for errors and keep going. The errors are:
  - an error notification from the server, mapped to an `Error` variant like HTTP errors;
  - `Error::ChangeProcessing` for a notification the client couldn't read;
  - an error the connection can't recover from, such as `Error::DatabaseDoesNotExist`
    when the database was deleted. In that case the stream ends after the error.
- `changes.close().await` ends every stream and closes the WebSocket. After a close, or after
  an error the connection can't recover from, `store.changes(...)` returns a new instance.

This sample keeps a subscription in a background task until the store closes:

```rust
{{#include ../../examples/src/changes.rs:background}}
```

## Node-specific changes and operations

`store.changes_for_node(database, node_tag)` connects to one node of the database group and
never fails over to another. Its `SingleNodeDatabaseChanges` has everything above (it derefs
to `DatabaseChanges`), plus the status of the operations that run on that node:
`for_operation_id(id)` and `for_all_operations()`, with `OperationStatusChange` items.

```rust
{{#include ../../examples/src/changes.rs:operations}}
```

`OperationHandle::wait_for_completion` uses the same connection. It subscribes to the
operation on the node that runs it, reads the operation's state once (the operation may
already have finished), and then waits for notifications. After a reconnect it reads the
state again. It polls the state every second instead in these cases:

- the store's `operation_status_fetch_mode` convention is `OperationStatusFetchMode::Polling`;
- the WebSocket can't connect within 15 seconds;
- the request executor wasn't created by a `DocumentStore`;
- the operation is server-wide (as in C#).

Choose polling where WebSockets are blocked, for example by a proxy that doesn't forward
them:

```rust
{{#include ../../examples/src/changes.rs:polling}}
```

## Secured servers

The WebSocket uses the store's client certificate and trusted CAs, the same as every other
request (see [Security and certificates](security.md)). Nothing else needs to be set up.

## Coming from C#

| C# | Rust |
|---|---|
| `store.Changes(database)` | `store.changes(Some(database))` |
| `store.Changes(database, nodeTag)` | `store.changes_for_node(Some(database), node_tag)` |
| `IObservable<T>.Subscribe(observer)` | read the `ChangesSubscription<T>` stream |
| `subscription.Dispose()` | drop the stream |
| `Subscribe(change => …)` with an `OnError` | `Err` items in the stream |
| `ForDocumentsStartingWith` | `for_documents_starting_with` |
| `ForDocumentsInCollection<T>()` | `for_documents_in_collection_of::<T>()` |
| `ForTimeSeriesOfDocument(id)` | `for_all_time_series_of_document(id)` |
| `changes.Dispose()` | `changes.close().await` |
| `ConnectionStatusChanged`, `OnError` | `on_connection_status_changed`, `on_error` |
| `OperationStatusFetchMode` | the `operation_status_fetch_mode` convention |

C# raises error notifications from the server as a plain `Exception`. Rust maps them by their
.NET type name to the matching `Error` variant. Aggressive caching, which also uses the
Changes API to invalidate its cache, comes with the session.
