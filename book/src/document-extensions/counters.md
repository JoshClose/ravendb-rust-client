# Counters

Counters are named 64-bit integers attached to a document: likes, views, stock levels.
Incrementing a counter doesn't change the document, so many clients can count at once
without concurrency conflicts, and each node of a cluster keeps its own share of the value
(the total is their sum).

The document lists its counter names in the `@counters` metadata.

> **Phase 4 status.** The counter operations below work. `session.counters_for(id)`
> arrives with the session.

## Incrementing and deleting

`CounterBatchOperation` runs a `CounterBatch`: for each document, a list of
`CounterOperation`s. `increment(name, delta)` creates the counter if needed (a negative
delta decrements it) and `delete(name)` removes it:

```rust
{{#include ../../examples/src/counters.rs:increment}}
```

The batch returns a `CountersDetail` with the counters it changed or read; a batch can mix
`CounterOperation::get(name)` with the changes.

## Reading counters

`GetCountersOperation` reads counters of one document: `single(id, name)`, several with
`new(id, names)`, or all of them with `all(id)`. The result's `counters` list is in the
order you asked for. A counter that doesn't exist is `None`:

```rust
{{#include ../../examples/src/counters.rs:read}}
```

When the names are too long for a URL (more than 1024 characters in total), the client
sends the request as a POST; the result is the same.

## Values per node

With `return_full_results(true)` (or `reply_with_all_nodes_values` on a batch), each
counter also has `counter_values`, the value each node holds, keyed by database id:

```rust
{{#include ../../examples/src/counters.rs:full}}
```

## Coming from C#

| C# | Rust |
|---|---|
| `new CounterBatch { Documents = … }` | `CounterBatch::new(documents)` |
| `new CounterOperation { Type = Increment, CounterName = n, Delta = d }` | `CounterOperation::increment(n, d)` |
| `new GetCountersOperation(docId, counters, returnFullResults)` | `GetCountersOperation::new(doc_id, counters).return_full_results(true)` |
| `CountersDetail.Counters` (with `null` for missing counters) | `CountersDetail::counters`, a `Vec<Option<CounterDetail>>` |
