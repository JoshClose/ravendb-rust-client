# Time series

A time series is a sequence of numeric entries attached to a document: heart rates from a
watch, prices of a stock, readings of a sensor. Each entry has a timestamp, one or more
`f64` values and an optional tag, a short text such as the id of the device that recorded
it. A document can have any number of time series, each identified by its name, and the
server stores them apart from the document's JSON, so appending entries doesn't rewrite the
document.

> **Phase 4b status.** The operations below work: writing and deleting entries, reading
> ranges, statistics, rollup and retention policies, and value names. Reading and writing
> time series through the session (`time_series_for` and typed entries) arrives with the
> session work. Until then, use the operations.

Timestamps are `chrono::DateTime<Utc>`. The server keeps them to the millisecond, so the
client drops anything finer before sending. The samples on this page parse timestamps from
text with `ravendb_client::serde::parse_date_time` to keep them short; any `DateTime<Utc>`,
such as `Utc::now()`, works the same way.

## Writing entries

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

## Reading entries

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
these; the session will use them to fill its cache.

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
for a blood-pressure series. Typed time-series entries in the session will rely on them:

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

Results that C# leaves `null` when the document or time series is missing are `Option`s.
`TimeSeriesRangeResult<T>`, typed entries and `RegisterAsync<TCollection, TEntry>` arrive
with the session.
