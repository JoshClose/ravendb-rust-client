# Counters

Counters are named 64-bit integers attached to a document: likes, views, stock levels.
Incrementing a counter doesn't change the document, so many clients can count at once
without concurrency conflicts, and each node of a cluster keeps its own share of the value
(the total is their sum).

The document lists its counter names in the `@counters` metadata.

## In the session

`session.counters_for(id)` (or `counters_for_entity(&doc)` for a tracked entity) reads and
changes the counters of one document. `increment` and `delete` wait for the next
`save_changes`, which sends them with the session's other changes in the same batch; the
increments of one document go in one command:

```rust
{{#include ../../examples/src/counters.rs:session}}
```

The session remembers the counter values it has seen: from reads, from `save_changes` (which
returns the new totals) and from counter includes. `get(name)`, `get_many(names)` and
`get_all()` answer from those values when they are enough and send one request otherwise.
The session also knows a counter doesn't exist when it has every counter of the document, or
when the tracked document's `@counters` metadata doesn't list it. A value read before an
`increment` stays as read until `save_changes`.

`get_many` and `get_all` return a map from counter name to `Option<i64>`. As in C#,
`get_all` lists counters the session knows not to exist (asked for in an include but
missing) with `None`.

Rules carried over from C#:

- incrementing a counter of a document deleted in the session fails, and deleting one does
  nothing;
- a counter can't be both incremented and deleted in the same `save_changes`;
- evicting the document, deleting it or clearing the session forgets its counters.

### Including counters

A load can bring counters along, in the same request:
`include_counter(name)`, `include_counters(names)` or `include_all_counters()` (the last
can't be combined with the others). Reading them afterwards needs no request; included
counters the document doesn't have are known not to exist:

```rust
{{#include ../../examples/src/counters.rs:include}}
```

## Operations

Outside a session, operations work on counters directly.

### Incrementing and deleting

`CounterBatchOperation` runs a `CounterBatch`: for each document, a list of
`CounterOperation`s. `increment(name, delta)` creates the counter if needed (a negative
delta decrements it) and `delete(name)` removes it:

```rust
{{#include ../../examples/src/counters.rs:increment}}
```

The batch returns a `CountersDetail` with the counters it changed or read; a batch can mix
`CounterOperation::get(name)` with the changes.

### Reading counters

`GetCountersOperation` reads counters of one document: `single(id, name)`, several with
`new(id, names)`, or all of them with `all(id)`. The result's `counters` list is in the
order you asked for. A counter that doesn't exist is `None`:

```rust
{{#include ../../examples/src/counters.rs:read}}
```

When the names are too long for a URL (more than 1024 characters in total), the client
sends the request as a POST; the result is the same.

### Values per node

With `return_full_results(true)` (or `reply_with_all_nodes_values` on a batch), each
counter also has `counter_values`, the value each node holds, keyed by database id:

```rust
{{#include ../../examples/src/counters.rs:full}}
```

## Coming from C#

| C# | Rust |
|---|---|
| `session.CountersFor(id)` / `CountersFor(entity)` | `session.counters_for(id)` / `counters_for_entity(&doc)` |
| `Increment(name, delta = 1)`, `Delete(name)` | `increment(name, delta)?`, `delete(name)?` |
| `GetAsync(name)` (`long?`) | `get(name).await?` (`Option<i64>`) |
| `GetAsync(names)`, `GetAllAsync()` (`Dictionary<string, long?>`) | `get_many(names).await?`, `get_all().await?` (`HashMap<String, Option<i64>>`) |
| `LoadAsync(id, i => i.IncludeCounter(n))` | `load::<T>(id).include_counter(n)` |
| `session.Advanced.GetCountersFor(entity)` | `session.advanced().counters_for(&doc)?` (names from the metadata) |
| `new CounterBatch { Documents = … }` | `CounterBatch::new(documents)` |
| `new CounterOperation { Type = Increment, CounterName = n, Delta = d }` | `CounterOperation::increment(n, d)` |
| `new GetCountersOperation(docId, counters, returnFullResults)` | `GetCountersOperation::new(doc_id, counters).return_full_results(true)` |
| `CountersDetail.Counters` (with `null` for missing counters) | `CountersDetail::counters`, a `Vec<Option<CounterDetail>>` |
