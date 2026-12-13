# Session

A session is a unit of work against one database. It loads documents into entities and
tracks them, records the entities you store and delete, and writes every change in one
transactional batch when you call `save_changes`. Open one per unit of work (a web request,
a message, a job) and drop it when the work is done; sessions are cheap.

```rust
{{#include ../../examples/src/session.rs:first_steps}}
```

`store.open_session()` uses the store's default database. `open_session_with(options)`
takes [`SessionOptions`](#session-options): another database, no tracking, no caching, a
change-tracking mode.

## Document types

The session stores types that implement `Document`. Derive it next to serde's traits:

```rust
{{#include ../../examples/src/session.rs:model}}
```

The derive finds the *identity field*: the field named `id` (a `String` or an
`Option<String>`), or the one marked `#[ravendb(id)]`. The session writes the document id
into it when it stores or loads the entity, and leaves it out of the stored JSON (the id
lives in the document's metadata). It reads serde's `rename` and `rename_all`, so the
field is stripped under its serialized name (`Id` above). Mark the field `#[serde(default)]`
so documents deserialize without it. A type without an identity field works too: its
handle knows the id.

The collection comes from the conventions: the type name, pluralized (`Order` →
`Orders`, `Company` → `Companies`), as in C#. Attributes change the defaults:

```rust
{{#include ../../examples/src/session.rs:attributes}}
```

| Attribute | Effect |
|---|---|
| `#[ravendb(collection = "…")]` | The collection, instead of the conventions' name |
| `#[ravendb(id)]` on a field | The identity field, instead of `id` |
| `#[ravendb(no_identity)]` | No identity field, even if there is an `id` field |
| `#[ravendb(type_name = "…")]` | The type name stored in the metadata |
| `#[ravendb(preserve_unknown_fields = false)]` | Drop fields the type doesn't know on save |

The session stores the Rust type name in the `Raven-Rust-Type` metadata key, where C#
stores `Raven-Clr-Type` (to write the C# key instead, see
[Sharing documents with .NET](conventions.md#sharing-documents-with-net)).
`serde_json::Value` implements `Document` too, for documents without a type; it has no
collection.

Fields a document has and the type doesn't (written by another client or an older version
of your code) are kept: the session remembers them when it loads the document and writes
them back on save. Turn this off per type with the attribute above, or for the store with
the `preserve_document_properties_not_found_on_model` convention.

## Ids

`store(entity)` gives the entity an id before it returns:

- If the identity field is set, that's the id.
- Otherwise the conventions generate one. By default that's the store's HiLo generator:
  `orders/1-A`, `orders/2-A`, … (the suffix is the server's node tag). It reserves ranges
  of ids from the server, so most calls need no request.

`store_with_id(entity, id)` uses the id you give. Some ids are completed by the server
when the session saves:

| Id | Becomes |
|---|---|
| `orders/` | `orders/0000000000000000001-A` (the server's etag-based id) |
| `orders|` | `orders/1`, `orders/2`, … (the database's identity for `orders`) |
| empty | a GUID |

Until `save_changes`, such an entity has no id (`doc.id()` is `None`); afterwards the
handle and the identity field have the final one.

## Loading

`load::<T>(id)` returns `Option<Doc<T>>`: `None` when there is no such document. It's a
builder: add `include` paths to fetch related documents in the same request, then `.await`
it.

```rust
{{#include ../../examples/src/session.rs:load}}
```

The session keeps every entity it loaded, by id (case-insensitive). Loading the same id
again returns the same handle without a request, and an id the session knows is missing
(it got a 404, or you deleted it) returns `None` without a request. Loading an id the
session tracks as another type fails with `Error::TypeMismatch`.

Include paths name fields that hold ids: `Company`, `Lines[].Product`, or with a prefix
for fields holding only the number, `Supplier(suppliers/)`. Included documents wait in the
session until you load them.

```rust
{{#include ../../examples/src/session.rs:load_many}}
```

`load_many` returns a map from each requested id to its entity (`None` for missing ones).
`load_starting_with` (in `advanced()`) loads by id prefix, with `matches`, `exclude`,
`start`, `page_size` (25 by default) and `start_after`.

Two advanced loads avoid transferring documents you already have:

- `advanced().exists(id)` asks the server whether a document exists without loading it.
- `advanced().conditional_load::<T>(id, change_vector)` loads the document only if its
  change vector differs from the one you have (the server answers *304 Not Modified*
  otherwise). Its result has the entity (`None` if unchanged or missing) and the current
  change vector.

## Working with entities

A loaded or stored entity lives inside the session, behind a `Doc<T>` handle. Handles are
cheap to clone and can be sent to other tasks; every clone points at the same entity, so a
change made through one is seen through all of them and by the session.

```rust
{{#include ../../examples/src/session.rs:handles}}
```

- `with(|e| …)` and `modify(|e| …)` borrow the entity for one closure. Prefer them.
- `read()` and `write()` return guards (`DocRef`, `DocMut`), for code that spans several
  statements. Keep them in a block that ends before the next `.await`.
- `get()` returns a clone of the entity; `try_into_inner()` takes it out of a handle that
  has no other clones and isn't tracked (in a no-tracking session, for example).

Two rules follow from the handles being locks:

**Never hold a guard across `.await`.** The session reads entities when it saves, and it
never waits for one: an entity that is borrowed when `save_changes` (or `what_changed`)
runs makes the call fail with `Error::EntityLocked`. Clippy's default `await_holding_lock`
lint rejects this code, because the guard types are the standard library's:

```rust
{{#include ../../examples/src/session.rs:guard_across_await}}
```

Copy out what the next request needs (`let id = order.read().company.clone();`) and drop
the guard first.

**Don't borrow one entity twice on one thread.** Loading an id twice returns two clones of
one handle. A write guard on one and a read on the other wait for each other forever:

```rust
{{#include ../../examples/src/session.rs:self_deadlock}}
```

Within a closure passed to `modify`, use the closure's argument rather than another handle.

## Change tracking

`save_changes` writes the entities that changed since they were loaded or last saved, the
entities stored since then, and the deletions. You don't tell the session what you changed;
it finds out:

```rust
{{#include ../../examples/src/session.rs:what_changed}}
```

`advanced()` has `has_changes()`, `has_changed(&doc)`, `what_changed()` (by id) and
`what_changed_for(&doc)`. Each change says what happened (`FieldChanged`, `NewField`,
`RemovedField`, `ArrayValueAdded`, `DocumentDeleted`, …), where, and the old and new values.

How the session finds changed entities is the `ChangeTracking` setting:

- **Dirty flags** (the default). `write()` and `modify()` flag the entity; only flagged
  entities are serialized and compared with their documents. Untouched entities cost
  nothing at save time.
- **Full diff.** Every tracked entity is serialized and compared on every `save_changes`,
  as the C# client does. Use it if you need C#'s behavior exactly: for example, a document
  missing fields of your type is rewritten with those fields after a load even if you
  changed nothing.

```rust
{{#include ../../examples/src/session.rs:full_diff}}
```

Set it for every session with `DocumentConventions::builder().change_tracking(…)`. Either
way, a flagged entity whose JSON didn't change isn't written, and numbers compare by value
(`1` and `1.0` are equal), so documents written by other clients don't look changed.

Other ways to control what gets saved, all in `advanced()`:

- `ignore_changes_for(&doc)`: `save_changes` never writes this entity.
- `evict(&doc)`: the session forgets the entity. The handle keeps working as a plain
  value; loading the id again sends a request.
- `clear()`: forget everything (entities, includes, deletions, deferred commands).
- `refresh(&doc)`: reload the entity from the server, in place, discarding unsaved changes.
- `metadata_for(&doc)`: the document's `@metadata`; changes to it are saved (see
  [Document metadata](metadata.md)).
  `change_vector_for`, `last_modified_for`, `counters_for` (the names of its counters, as
  of the last load or save) and `get_document_id` read single values.

## Deleting

```rust
{{#include ../../examples/src/session.rs:delete}}
```

`delete(&doc)` deletes a tracked entity; `delete_by_id(id)` deletes by id whether or not
the session loaded the document. Both take effect on `save_changes`, and afterwards
loading the id returns `None` without a request. `delete_by_id_with_change_vector`
deletes only if the document still has that change vector.

## Saving and concurrency

`save_changes` sends one batch, and the server applies it in one transaction. If nothing
changed, it sends nothing. If it fails (a concurrency conflict, a network error), the
session keeps its changes, so you can retry.

By default the last write wins. With optimistic concurrency the session sends each
document's change vector, and the batch fails with `Error::Concurrency` if someone else
changed one of the documents since the session loaded it (or, for a new entity, if the
document already exists):

```rust
{{#include ../../examples/src/session.rs:concurrency}}
```

The mode comes from `SessionOptions::optimistic_concurrency_mode`, else from the
`optimistic_concurrency_mode` convention; `advanced().set_optimistic_concurrency_mode(mode)`
changes it for an open session. `OptimisticConcurrencyMode::Writes` checks the documents
the session writes or deletes. `WritesAndReads` also checks every document the session
read: loaded, included or found missing (a missing one must still be missing), even if it
doesn't write it. Evicting a document stops its check, and refreshing it checks the new
change vector. Neither mode works with `no_tracking(true)` or cluster-wide transactions:
opening such a session fails. The deprecated `set_use_optimistic_concurrency(true)` means
`Writes`; it fails once the mode was set by the options or the setter. Without a mode,
`store_with_change_vector(entity, id, Some(cv))` and `delete_by_id_with_change_vector`
still check that one document.

`advanced().register_for_concurrency_check(id, Some(cv))` makes the next successful
`save_changes` check one more document, in any mode, whether or not the session loaded or
writes it. An empty change vector means "must not exist", and `None` turns off the check of
an id, including the one `WritesAndReads` makes for a document it read. The checks go to
the server in the same batch, so a session with only a registration still sends one
request:

```rust
{{#include ../../examples/src/session.rs:reads}}
```

`advanced().defer(command)` adds a raw batch command (a `PatchCommandData`, for example)
to the next `save_changes`. A deferred patch of a tracked document updates the entity with
the patched document after the save.

A deferred command can also be a type of your own that implements `CommandData` and writes
the JSON the server's batch endpoint expects. When `save_changes` builds its batch, the
session calls each deferred command's `on_before_save_changes` with the session, read-only.
The command may look at the session and change itself before it is written. This is how
`PatchCommandData` asks for the patched document only when the session has the document
loaded, and how a deferred `DeleteCommandData` raises `on_before_delete`. The default
implementation does nothing:

```rust
{{#include ../../examples/src/session.rs:custom_command}}
```

If `on_before_save_changes` returns an error, `save_changes` fails with it before anything
is sent, and the session keeps its changes and its deferred commands.

## Events

Handlers registered on the store run in every session opened afterwards; the same methods
on `advanced()` register handlers for one session. Each registration returns an
`EventRegistration`; call `unregister()` on it to remove the handler.

```rust
{{#include ../../examples/src/session.rs:events}}
```

| Event | Runs |
|---|---|
| `on_before_store` | before `save_changes` writes an entity; may change it and its metadata |
| `on_after_save_changes` | for each document `save_changes` wrote |
| `on_before_delete` | before `save_changes` deletes a document |
| `on_before_query` | before a query is built and sent; may change the query's settings |
| `on_before_conversion_to_document` / `on_after_conversion_to_document` | around serializing an entity |
| `on_before_conversion_to_entity` / `on_after_conversion_to_entity` | around deserializing a document |
| `on_session_created` (store only) | when a session opens, before `open_session` returns it |
| `on_session_disposing` | when a session is dropped |

Handlers get the entity type-erased: `event.entity::<Order>()` and
`event.entity_mut::<Order>()` return `Some` for orders. Handlers run while the session
borrows the entity, so they must not use its handle.

### Before a query

An `on_before_query` handler gets the session, read-only (`event.session()`), and the
query's settings (`event.query_customization()`), the same ones `customize` changes on a
single query: `wait_for_non_stale_results`, `no_caching`, `no_tracking`, `projection`,
`random_ordering`, and the `before_query_executed`, `after_query_executed` and
`after_stream_executed` callbacks. What the handler changes applies to the query that is
sent:

```rust
{{#include ../../examples/src/session.rs:before_query}}
```

The handler runs once for each query that is awaited (including `first`, `single`, `any`
and `count`), queued with `lazily` or `count_lazily`, or streamed with `stream`, for
document queries and raw queries alike. It doesn't run for `stream_into`, for aggregation
and suggestion queries, or for `index_query()`, which only builds the query. The C# client
draws the same line.

Three things to keep in mind:

- A `before_query_executed` callback added by a handler runs after the query's own, and
  may rewrite the `IndexQuery` (its RQL text and parameters) before it is sent. The
  customization has no `where_…` methods.
- A stream can't wait for non-stale results, and a lazy query can't run
  `after_query_executed` callbacks. A handler that asks for either makes those queries
  fail, exactly as if the query had asked.
- `advanced().stream_query(index_query)` and `stream_raw_query(rql)` have no query builder.
  For them the handler customizes a raw query with the same RQL, and its changes are
  applied to the `IndexQuery` that is streamed.

## Session options

```rust
{{#include ../../examples/src/session.rs:options}}
```

- `no_tracking(true)`: loads return fresh, untracked entities every time (no identity
  map, no includes). `store` fails, and so does `save_changes` if there is anything to
  write. For read-only work.
- `no_caching(true)`: the session's requests bypass the HTTP cache.
- `database(name)`: a database other than the store's default.
- `change_tracking(mode)`: see [Change tracking](#change-tracking).
- `advanced().set_max_number_of_requests_per_session(n)`: a session fails with
  `Error::InvalidOperation` once it has sent this many requests (30 by default, from the
  conventions), as an early warning against chatty code.
- `advanced().wait_for_indexes_after_save_changes(…)` and
  `wait_for_replication_after_save_changes(…)`: each `save_changes` waits until the indexes
  processed the batch, or until it reached other nodes.

## Includes

A load can bring related data along in the same request, so reading it afterwards needs no
request. Chain the includes on the load:

```rust
{{#include ../../examples/src/session.rs:includes}}
```

- `include(path)`: documents whose ids the loaded document holds at `path` (`Company`,
  `Lines[].Product`).
- `include_counter(name)`, `include_counters(names)`, `include_all_counters()`: counters (see
  [Counters](../document-extensions/counters.md)).
- `include_time_series(name)`, `include_time_series_range(name, from, to)`,
  `include_time_series_by_time(name, TimeSeriesRangeType::Last, time)`,
  `include_time_series_by_count(…)`, `include_all_time_series(…)`: time-series entries.
- `include_compare_exchange_value(path)`: compare-exchange values whose keys the document
  holds at `path`.
- `include_revisions(path)`, `include_revisions_before(date)`: revisions.

The same includes can be built separately with
`ravendb_client::documents::session::IncludeBuilder` and passed with
`with_includes(builder)`. Invalid combinations (all counters and named counters, for one)
fail the load with `Error::InvalidOperation`.

## Lazy operations

A lazy load doesn't run when it is created. The session queues it, and the first time a
queued value is asked for, every queued operation is sent in one multi-get request:

```rust
{{#include ../../examples/src/session.rs:lazy}}
```

`advanced().lazily()` has `load`, `load_many`, `include(path).load(…)`,
`load_starting_with(prefix)…lazily()` and `conditional_load(id, change_vector)`; the
`load_with`/`load_many_with` variants take a callback that runs with the result when the
operations execute. `Lazy::value(&mut session)` takes the session that created the value,
because the `Lazy` can't borrow it while you keep using the session.
`advanced().eagerly().execute_all_pending_lazy_operations()` runs the queue now and returns
the server and client durations. Documents the session already has are returned without a
request, and the multi-get uses the HTTP cache: responses that haven't changed come back as
`304`, and with aggressive caching a fully cached multi-get sends nothing.

## Patching from the session

Patches change documents on the server without loading them. They are sent with the next
`save_changes`. The patches of a document are merged, into one JSON patch command and one
JavaScript patch command at most:

```rust
{{#include ../../examples/src/session.rs:patch}}
```

Paths are JavaScript property paths (`Address.City`, `Lines[0].Quantity`) and values are
anything `Serialize`. `patch_array` and `add_or_patch_array` take a closure over a
`JavaScriptArray` (`push`, `push_many`, `remove_at`, `remove_all(param, condition)`), and
`patch_dictionary` one over a `JavaScriptDictionary` (`add`, `remove`). The `_entity`
variants take a tracked handle instead of an id. `add_or_patch` and `add_or_increment`
create the document from the given entity when it doesn't exist.

Since RavenDB 7.2 the session sends a JSON Patch (RFC 6902) command when one can express
the change, and a JavaScript patch otherwise. The conventions'
[`session_patch_behavior`](conventions.md) controls this, and JSON Patch is the default.
A JSON patch is used for:

- setting a value that serializes to null, a boolean, a number or a string, at a path made
  of property names and array indexes;
- `push`, `push_many` and `remove_at` on an array;
- `add` and `remove` on a map whose keys aren't blank.

Everything else is a JavaScript patch: object or array values, other paths, `remove_all`,
`increment`, and the `add_or_*` methods. Once a document has a JavaScript patch waiting for
`save_changes`, its later patches are JavaScript too. A JavaScript patch writes a map key as
a quoted string (`this.Scores["Wins"]`), so any key works.

## Document extensions and compare exchange

The session also reaches a document's extensions and, in a cluster-wide session, compare
exchange entries. Changes made through them wait for `save_changes` and go in the same batch
as the documents:

| Call | What | Page |
|---|---|---|
| `session.advanced().attachments()` | store, read, rename, move, copy and delete attachments | [Attachments](../document-extensions/attachments.md#in-the-session) |
| `session.counters_for(id)`, `counters_for_entity(&doc)` | increment, delete and read counters | [Counters](../document-extensions/counters.md#in-the-session) |
| `session.time_series_for(id, name)` and its typed and incremental variants | append, delete, increment and read time-series entries | [Time series](../document-extensions/time-series.md#in-the-session) |
| `session.advanced().revisions()` | read revisions, force a revision on the next save | [Revisions](../document-extensions/revisions.md#in-the-session) |
| `session.advanced().cluster_transaction()` | create, read and delete compare exchange values (cluster-wide sessions only) | [Compare exchange](../compare-exchange.md#cluster-wide-transactions-in-the-session) |

## Aggressive caching

With aggressive caching, a response in the HTTP cache is used without asking the server
while it is younger than a duration. By default the store listens to the database's changes
and stops serving responses for documents and indexes that changed; responses cached before
it started listening are checked with the server once:

```rust
{{#include ../../examples/src/session.rs:aggressive_caching}}
```

- `store.aggressively_cache_for(duration)` and `store.aggressively_cache()` (the conventions'
  duration, a day by default) return a scope; `.mode(AggressiveCacheMode::DoNotTrackChanges)`
  skips the change tracking, `.for_database(name)` picks another database.
- `scope.run(future)` applies it to the requests that future makes, and to nothing else.
  Tasks spawned inside it don't inherit it.
- `scope.await` returns a guard that applies it to every request of the store's executor
  until it is dropped.
- `store.disable_aggressive_caching()` turns it off, for example for one load inside a
  cached scope.

## Tracked entities and external state

```rust
{{#include ../../examples/src/session.rs:tracked_entities}}
```

`advanced().tracked_entities()` lists the documents the session tracks and the ids it knows
are deleted or missing. `advanced().external_state()` is a map for your own values (for
event handlers or extensions); the session never reads it.
