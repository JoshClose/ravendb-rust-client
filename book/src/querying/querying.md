# Querying

Queries go through the session. `session.query::<T>()` starts a `DocumentQuery` on `T`'s
collection. You chain conditions, ordering and paging onto it, then await it. The builder
writes RQL, RavenDB's query language, and the session tracks the documents that come back
like loaded ones.

The samples on this page use this model:

```rust
{{#include ../../examples/src/querying.rs:model}}
```

## A first query

```rust
{{#include ../../examples/src/querying.rs:first_query}}
```

Field names are the names in the JSON documents: `"Address.City"`, not `address.city`.
The builder doesn't check them against `T`. A method that takes a field takes anything
that converts into a `FieldPath`, and `&str` and `String` do.

Values are anything that implements `Serialize`. They are sent as query parameters, never
written into the RQL text. Numbers stay numbers, so `where_equals("Age", 30)` matches the
number 30 and not the string `"30"`.

Each condition method has variants:

- `where_equals`, `where_not_equals`, `where_greater_than`, `where_greater_than_or_equal`,
  `where_less_than`, `where_less_than_or_equal`, `where_between` and `where_in` are the
  comparisons. Their `_exact` variants compare case-sensitively.
- `where_starts_with`, `where_ends_with`, `where_exists`, `where_regex` and `where_lucene`
  are the functions.
- `contains_any` and `contains_all` match arrays.
- `search`, `search_with(field, terms, SearchOperator::And)`, `boost`, `fuzzy` and
  `proximity` are full-text search.

Conditions are joined with `and` unless you say otherwise. `or_else()`, `and_also()`,
`not()`, `open_subclause()` and `close_subclause()` change that, and
`using_default_operator(QueryOperator::Or)` makes `or` the default.

## Seeing the RQL

A query displays as its RQL, so `to_string()` shows what will be sent:

```rust
{{#include ../../examples/src/querying.rs:rql}}
```

`index_query()` returns the whole request, with the query parameters.

## Running a query

Awaiting a query returns every match as a `Vec<Doc<T>>`. Other ways to finish a query:

```rust
{{#include ../../examples/src/querying.rs:terminals}}
```

`first` and `single` fail when nothing matches, and `single` also fails when more than one
document matches. `first_or_none` and `single_or_none` return `None` instead. `count`,
`long_count` and `any` ask the server for the count only.

The documents a query returns join the session's identity map. If the session already
tracks a document, the query returns the same `Doc<T>`, and your unsaved changes win over
the server's copy. `no_tracking()` skips tracking for one query.

## Ordering and paging

`order_by` and `order_by_descending` sort as strings. `order_by_with(field,
OrderingType::Long)` sorts numbers, `OrderingType::Double` sorts decimals and
`OrderingType::AlphaNumeric` sorts mixed text naturally. `order_by_score` sorts by
relevance, and `random_ordering` shuffles.

`skip(n)` and `take(n)` page. With `statistics`, a query also reports the total number of
matches:

```rust
{{#include ../../examples/src/querying.rs:statistics}}
```

`statistics`, `timings`, `include_explanations` and `highlight` take a `&mut` to a value
that the query fills in when it runs. C# uses `out` parameters for these. The borrow lasts
as long as the query, so read the value after the query has run.

## Projections

A projection returns some fields instead of whole documents. Projected results are not
tracked:

```rust
{{#include ../../examples/src/querying.rs:projections}}
```

- `project_into::<P>()` asks for the fields of `P`, read from `P`'s `Deserialize`
  implementation, so `#[serde(rename_all)]` and `#[serde(rename)]` apply.
- `select_fields::<P>(fields)` asks for fields by name.
- `select_fields_with::<P>(QueryData)` renames fields or runs a JavaScript projection.
- `as_projection::<P>()` reads the results as `P` without changing the query. It is for
  queries that already project, such as `group_by` queries or a JavaScript `select`.

When `P` has the identity field of `T`, such as `Id`, a projection fills it with the
document id. `projection(ProjectionBehavior::FromIndex)` and the other behaviors choose
whether fields come from the index or from the document.

## Includes

`include(path)` loads the documents that a field refers to along with the results.
Loading them afterwards costs no request:

```rust
{{#include ../../examples/src/querying.rs:includes}}
```

## Grouping

`group_by` turns a collection query into a map-reduce query. RavenDB builds an auto
map-reduce index for it:

```rust
{{#include ../../examples/src/querying.rs:group_by}}
```

`select_key`, `select_key_as`, `select_count`, `select_count_as` and `select_sum` choose
what each group returns. After them come ordering and conditions on the grouped results.

## Querying an index

`query_index_type::<I, T>()` queries the index that an `IndexCreationTask` defines.
`query_index::<T>(name)` queries an index by name. Waiting for non-stale results makes the
query wait until the index has caught up with recent writes:

```rust
{{#include ../../examples/src/querying.rs:index}}
```

`highlight` returns the matching fragments of a field that is searched, stored and has term
vectors. `include_explanations` returns why each document matched, and `timings` returns
how long each stage of the query took. The engine an index uses matters here. RavenDB 7
builds indexes with Corax by default, and Corax has no explanations and no `lucene()`
method. Indexes that need them set `.search_engine_type(SearchEngineType::Lucene)`.

## Filters

A filter applies conditions to the results of the index query before they are returned.
It is for conditions the index doesn't cover. `filter_with_limit` caps how many index
results the filter scans:

```rust
{{#include ../../examples/src/querying.rs:filter}}
```

## Raw RQL

`raw_query` sends RQL as you write it. `add_parameter` fills in its parameters:

```rust
{{#include ../../examples/src/querying.rs:raw}}
```

## Facets

`aggregate_by` returns the number of matches per value of a field, per range, or with
sums, minimums, maximums and averages of other fields. `aggregate_using(id)` reads the
facets from a `FacetSetup` document. RavenDB 6.2 runs facets only on static indexes:

```rust
{{#include ../../examples/src/querying.rs:facets}}
```

## Suggestions

`suggest_using` returns indexed terms that are close to a word, for "did you mean"
prompts:

```rust
{{#include ../../examples/src/querying.rs:suggestions}}
```

## Spatial queries

`spatial` takes a condition on a spatial field of an index. `spatial_dynamic` builds the
field from document fields in a collection query. `order_by_distance` and its variants
sort by distance:

```rust
{{#include ../../examples/src/querying.rs:spatial}}
```

## More like this

`more_like_this` finds documents similar to a document, or to a JSON object. It needs an
index that stores term vectors for the compared fields:

```rust
{{#include ../../examples/src/querying.rs:more_like_this}}
```

## Time series

`select_time_series::<R>(rql)` projects a time series query for each document.
`TimeSeriesAggregationResult` reads `group by` queries and `TimeSeriesRawResult` reads
raw values. Both are in `ravendb_client::documents::queries::time_series`. The RQL is the
inside of C#'s `RavenQuery.TimeSeries(...)`, such as `from HeartRate between $start and
$end group by '1 hour' select max()`.

## Not yet available

- Lazy queries (`Lazily`, `CountLazily`) arrive with lazy session operations.
- Streaming query results arrives with streaming in Phase 6.
- Including counters, time series, revisions and compare exchange values in a query
  arrives with the session's include builder.
- Typed field paths from `#[derive(Document)]` are planned. Field names are strings for
  now.
