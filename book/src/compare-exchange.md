# Compare exchange

Compare exchange entries are key/value pairs stored by the cluster rather than by one
database's documents. Every change goes through the cluster's consensus, so all nodes agree
on the value. Each entry has an *index* that changes on every write, and a write succeeds
only if you pass the index the entry has now. That makes entries a good fit for
uniqueness rules (one account per email address), locks and other small pieces of shared
state.

Values are any type serde can write and read. Keys are case-insensitive strings up to 512
bytes.

The operations below read and write one entry at a time. A
[cluster-wide session](#cluster-wide-transactions-in-the-session) reads and writes entries
together with documents, in one transaction.

## Creating and reading entries

`PutCompareExchangeValueOperation` writes an entry. With index `0` it only creates: if the
key exists, the put fails and the result holds the current value.
`GetCompareExchangeValueOperation` reads one entry, or `None` if there is no such key:

```rust
{{#include ../examples/src/compare_exchange.rs:reserve}}
```

A failed put isn't an error: check `successful`. The result also has the entry's `index`
and `value` after the operation.

## Updating with a concurrency check

To change an entry, read it and pass its index back. If someone wrote the entry in
between, the index no longer matches and the put fails:

```rust
{{#include ../examples/src/compare_exchange.rs:update}}
```

## Listing and deleting

`GetCompareExchangeValuesOperation` reads several entries in one request, by key
(`new(keys)`) or by key prefix with paging (`starts_with(prefix)`, then `start` and
`page_size`). The result maps each key to its entry. When you ask for keys that don't
exist, they come back with index `-1` and no value.

`DeleteCompareExchangeValueOperation` deletes an entry, again only if the index matches:

```rust
{{#include ../examples/src/compare_exchange.rs:list_delete}}
```

## Metadata and expiration

An entry can carry metadata, a JSON object. The server deletes an entry once the time in
its `@expires` metadata has passed (a string in RavenDB's date format). The client rejects
an `@expires` that is `null` or not a string before sending:

```rust
{{#include ../examples/src/compare_exchange.rs:metadata}}
```

Read entries have the metadata in `metadata`.

## Cluster-wide transactions in the session

A session opened with `TransactionMode::ClusterWide` saves through the cluster: its
documents and the compare exchange entries it touches are written in one transaction that
succeeds or fails as a whole. `session.advanced().cluster_transaction()` creates, reads and
deletes entries in it:

```rust
{{#include ../examples/src/compare_exchange.rs:session}}
```

`create_compare_exchange_value` creates the entry with index `0`, so the transaction fails
with `Error::ClusterTransactionConcurrency` if the key exists. Its `concurrency_violations`
say which keys (and documents) failed their checks.

Entries read through the session are tracked like documents. Reading a key again returns
the same `CompareExchangeSessionValue` handle without a request, and `save_changes` stores
the entries whose value or metadata changed, checking the index the session read. Delete an
entry with `delete_compare_exchange_value(key, index)` or
`delete_tracked_compare_exchange_value(&value)`:

```rust
{{#include ../examples/src/compare_exchange.rs:session_change}}
```

The handle works like a document's `Doc<T>`: borrow the value (an `Option<T>`, since an
entry can hold `null`) with `with`, `modify`, `read` or `write`, and the metadata with
`metadata` and `modify_metadata`. Don't hold a `read()` or `write()` guard across an
`.await`: `save_changes` fails with `Error::EntityLocked` instead of waiting for it.

A load can include the entries whose keys are in the document; reading them afterwards needs
no request:

```rust
{{#include ../examples/src/compare_exchange.rs:session_include}}
```

`get_compare_exchange_values(keys)` reads several keys in one request (only the ones the
session doesn't track), and `get_compare_exchange_values_starting_with(prefix)` reads by
prefix, with `start` and `page_size`. `cluster_transaction().lazily()` defers single and
multi-key reads to the session's next batch of lazy operations.

### Atomic guards

In a cluster-wide session, each document the session writes has an *atomic guard*: a
compare exchange entry named `rvn-atomic/<document id>` that the server checks and updates
with the document, and deletes with it. Two cluster-wide sessions that change the same document can't both
succeed: the second fails with `Error::ClusterTransactionConcurrency`. The session doesn't
let you read or write atomic guards (it fails with `Error::InvalidOperation`); the
compare exchange operations can.

When a load finds a document's atomic guard but not the document (it was deleted outside a
cluster-wide transaction), the session remembers the guard, and a new document stored with
that id is checked against it.

`SessionOptions::disable_atomic_document_writes_in_cluster_wide_transaction(true)` turns
the guards off for a session; documents are then written without that check.

## Coming from C#

| C# | Rust |
|---|---|
| `CompareExchangeValue<T>` | `CompareExchangeValue<T>`; `value` is an `Option<T>` (C#'s `default(T)` is `None`) |
| `CompareExchangeResult<T>` | `CompareExchangeResult<T>` |
| `new PutCompareExchangeValueOperation<T>(key, value, index, metadata)` | `PutCompareExchangeValueOperation::new(key, value, index).metadata(map)` |
| `new GetCompareExchangeValuesOperation<T>(startWith, start, pageSize)` | `GetCompareExchangeValuesOperation::<T>::starts_with(prefix).start(n).page_size(n)` |
| `IMetadataDictionary` | `serde_json::Map<String, Value>` |
| `Dictionary<string, CompareExchangeValue<T>>` (case-insensitive keys) | `HashMap<String, CompareExchangeValue<T>>` keyed as the server sent them |
| `session.Advanced.ClusterTransaction` | `session.advanced().cluster_transaction()`; each call fails if the session isn't cluster-wide |
| `CompareExchangeValue<T>` from the session | `CompareExchangeSessionValue<T>`, a shared handle (`with`, `modify`, `metadata`, `modify_metadata`) |
| `GetCompareExchangeValueAsync<T>(key)` | `get_compare_exchange_value::<T>(key).await` |
| `GetCompareExchangeValuesAsync<T>(keys)` | `get_compare_exchange_values::<T, _, _>(keys).await`, keyed by the keys you passed |
| `GetCompareExchangeValuesAsync<T>(startsWith, start, pageSize)` | `get_compare_exchange_values_starting_with::<T>(prefix).start(n).page_size(n).await` |
| `DeleteCompareExchangeValue(item)` | `delete_tracked_compare_exchange_value(&value)` |
| `ClusterTransaction.Lazily.GetCompareExchangeValue(s)Async` | `cluster_transaction().lazily().get_compare_exchange_value(s)`, with `_with` for `onEval` |
