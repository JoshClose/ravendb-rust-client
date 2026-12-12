# ADR-0010: Typed time-series values

- **Status:** Accepted (2026-12-11)
- **Date:** 2026-12-11
- **Related:** PLAN.md §11, ADR-0001, ADR-0004

## Context

The C# client reads and writes time-series entries as plain `double[]` values, and also as
objects of a user type: `session.TimeSeriesFor<StockPrice>(id)`, `TimeSeriesEntry<T>`,
`TimeSeriesRollupEntry<T>`, `GetTimeSeriesOperation<TValues>` and
`store.TimeSeries.Register<TCollection, TValues>()`. The type marks its members with
`[TimeSeriesValue(index)]`
(`Raven.Client/Documents/Session/TimeSeries/TimeSeriesEntry.cs`), and
`TimeSeriesValuesHelper` finds them by reflection the first time the type is used. It
checks that every marked member is a `double`, that no two members share an index, and
that the indexes run from 0 without gaps; otherwise it throws `InvalidOperationException`.
`GetValues` writes the members into a `double[]` in index order, `SetMembers` reads them
back (`NaN` for values an entry doesn't have; for rollups the first of each value's six
aggregations), and `Register` sends the member names, in index order, as the value names.

Rust has no runtime reflection. The Node.js client lists the fields in a static
`TIME_SERIES_VALUES` array on the class; the Java client uses annotations and reflection;
the Python client passes a mapping. The port needs the same three things: the value names
in order, a value-to-`Vec<f64>` conversion and the reverse.

A second constraint is naming: C# has a plain `TimeSeriesEntry` and a generic
`TimeSeriesEntry<T>` side by side. Rust can't have two items with one name in a module.

## Options

### Option 1: a trait and a derive macro

```rust
pub trait TimeSeriesValues: Sized {
    fn value_names() -> &'static [&'static str];
    fn to_values(&self) -> Vec<f64>;
    fn from_values(values: &[f64]) -> Self;
    fn from_rollup_values(values: &[f64]) -> Self { /* first of each six */ }
}

#[derive(Default, TimeSeriesValues)]
struct StockPrice {
    #[time_series_value(0)] open: f64,
    #[time_series_value(1)] close: f64,
    #[time_series_value(2, name = "Volume")] traded: f64,
}
```

The derive (in `ravendb-client-derive`, next to `#[derive(Document)]`) reports C#'s three
mapping errors at compile time, with C#'s messages. Types can also implement the trait by
hand. Pros: no runtime cost or failure, works with any struct, the names are checked once.
Cons: one more derive to learn.

### Option 2: serde

Serialize the type to a JSON object and map field names to positions given elsewhere.
Pros: no new macro. Cons: the order of values isn't part of serde's model, so the positions
would still need a separate list; errors move to run time; every entry costs a JSON round
trip.

### Option 3: a static list of field names (Node.js)

A trait with only `value_names()`, and conversion through serde by name. Cons: as option 2,
plus nothing ties the names to the fields.

## Decision

Option 1. The trait is `documents::operations::time_series::TimeSeriesValues`, re-exported
with its derive as `ravendb_client::TimeSeriesValues` (like `Document`). Value fields must be
`f64`; the default value name is the field name in PascalCase (C#'s member names), and
`name = "…"` overrides it. Unmarked fields are filled from `Default`.

The generic entry is named `TypedTimeSeriesEntry<V>`; `TimeSeriesRollupEntry<V>` and
`TypedTimeSeriesRangeResult<E>` keep C#'s names (with the `Typed` prefix where the plain
name is taken). Code that can take any of the entry types (the typed get operation, the
session's `get()`) is generic over `TimeSeriesEntryType`, implemented by `TimeSeriesEntry`,
`TypedTimeSeriesEntry<V>` and `TimeSeriesRollupEntry<V>`.
`GetTimeSeriesOperation<TValues>` is `GetTimeSeriesOperation::typed::<E>()`.

## Consequences

- `TimeSeriesEntry.cs`, `GetTimeSeriesOperation.cs`, `TimeSeriesRangeResult.cs` and the
  typed parts of `TimeSeriesOperations.cs` and the session's time series can be ported in
  full; the reflection helpers have no runtime counterpart.
- Mapping mistakes are compile errors, so the C# tests that expect the
  `InvalidOperationException`s become `compile_fail` doctests.
- The session caches entries untyped and converts them when read, which is what C# does
  since RavenDB-16060, so typed and untyped handles share one cache.
- Nothing differs between the 6.2 and 7.2 lines.

## Validation

Unit tests of the conversions and rollup aggregations, `compile_fail` doctests for the
mapping errors, and the ported Node.js `TimeSeriesTypedSession` tests (registration names,
typed appends and reads, fewer values than fields, rollups) against a server.

## Open questions

- Integer or `f32` value fields would need a conversion C# doesn't have; they are rejected
  for now.
