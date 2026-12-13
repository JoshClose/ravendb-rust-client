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

To change the settings of every query of a session or a store (skip the cache, wait for
indexes, skip tracking), register an `on_before_query` handler: see
[Session events](../client-api/session.md#before-a-query).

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

RavenDB 7.2 adds a few options:

```rust
{{#include ../../examples/src/querying.rs:ordering_7_2}}
```

- `nulls(NullsOrdering::First)` or `NullsOrdering::Last` after an ordering by a field or by
  a spatial distance says where documents without a value go. It stands for the
  `NullsOrdering` argument of C#'s `OrderBy` overloads.
- `where_greater_than_method` and the other comparisons take a `MethodCall`:
  `MethodCall::now()`, `MethodCall::now_with_offset("+30d")` and `MethodCall::today()` are
  evaluated by the server, as C#'s `RavenDocumentQuery.Now()` and `Today()` are. A 7.2.11
  server accepts them in `where` but not in `filter`.
- `with_tag` sends a label with the query, in the `tag` query-string parameter, for telling
  queries apart in the server's logs and traffic watch. Raw queries and
  `customize(|c| …)` have it too.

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

`with_includes(IncludeBuilder)` includes more than documents: counters, time series,
compare exchange values and revisions. They go into the session like the includes of a
load, so reading them afterwards costs no request:

```rust
{{#include ../../examples/src/querying.rs:query_includes}}
```

`include_counter_at(path, name)` and the other `_at` methods include the counters or time
series of the documents a field refers to. In a session with tracking turned off
(`SessionOptions::no_tracking`), `with_includes` fails with `Error::InvalidOperation`.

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

## Vector search

`vector_search` (RavenDB 7.2) finds documents whose embeddings are close to a value's. The
field says what the documents hold, and its type decides which values go with it:

```rust
{{#include ../../examples/src/querying.rs:vector_search}}
```

- `VectorTextField` is a field of text. The server makes embeddings with its built-in model,
  or with an embeddings generation task (`using_task`, or `VectorTextValue::text_using_task`
  for the queried text). The value is text, several texts, or a document whose embedding to
  compare with (`for_document`).
- `VectorEmbeddingField` is a field of numbers or of Base64. `VectorEmbeddingValue` holds
  one or more embeddings; `f32`, `i8` and `u8` embeddings go to the server as Base64.
  `quantized(field, VectorEmbeddingType::Int8)` reads embeddings stored quantized, which
  `vector_quantizer::to_int8` and `to_int1` make, and `target_quantization` has the server
  quantize `Single` embeddings for the comparison.
- `VectorIndexField` is a vector field of a static index, which takes either kind of value.
- `vector_search_with` takes `VectorSearchOptions`: the minimum similarity, the number of
  candidates and exact search.

As in C#, `vector_search` adds no `and` before it: write `and_also()` between it and an
earlier condition.

Embeddings your own model makes can be stored as `RavenVector`s, which the server keeps in
its vector format instead of as JSON arrays. A `RavenVector` is also a value for an
embedding field:

```rust
{{#include ../../examples/src/querying.rs:raven_vector}}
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

`TypedTimeSeriesRawResult<V>` and `TypedTimeSeriesAggregationResult<V>` read the same
results into a [`TimeSeriesValues`](../document-extensions/time-series.md#typed-entries)
type `V` (C#'s `TimeSeriesRawResult<T>` and `TimeSeriesAggregationResult<T>`): the entries
of the first have their values in `value`, and the ranges of the second have `max()`,
`min()`, `first()`, `last()`, `sum()`, `average()` and `count()`, each a `V`. An
aggregation the query didn't select is an error.

A time series can be long. `stream_time_series()` in place of `to_list()` reads the
results from the server entry by entry; see
[Streaming](../client-api/streaming.md#time-series).

## Lazy queries

`lazily()`, `count_lazily()` and `long_count_lazily()` queue a query instead of sending
it, like the [lazy loads](../client-api/session.md#lazy-operations) of the session. The first
`value(&mut session)` sends every queued query and load in one request. Facet and
suggestion queries have `execute_lazy()`:

```rust
{{#include ../../examples/src/querying.rs:lazy}}
```

- `lazily_with(callback)` and `execute_lazy_with(callback)` run `callback` on the results
  when they arrive.
- A lazy query can't fill out-parameters (`statistics`, `timings`, `highlight`,
  `include_explanations`) or run `after_query_executed` callbacks, because the `Lazy` value
  outlives the query's borrows. The value fails with `Error::InvalidOperation` if the query
  has any. `before_query_executed` callbacks run when the query is queued.
- A lazy query's results are cached like an eager query's: when nothing changed, the server
  answers `304 Not Modified` and the results come from the cache.

## Streaming

`stream()` sends a query and reads its results while the server sends them, without paging
and without tracking. See [Streaming](../client-api/streaming.md#streaming-a-query-from-the-query-builder).

## Custom sorters and analyzers

`order_by_sorter(field, sorter)` orders by a custom sorter: C# code that the server
compiles. `PutSortersOperation` deploys sorters to a database and
`DeleteSorterOperation` removes them. Both are in
`ravendb_client::documents::operations::sorters`:

```rust
{{#include ../../examples/src/querying.rs:sorters}}
```

`PutAnalyzersOperation` and `DeleteAnalyzerOperation`, in
`ravendb_client::documents::operations::analyzers`, do the same for the analyzers that
index fields name with `analyze(field, analyzer)`. The server-wide versions are in
[Server operations](../client-api/server-operations.md).

## Not in this version

- Typed field paths from `#[derive(Document)]` are planned. Field names are strings for
  now.
- LINQ isn't ported: the query builder takes field names as strings.
