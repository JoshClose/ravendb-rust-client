# Compare exchange

Compare exchange entries are key/value pairs stored by the cluster rather than by one
database's documents. Every change goes through the cluster's consensus, so all nodes agree
on the value. Each entry has an *index* that changes on every write, and a write succeeds
only if you pass the index the entry has now. That makes entries a good fit for
uniqueness rules (one account per email address), locks and other small pieces of shared
state.

Values are any type serde can write and read. Keys are case-insensitive strings up to 512
bytes.

> **Phase 4 status.** The compare exchange operations below work. Cluster-wide
> transactions in the session, which read and write entries together with documents (and
> atomic guards), arrive with the session.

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

## Coming from C#

| C# | Rust |
|---|---|
| `CompareExchangeValue<T>` | `CompareExchangeValue<T>`; `value` is an `Option<T>` (C#'s `default(T)` is `None`) |
| `CompareExchangeResult<T>` | `CompareExchangeResult<T>` |
| `new PutCompareExchangeValueOperation<T>(key, value, index, metadata)` | `PutCompareExchangeValueOperation::new(key, value, index).metadata(map)` |
| `new GetCompareExchangeValuesOperation<T>(startWith, start, pageSize)` | `GetCompareExchangeValuesOperation::<T>::starts_with(prefix).start(n).page_size(n)` |
| `IMetadataDictionary` | `serde_json::Map<String, Value>` |
| `Dictionary<string, CompareExchangeValue<T>>` (case-insensitive keys) | `HashMap<String, CompareExchangeValue<T>>` keyed as the server sent them |
