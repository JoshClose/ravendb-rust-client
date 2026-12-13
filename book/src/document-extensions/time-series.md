# Time series

A time series is a sequence of numeric entries attached to a document: heart rates from a
watch, prices of a stock, readings of a sensor. Each entry has a timestamp, one or more
`f64` values and an optional tag, a short text such as the id of the device that recorded
it. A document can have any number of time series, each identified by its name, and the
server stores them apart from the document's JSON, so appending entries doesn't rewrite the
document.

Most code works with time series through the session: `time_series_for` appends and
deletes entries with the rest of the unit of work and reads them through a cache. The
operations further down do the same without a session, and configure rollups, retention
and value names.

Timestamps are `chrono::DateTime<Utc>`. The server keeps them to the millisecond, so the
client drops anything finer before sending. The samples on this page parse timestamps from
text with `ravendb_client::serde::parse_date_time` to keep them short; any `DateTime<Utc>`,
such as `Utc::now()`, works the same way.

## In the session

`session.time_series_for(document_id, name)` returns a handle on one time series of a
document. Appends and deletes wait for the next `save_changes`, which sends them in one
command per time series, together with the session's other changes:

```rust
{{#include ../../examples/src/time_series.rs:session_append}}
```

- `append(timestamp, values)` and `append_with_tag(timestamp, values, tag)` add an entry, or
  replace the entry at that timestamp. `values` is anything that converts into a
  `Vec<f64>`, such as `[72.0]`.
- `delete_at(timestamp)`, `delete_range(from, to)` (`None` leaves a side open) and
  `delete_all()` delete entries. The server applies the deletes of a time series before its
  appends, so a deletion doesn't remove an entry appended in the same `save_changes`.
- The document doesn't have to be loaded. `time_series_for_entity(&doc, name)` takes a
  tracked entity instead of an id.
- Changes to the time series of a document the session deleted fail. So do names that are
  empty or start with `INC:`; incremental time series have their own handle (below).

`get()` reads entries. Set `from`, `to`, `start` and `page_size` on it, then await it. The
result is `None` when the document or the time series doesn't exist:

```rust
{{#include ../../examples/src/time_series.rs:session_read}}
```

The session remembers the ranges it read. A later read inside a known range needs no
request; a read that overlaps known ranges asks the server only for the gaps and merges the
answer into one range. Deleting entries drops the ranges they fall in, evicting the
document drops all of its ranges, and when the session knows from a loaded document's
metadata that it has no such time series, a read returns no entries without a request.

`include_document()` and `include_tags()` on `get()` also load the document, or the
documents whose ids are the entries' tags, into the session in the same request.

### Streaming entries

`get()` returns the entries as a `Vec`, a page at a time for a long time series.
`stream()` reads them from the server one by one while the response arrives, so a time
series of any length takes the memory of one entry. Await the builder for a
`TimeSeriesEntryStream`, and read it with `StreamExt` or `TryStreamExt` from the `futures`
or `futures-util` crate:

```rust
{{#include ../../examples/src/time_series.rs:session_stream}}
```

- `from(timestamp)` and `to(timestamp)` bound the range, both inclusive. Without them the
  stream covers the whole time series.
- `offset(chrono::TimeDelta)` makes the server add a time to every timestamp it returns,
  such as a time zone's offset from UTC (negative west of it). The range still selects by
  the stored timestamps. The entries then hold local times: `timestamp` is that local time
  written as UTC.
