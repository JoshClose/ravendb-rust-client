# Bulk insert

Bulk insert loads large amounts of data much faster than sessions. Instead of one request
per `save_changes`, it streams every document, counter, time-series entry and attachment
to the server in a single long HTTP request, and the server stores them in large
transactions as they arrive.

Use it for imports, migrations and seeding test data. It only writes: there is no change
tracking, no loading, no session events and no optimistic concurrency.

## Inserting documents

`store.bulk_insert()` opens a bulk insert into the store's default database. Store
entities with `store`, then call `finish`:

```rust
{{#include ../../examples/src/bulk_insert.rs:basic}}
```

- `store(&entity)` uses the id in the entity's identity field, or generates one from the
  conventions (HiLo by default), and returns it. The entity itself isn't changed.
- `@collection` and the Rust type name are added to the metadata, as a session would.
- The request starts with the first store; `operation_id()` returns the server operation's
  id from then on.
- `finish` sends the end of the stream and waits until the server has stored everything.
  Errors the server ran into are reported here at the latest, so always call it.

Dropping a bulk insert without calling `finish` finishes it in the background as a best
effort, and its errors are lost.

## Ids and metadata

`store_with_id` takes the id, `store_with_metadata` extra metadata (with `@id` in it, it is
also the id), and `store_with_id_and_metadata` both:

```rust
{{#include ../../examples/src/bulk_insert.rs:ids_and_metadata}}
```

Ids can't be empty or end with `|`: server-generated ids aren't supported in bulk inserts.
Values without a collection, such as `serde_json::Value`, need an id.

## Options

`store.bulk_insert_with(database, options)` picks the database (`None` for the default one)
and takes `BulkInsertOptions`:

```rust
{{#include ../../examples/src/bulk_insert.rs:options}}
```

| Option | Default | |
|---|---|---|
| `with_compression_level` | `Fastest` | Compresses the stream: `NoCompression`, `Optimal`, `Fastest` or `SmallestSize`. The algorithm is the conventions' `http_compression_algorithm` (zstd or gzip). |
| `with_skip_overwrite_if_unchanged` | `false` | The server skips documents identical to the stored ones, so they get no new change vector, revision or replication. |

Compression costs CPU on both ends and pays off on slow networks and with repetitive
documents. Since RavenDB 7.2, bulk inserts compress with the fastest level unless the options
say otherwise (the 6.2 client doesn't compress by default).

## Counters, time series and attachments

The same bulk insert can add counters, time-series entries and attachments, to documents
it inserted or to documents already in the database:

```rust
{{#include ../../examples/src/bulk_insert.rs:extensions}}
```

- `counters_for(id)` increments counters. Increments of the same document are sent
  together.
- `time_series_for(id, name)` appends entries, with one or more values and an optional
  tag. The time series command stays open until the returned writer is dropped; while it
  lives, it borrows the bulk insert, so nothing else can be stored. Drop it (end its scope)
  before storing anything else.
- `typed_time_series_for::<T>(id, name)` appends entries whose values are a
  [`TimeSeriesValues`](../document-extensions/time-series.md#typed-entries) type (below).
- `attachments_for(id)` stores attachments. `store(name, bytes)` takes content in memory;
  set the content type on the returned builder before awaiting it. With RavenDB 7.2, the
  builder's `remote_parameters(RemoteAttachmentParameters::new(identifier, at)?)` has the
  server upload the attachment to a remote destination of the database's
  [remote-attachments configuration](../document-extensions/attachments.md) at that time.

Large attachments don't have to be in memory: `store_stream` reads the content from a
`StreamBody` while it is sent. Give the exact length: a stream that ends early aborts the
bulk insert. A `StreamBody` is read once. One that was already sent is refused with
`Error::InvalidOperation` before anything is written, and the bulk insert goes on.

```rust
{{#include ../../examples/src/bulk_insert.rs:stream_attachment}}
```

## Typed time series

`typed_time_series_for::<T>(id, name)` is the writer for a type that derives
`TimeSeriesValues`: `append(timestamp, &value)` and `append_with_tag(timestamp, &value,
tag)` send the fields of `value` as the entry's values, and `append_entry(&entry)` sends a
`TypedTimeSeriesEntry<T>`. Without a name (`None`), the time series is named after the
type, as in the session: the collection name the conventions give it (`Reading` →
`Readings`). Like the plain writer, it borrows the bulk insert until it is dropped.

```rust
{{#include ../../examples/src/bulk_insert.rs:typed_time_series}}
```

## Errors

When the server can't store something (an attachment for a document that doesn't exist,
an invalid document), it stops the bulk insert. The next call, or `finish`, returns
`Error::BulkInsertAborted` with the server's error text:

```rust
{{#include ../../examples/src/bulk_insert.rs:errors}}
```

Calls that fail before anything is sent leave the bulk insert usable: an invalid id
(`Error::NotSupported` or `Error::BulkInsertInvalidOperation`), an invalid time series
name, or an entity that doesn't serialize.

`abort()` kills the operation on the server; the calls that follow, and `finish`, fail with
`BulkInsertAborted`. Documents stored before that may or may not have been saved.

## Progress

`on_progress` registers a handler that receives the server's progress
(`BulkInsertProgress`: documents, attachments, counters and time-series entries processed,
the last id) through the Changes API. Register it before the first store:

```rust
{{#include ../../examples/src/bulk_insert.rs:progress}}
```

## How it works

- Data is sent as you write it. While the network keeps up, each call sends what it
  wrote; when it doesn't, up to 1 MiB is buffered, and the calls wait for the network after
  that. Memory use stays bounded however much you insert.
- When nothing was sent for 30 seconds, a heartbeat keeps the server from closing the
  connection.
- The request goes to the node that issued the operation id and doesn't fail over: if the
  node goes down, the bulk insert fails, and you can start a new one.

## Coming from C#

| C# | Rust |
|---|---|
| `store.BulkInsert(database, options)` | `store.bulk_insert_with(database, options)?` |
| `bulkInsert.Store(entity)` / `StoreAsync` | `bulk_insert.store(&entity).await?` |
| `Store(entity, id, metadata)` | `store_with_id_and_metadata(&entity, id, metadata)` |
| `CountersFor(id).Increment(name, delta)` | `counters_for(id)?.increment(name, delta).await?` |
| `using (var ts = TimeSeriesFor(id, name)) ts.Append(...)` | a scope around `time_series_for(id, name)?` and `append(...)` |
| `TimeSeriesFor<TValues>(id, name).Append(timestamp, value, tag)` | `typed_time_series_for::<T>(id, name)?` and `append_with_tag(timestamp, &value, tag)` |
| `AttachmentsFor(id).Store(name, stream, contentType)` | `attachments_for(id)?.store(name, bytes).content_type(...)` or `store_stream(name, body, length)` |
| `AttachmentsFor(id).Store(new StoreAttachmentParameters(name, stream) { RemoteParameters = … })` | `.remote_parameters(...)` on the `store` or `store_stream` builder |
| `Abort()` | `abort().await?` |
| `Dispose()` / `DisposeAsync()` | `finish().await?` |
| `OnProgress += handler` | `on_progress(handler)` |
| `CompressionLevel`, `SkipOverwriteIfUnchanged` | `with_compression_level`, `with_skip_overwrite_if_unchanged` |

The calls take `&mut self`, so the compiler rules out the concurrent calls C# checks for at
run time.
