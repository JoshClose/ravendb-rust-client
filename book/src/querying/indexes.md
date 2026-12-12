# Indexes

Static indexes are definitions you deploy to a database. The server keeps them up to date as
documents, counters and time series change. The types are in
`ravendb_client::documents::indexes`, and the operations that manage indexes are in
`ravendb_client::documents::operations::indexes`.

> **Phase 4 status.** Index definitions, `IndexCreationTask`, `IndexCreation` and every
> index operation work. [Querying](querying.md) covers queries against indexes.

## Maps are strings

C# builds maps from LINQ expression trees. Rust has none, so a map or a reduce is the text
the server compiles. That is either C# LINQ syntax (`from e in docs.Employees select new
{ e.FirstName }`) or JavaScript (`map('Employees', e => ({ FirstName: e.FirstName }))`).
The text is the same as what the C# client sends, so you can copy maps from Studio or from
a C# project.

## Index creation tasks

`IndexCreationTask` is the Rust form of `AbstractIndexCreationTask` and its variants
(multi-map, JavaScript, counters and time series). A task names the index and builds its
definition:

```rust
{{#include ../../examples/src/indexes.rs:task}}
```

`IndexDefinition::builder` takes the options C# sets as properties on the task: `index`,
`store`, `analyze`, `term_vector`, `spatial`, `vector` and `suggestion` set field options.
`store_all_fields` sets them for every field. `configuration`, `additional_source` and
`additional_assembly` cover the rest. `build()` fails if there is no map, as C# does.

C# derives the index name from the class name (`Employees_ByName` becomes
`Employees/ByName`). In Rust you return the name yourself, and `index_name_for_type` does the
same conversion if you want it.

Deploy a task with `execute`, or through the store:

```rust
{{#include ../../examples/src/indexes.rs:execute}}
```

Both use the store's conventions unless you pass others with `.conventions(...)`.

### Map-reduce

A reduce makes the index a map-reduce index. `output_reduce_to_collection` also writes the
results as documents:

```rust
{{#include ../../examples/src/indexes.rs:map_reduce}}
```

`pattern_for_output_reduce_to_collection_references` and
`pattern_references_collection_name` add reference documents, as in C#.

### Multi-map

Call `map` once per collection. Every map must produce the same fields:

```rust
{{#include ../../examples/src/indexes.rs:multi_map}}
```

### JavaScript

A JavaScript map uses the same builder. The client detects the index type from the map
text, so no separate task type is needed. Settings such as the priority, state, lock mode,
deployment mode and search engine are methods of the trait that return `None` by default:

```rust
{{#include ../../examples/src/indexes.rs:javascript}}
```

### Counters and time series

`IndexDefinitionBuilder::for_counters` and `for_time_series` build counter and time series
indexes. `counters::query_source` and `time_series::query_source` write the source part of
the map (`counters.Employees.Likes`, `timeSeries.Employees.HeartRate`, quoted when a name
needs it):

```rust
{{#include ../../examples/src/indexes.rs:counters}}
```

### Vector fields

`CreateVector(...)` in a map makes a vector field, which vector search queries use. Its
`VectorOptions` say what the values are and how they are stored. `VectorOptionsFactory`
builds them as C#'s `Vector(field, f => ...)` does, and `build()` checks them with C#'s
rules (a quantized source can't change its quantization, text embeddings get their
dimensions from the embedder, and so on):

```rust
{{#include ../../examples/src/indexes.rs:vector}}
```

`IndexFieldOptions::vector` sets the options on a definition built by hand. Auto indexes the
server creates for dynamic vector searches report theirs as `AutoVectorOptions`.

### Schema definitions

`schema_definitions` holds a JSON schema per collection. The map checks documents against it
with `Schema.GetErrorsFor(doc)` (`schema.getErrorsFor(doc)` in JavaScript):

```rust
{{#include ../../examples/src/indexes.rs:schema}}
```

## Deploying many indexes

`IndexCreation::create_indexes` sends every definition in one request, as
`store.execute_indexes(&[...])` does. Nothing is sent for an empty list. If an index doesn't
compile, the request fails as a whole with the server's `Error::IndexCompilation`, whose
message names the index:

```rust
{{#include ../../examples/src/indexes.rs:create_indexes}}
```

Unlike C#, there is no assembly scanning. You list the tasks.

## Index operations

Run the operations with `store.maintenance().send(...)`.

### Put and get definitions

`PutIndexesOperation` deploys definitions without a task, and `GetIndexOperation` reads one
back. It returns `None` if the index doesn't exist:

```rust
{{#include ../../examples/src/indexes.rs:put_indexes}}
```

`GetIndexesOperation::new(start, page_size)` and `GetIndexNamesOperation` page through the
definitions and the names.

### Statistics, staleness and terms

An index is stale until it has processed every change. `GetIndexStatisticsOperation` reports
that, with the entry count, state, errors and more. `GetIndexingStatusOperation` tells you
whether indexing runs or is paused. `GetTermsOperation` lists the terms of a field:

```rust
{{#include ../../examples/src/indexes.rs:statistics}}
```

There is no `WaitForIndexing` helper yet. Poll the statistics until `is_stale` is false.
`GetIndexesStatisticsOperation` and `GetIndexPerformanceStatisticsOperation` cover every
index at once.

### Managing indexes

Indexing can be stopped and started for the whole database (`StopIndexingOperation`) or for
one index (`StopIndexOperation`). Indexes can also be disabled, locked, given a priority,
reset and deleted:

```rust
{{#include ../../examples/src/indexes.rs:manage}}
```

- `DisableIndexOperation` and `EnableIndexOperation` act on the node that receives them.
  Use `.cluster_wide(true)` to store the state in the cluster.
- A locked index keeps its definition. `LockedIgnore` ignores a new definition and
  `LockedError` rejects it with an error. Auto indexes can't be locked.
- `ResetIndexOperation::with_mode` picks an `InPlace` or `SideBySide` reset.

### Errors

Documents that fail to index are recorded as errors on the index:

```rust
{{#include ../../examples/src/indexes.rs:errors}}
```

`for_indexes([...])` limits both operations to some indexes.

### Has the definition changed?

`IndexHasChangedOperation` compares a definition with the one on the server. It is true when
the index doesn't exist:

```rust
{{#include ../../examples/src/indexes.rs:has_changed}}
```

## Differences from C#

| C# | Rust |
|---|---|
| `AbstractIndexCreationTask<T>` with LINQ `Map`/`Reduce` | `IndexCreationTask` with string maps |
| `AbstractMultiMapIndexCreationTask`, `AbstractJavaScriptIndexCreationTask`, counter and time series tasks | the same trait, with `IndexDefinitionBuilder::for_counters` / `for_time_series` |
| `Index(x => x.Name, FieldIndexing.Search)` | `.index("Name", FieldIndexing::Search)` |
| `Vector(x => x.Embedding, f => f.Dimensions(3))` | `.vector("Embedding", VectorOptionsFactory::new().dimensions(Some(3)))` |
| `IndexCreation.CreateIndexes(assembly, store)` | `IndexCreation::create_indexes(&store, &[&task, ...])` |
| Overloads of `SetIndexesLockOperation` and others | `new(name, ...)` and `for_indexes(names, ...)` |