- Every handle streams its own entry type: `TimeSeriesEntry`, `TypedTimeSeriesEntry<T>`
  from the [typed](#typed-entries) handles and `TimeSeriesRollupEntry<T>` from the
  [rollup](#rollups) handle.
- A document or a time series that doesn't exist gives an empty stream.
- A stream doesn't read or fill the session's cache, and it doesn't count as one of the
  session's requests. It holds an HTTP connection until you read it to the end or drop it.

A query that selects a time series streams the entries of every matching document the same
way; see [Streaming](../client-api/streaming.md#time-series).

### Including time series in a load

Loads can bring time-series ranges along (`include_time_series`,
`include_time_series_range`, `include_time_series_by_time`, `include_time_series_by_count`,
`include_all_time_series`). The session caches them, so reading them afterwards needs no
request:

```rust
{{#include ../../examples/src/time_series.rs:session_include}}
```

### Typed entries

A struct whose `f64` fields are the values of an entry derives `TimeSeriesValues`. Each
value field is marked `#[time_series_value(index)]`, with indexes from 0 and no gaps;
`#[time_series_value(index, name = "…")]` names the value (by default it is the field name in
PascalCase). The derive rejects other field types, repeated indexes and gaps at compile
time. Fields without the attribute keep their `Default` value when an entry is read.

`typed_time_series_for::<T>(document_id, name)` reads entries as `TypedTimeSeriesEntry<T>`
(with the values in `value`) and appends `T`s. Without a name, it uses the collection name
the conventions give the type (`BloodPressure` → `BloodPressures`).
`time_series().register_type::<TCollection, T>(name)` registers the field names as value
names:

```rust
{{#include ../../examples/src/time_series.rs:typed}}
```

An entry with fewer values than the type has reads the missing ones as `NaN`. The session
caches entries untyped, so typed and untyped handles on the same time series share the
cache.

### Rollups

`time_series_rollup_for::<T>(document_id, policy, raw_name)` reads the rollup time series
`{raw_name}@{policy}` (the raw name defaults to the type's collection name). Its entries are
`TimeSeriesRollupEntry<T>`s, with `first()`, `last()`, `min()`, `max()`, `sum()`, `count()`
and `average()`, each a `T`:

```rust
{{#include ../../examples/src/time_series.rs:rollup}}
```

`append_rollup` writes a rollup entry built with `TimeSeriesRollupEntry::new` and its
setters (`set_max(&value)` and so on).

### Incremental time series

`incremental_time_series_for(document_id, name)` takes a name that starts with `INC:`.
`increment(timestamp, values)` adds to the values at a timestamp (`increment_now` uses the
current time); increments from several sessions, or several databases of a cluster, add
up. `typed_incremental_time_series_for::<T>` is the typed variant.

## Writing entries with operations

A `TimeSeriesOperation` collects changes to one time series. `TimeSeriesBatchOperation`
sends them for one document:

```rust
{{#include ../../examples/src/time_series.rs:append}}
```

- Appends are sent in timestamp order. Appending twice at the same timestamp keeps the
  last values, both within one operation and on the server.
- `DeleteOperation::new(from, to)` deletes the entries between two timestamps, both
  inclusive. Leave out `from` to start at the first entry, `to` to end at the last one, or
  both (`DeleteOperation::default()`) to delete the whole time series. Time-series names
  match ignoring case.
- The document must exist. Otherwise the server rejects the batch with an error that says
  the document does not exist.
- Time series whose names start with `INC:` are *incremental*: instead of appending, you
  add to the values with `IncrementOperation`. Increments at the same timestamp in one
  operation are summed before sending.

## Reading entries with operations

`GetTimeSeriesOperation` reads one time series of a document. Without `from` and `to` it
reads every entry; `start` and `page_size` page through long series:

```rust
{{#include ../../examples/src/time_series.rs:read}}
```

The result is `None` when the document or the time series doesn't exist. Otherwise it is a
`TimeSeriesRangeResult` with the `entries` in the range and, when the range covers the whole
series, `total_results`. A range read without bounds reports .NET's minimum and maximum
dates (`0001-01-01` and `9999-12-31T23:59:59.9999999`) as its `from` and `to`, as the C#
client does.

Each `TimeSeriesEntry` has `timestamp`, `values`, `tag` and `is_rollup`. `value()` returns
the only value of an entry and fails when there are several. For incremental time series,
`return_full_results(true)` also returns `node_values`: what each database of the cluster
contributed to the total.

`include_document()` and `include_tags()` ask the server to return the document, or the
documents the tags name, in the result's `includes`. In C# only the session can ask for
these.

`typed::<TypedTimeSeriesEntry<T>>()` (or `typed::<TimeSeriesRollupEntry<T>>()`) turns the
operation into C#'s `GetTimeSeriesOperation<TValues>`: the result's entries are typed.

### Several ranges at once

`GetMultipleTimeSeriesOperation` reads ranges of several time series of one document in a
single request:

```rust
{{#include ../../examples/src/time_series.rs:read_many}}
```

The result's `values` map each time-series name to its ranges, in the order you asked for
them. A range without a name, or an empty list of ranges, fails before anything is sent.

### Statistics

`GetTimeSeriesStatisticsOperation` lists the time series of a document with their number of
entries and the timestamps of their first and last entries:

```rust
{{#include ../../examples/src/time_series.rs:statistics}}
```

## Rollups and retention

A collection can have *policies*. Each policy has a name, an aggregation time and a
retention time. The server rolls the entries of every time series of the collection up into
a new time series named `{name}@{policy}`, with one entry per aggregation period, and
deletes entries older than the retention time. A rollup entry has six values for each value
of the original: first, last, minimum, maximum, sum and count.

Durations are `TimeValue`s, in seconds (`from_seconds`, `from_minutes`, `from_hours`,
`from_days`) or in calendar months (`from_months`, `from_years`). `TimeValue::MAX_VALUE`
means forever. Seconds and months only compare when the length of a month doesn't matter:
27 days is less than a month, but 30 days might be either. So `try_compare` returns a
`Result`, and `<` or `==` answer `false` when the comparison isn't possible.

The raw policy (`RawTimeSeriesPolicy`) sets the retention of the time series themselves.
The store's `time_series()` helpers change one policy at a time:

```rust
{{#include ../../examples/src/time_series.rs:policies}}
```

- Each policy aggregates the time series of the previous one (the first aggregates the raw
  data). The server sorts policies by aggregation time and rejects a configuration in which
  a policy keeps its entries for less time than the next one aggregates, or in which an
  aggregation time isn't a multiple of the previous one.
- `remove_policy(collection, name)` removes a policy. The raw policy is named
  `RawTimeSeriesPolicy::POLICY_STRING` (`rawpolicy`).
- The `…_for::<T>()` variants (`set_policy_for`, `set_raw_policy_for`,
  `remove_policy_for`, `register_for`) use the collection the conventions give type `T`.
- `for_database(name)` returns the same helpers for another database.

`ConfigureTimeSeriesOperation` replaces the whole configuration at once. It also sets how
often the server applies the policies (10 minutes by default):

```rust
{{#include ../../examples/src/time_series.rs:configuration}}
```

`initialize_rollup_and_retention` runs the checks the server will run, so a bad
configuration fails with the server's message before it is sent. To read the configuration
back, deserialize the `time_series` part of the database record into a
`TimeSeriesConfiguration`. Its `collection` and `names` methods look up names ignoring case,
as the server does.

## Value names

Value names say what each value of an entry means, for example `Systolic` and `Diastolic`
for a blood-pressure series. `register_type` takes them from a `TimeSeriesValues` type (see
[Typed entries](#typed-entries)); `register` takes them as a list:

```rust
{{#include ../../examples/src/time_series.rs:value_names}}
```

`register` replaces the names a time series already has. Registering exactly the names it
already has fails with `Error::InvalidData`: the server answers without a body, which the C#
client also reports as an invalid response.

## Coming from C#

| C# | Rust |
|---|---|
| `new GetTimeSeriesOperation(id, name, from, to, start, pageSize, returnFullResults)` | `GetTimeSeriesOperation::new(id, name)?.from(..).to(..).start(..).page_size(..).return_full_results(true)` |
| `new GetMultipleTimeSeriesOperation(id, ranges, …)` | `GetMultipleTimeSeriesOperation::new(id, ranges)?` with the same builder methods |
| `new TimeSeriesRange { Name, From, To }` | `TimeSeriesRange::new(name).from(..).to(..)` |
| `store.TimeSeries.SetPolicy<User>(…)` | `store.time_series().set_policy_for::<User>(…).await` |
| `new TimeSeriesPolicy(name, aggregation)` | `TimeSeriesPolicy::new(name, aggregation, TimeValue::MAX_VALUE)?` |
| `TimeValue.FromHours(1)` | `TimeValue::from_hours(1)` |
| `timeValue1 < timeValue2` (may throw) | `time_value1.try_compare(&time_value2)?` |
| `ConfigureTimeSeriesValueNamesOperation.Parameters` | `ConfigureTimeSeriesValueNamesParameters` |
| `entry.Value` (throws with several values) | `entry.value()?` |
| `session.TimeSeriesFor(id, name).Append(timestamp, value, tag)` | `session.time_series_for(id, name)?.append_with_tag(timestamp, [value], tag)?` |
| `.Delete(from, to)` / `.Delete()` / `.Delete(at)` | `.delete_range(from, to)?` / `.delete_all()?` / `.delete_at(at)?` |
| `await ts.GetAsync(from, to, i => i.IncludeTags(), start, pageSize)` | `ts.get().from(..).to(..).include_tags().start(..).page_size(..).await?` |
| `await ts.StreamAsync(from, to, offset)` | `ts.stream().from(..).to(..).offset(..).await?`, a `Stream` of entries |
| `[TimeSeriesValue(0)] public double Open;` | `#[time_series_value(0)] open: f64` on a `#[derive(TimeSeriesValues)]` struct |
| `session.TimeSeriesFor<StockPrice>(id)` | `session.typed_time_series_for::<StockPrice>(id, None)?` |
| `session.TimeSeriesRollupFor<StockPrice>(id, policy)` | `session.time_series_rollup_for::<StockPrice>(id, policy, None)?` |
| `TimeSeriesEntry<T>` | `TypedTimeSeriesEntry<T>` |
| `TimeSeriesRangeResult<T>`, `GetTimeSeriesOperation<T>` | `TypedTimeSeriesRangeResult<E>`, `GetTimeSeriesOperation::new(..)?.typed::<E>()` |
| `store.TimeSeries.Register<User, StockPrice>()` | `store.time_series().register_type::<User, StockPrice>(None).await?` |

Results that C# leaves `null` when the document or time series is missing are `Option`s.
