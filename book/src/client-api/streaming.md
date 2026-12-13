# Streaming

A stream reads results while the server sends them, so you can go through more documents
than fit in memory. The server doesn't page the results either, unlike
`load_starting_with` and queries. Each stream is a
[`Stream`](https://docs.rs/futures/latest/futures/stream/trait.Stream.html) of
`Result<StreamResult<T>>`. The streams are in `session.advanced()`:

| Method | Streams |
|---|---|
| `stream_starts_with::<T>(prefix)` | documents whose id starts with `prefix`, in id order |
| `stream_query::<T>(index_query)` | the results of a query |
| `stream_raw_query::<T>(rql)` | the results of an RQL query |
| `stream_into(index_query, output)` | the server's JSON for a query, written to an `AsyncWrite` |
| `load_into_stream(ids, output)` | the server's JSON for documents loaded by id |
| `load_starting_with_into_stream(prefix, output)` | the server's JSON for documents loaded by id prefix |

A query from the [query builder](../querying/querying.md) streams itself with `stream()` and
`stream_into(output)`. A query that selects a time series also has `stream_time_series()`,
which streams the entries of each result [one by one](#time-series), and a session's
time-series handle streams the entries of [one time series](#streaming-one-time-series).

The samples on this page use this entity:

```rust
{{#include ../../examples/src/streaming.rs:model}}
```

## Streaming documents

`stream_starts_with` streams the documents whose ids start with a prefix. An empty prefix
streams every document in the database. Await the builder for the stream, and read the
stream with `StreamExt` or `TryStreamExt` from the `futures` or `futures-util` crate:

```rust
{{#include ../../examples/src/streaming.rs:starts_with}}
```

Each `StreamResult` has the document's `id`, `change_vector` and `metadata`, and the entity
in `document`.

The builder takes the same options as `load_starting_with`:

- `matches`: patterns that the rest of the id must match, separated by `|`. `*` matches any
  characters and `?` matches one.
- `start`: how many documents to skip.
- `page_size`: the most documents to return. By default the stream returns all of them.
- `start_after`: start after this id. This pages through a prefix without counting from the
  start each time.

```rust
{{#include ../../examples/src/streaming.rs:paging}}
```

## Streaming query results

`stream_query` takes an `IndexQuery`: RQL with its parameters. The stream's
`statistics()` hold the index name, whether the index was stale, the total number of
results and the index timestamp. They are read before the first result, so you can use
them before you read the stream:

```rust
{{#include ../../examples/src/streaming.rs:query}}
```

`stream_raw_query` takes the RQL itself. Add parameters with `add_parameter`. A query that
`select`s fields returns projections: use a type with only those fields, or
`serde_json::Value`.

```rust
{{#include ../../examples/src/streaming.rs:raw_query}}
```

Name the index with `.index_name(name)` when the query reads one. If the index doesn't
exist, the stream fails with `Error::IndexDoesNotExist` and that name.

## Streaming a query from the query builder

`DocumentQuery` and `RawDocumentQuery` have `stream()`, which sends the query and returns
the stream in place of the results. It is C#'s `Advanced.StreamAsync(query)`; here the
query borrows the session, so the query streams itself. The index name and the conditions
come from the query:

```rust
{{#include ../../examples/src/streaming.rs:document_query}}
```

A query that `select`s fields streams projections of its projection type, and a single
selected field of a scalar type streams as the field's value, as when the query runs.

- The stream's `statistics()` take the place of the query's `statistics` out-parameter.
  Streams fill no out-parameters and run no `after_query_executed` callbacks, as in C#.
- `before_query_executed` callbacks run when the stream starts.
- `after_stream_executed(callback)` runs a callback on each result's raw JSON before it is
  converted. The callback is `'static`, because the stream outlives the query.
- A stream reads no includes, so `with_includes` and `include` add nothing to the session.

With RavenDB 7.2, the query's `tag` (`IndexQuery::tag`, set by the query builder's
`with_tag`), a label of your choosing, goes to the server with streamed queries too, in the
`tag` query-string parameter.

### Time series

A query with `select_time_series` has one result per document, and a result can hold a
long time series. `stream_time_series()` streams it at both levels: a
`TimeSeriesStreamResult` per document, with the document's `id`, `change_vector` and
`metadata`, whose `entries` are a stream too. The entries are read from the same response
one at a time, so only one entry is in memory however long the time series are:

```rust
{{#include ../../examples/src/streaming.rs:time_series}}
```

The type the query selects decides what the entries are:

| Selected type | Entries |
|---|---|
| `TimeSeriesRawResult` | `TimeSeriesEntry` |
| `TypedTimeSeriesRawResult<V>` | `TypedTimeSeriesEntry<V>` |
| `TimeSeriesAggregationResult` | `TimeSeriesRangeAggregation`, one per range of a `group by` |
| `TypedTimeSeriesAggregationResult<V>` | `TypedTimeSeriesRangeAggregation<V>` |

`V` is a [`TimeSeriesValues`](../document-extensions/time-series.md#typed-entries) type.
A raw query does the same after `as_projection::<R>()`.

Read a result's entries before you ask for the next result. Both read one response, so
asking for the next result skips the entries of the previous one that you didn't read, and
its `entries` then fail with `Error::InvalidOperation`. You can still skip entries on
purpose: stop reading them and ask for the next result.

`stream()` on the same query reads each result whole. The result is a `StreamResult` whose
`document` is the selected type, with all of the document's entries in `results`:

```rust
{{#include ../../examples/src/streaming.rs:time_series_whole}}
```

## Streaming one time series

`stream()` on a session's time-series handle streams the entries of one time series of one
document. It reads any number of entries without paging, which `get()` can't. See
[Streaming entries](../document-extensions/time-series.md#streaming-entries).

## What a stream does and doesn't do

- **Nothing is tracked.** Streamed entities aren't added to the session, and `save_changes`
  doesn't save changes made to them. To change a streamed document, load or store it.
- **Every result is a new value.** C# returns the session's instance when the session
  already tracks the document. Here the stream doesn't borrow the session, so you can keep
  using the session while you read a stream.
- **Conversion events run.** The `on_before_conversion_to_entity` and
  `on_after_conversion_to_entity` handlers registered when the stream starts run for each
  result.
- **Ids.** A document's id is written into the entity's id field. It isn't written for
  projections, or for map-reduce results, which have no id.
- **Streams never wait for indexing.** A query that waits for non-stale results fails with
  `Error::NotSupported`. Use `statistics().is_stale` to see whether the index was stale.
- **Requests.** A query stream counts as one of the session's requests. A document stream
  and the stream of one time series don't count, as in C#.
- **The connection.** A stream holds an HTTP connection until you read it to the end or drop
  it. To stop early, drop the stream. The request timeout covers the time until the server
  starts to answer, not the whole stream.
- **Errors.** A response the client can't read ends the stream with an `Err` item. A result
  that doesn't deserialize into `T` is an `Err` item too, and the stream goes on after it.

## Writing the server's JSON

`stream_into` writes the response to a query to any `tokio::io::AsyncWrite` as it arrives,
without deserializing it. The response is a JSON object with the query statistics and a
`Results` array. `load_into_stream` and `load_starting_with_into_stream` write the response
to a load: `Results` plus `Includes`. They count as session requests and track nothing.

`stream_into(output)` on a query from the query builder does the same for that query.

```rust
{{#include ../../examples/src/streaming.rs:into}}
```

`load_into_stream` writes nothing if the session already has every requested document,
because then it sends no request.

## Not in this version

- C#'s LINQ overloads of `StreamAsync` aren't ported (LINQ isn't).
- C#'s `StreamWithTimeout`, which fails a stream when the server sends nothing for a while,
  isn't ported.
