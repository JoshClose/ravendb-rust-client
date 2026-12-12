# ADR-0003: Index definitions

- **Status:** Accepted (recommended option, 2026-12-11)
- **Date:** 2026-12-11
- **Related:** PLAN.md §4.5 item 3, §4.6, Phase 4

## Context

In C#, a static index is a class deriving from `AbstractIndexCreationTask<TDocument>` (or the
multi-map, map-reduce, JavaScript, counters and time-series variants under
`Documents/Indexes`). Its `Map` and `Reduce` are LINQ expressions that the client turns back
into C# source text, which the server compiles. The index name comes from the class name
(`Users_ByName` becomes `Users/ByName`). `IndexCreation.CreateIndexes` deploys a set of tasks.

What reaches the server is an `IndexDefinition`: map and reduce strings plus field options,
configuration, additional sources and so on. The server accepts maps written as C# LINQ
syntax or as JavaScript.

Rust has no expression trees, so the expression-to-source step can't be ported. The Node.js
and Java clients write the map as a string (`docs.Users.Select(u => new { u.Name })`) or
use JavaScript indexes.

## Options

### Option 1: Strings and an `IndexCreationTask` trait (recommended)

Maps and reduces are strings, in C# LINQ syntax or JavaScript. A trait mirrors the C# base
classes:

```rust
struct UsersByName;

impl IndexCreationTask for UsersByName {
    fn index_name(&self) -> String {
        "Users/ByName".into()
    }

    fn create_index_definition(&self) -> IndexDefinition {
        IndexDefinition::builder()
            .map("from u in docs.Users select new { u.Name }")
            .field("Name", IndexFieldOptions::default().indexing(FieldIndexing::Search))
            .build()
    }
}

IndexCreation::create_indexes(&store, &[&UsersByName]).await?;
```

Helpers cover the variants: multi-map (`add_map`), map-reduce (`reduce`), JavaScript indexes,
and counter and time-series indexes. Field options take string names or typed field paths
(ADR-0002).

Pros: same model as the reference clients, ports the definition types and operations
directly, and works for every index kind the server supports. Cons: map code isn't checked
until the server compiles it.

### Option 2: Generate map code from Rust closures with a proc macro

Pros: compile-time checking. Cons: would need a Rust-to-C# (or Rust-to-JavaScript) translator;
large, fragile, and with nothing upstream to port from.

### Option 3: Definitions only, no task abstraction

Users build `IndexDefinition` values and send `PutIndexesOperation` themselves. Pros: least
code. Cons: loses `IndexCreation`, conventions-based naming and the side-by-side deployment
logic C# users rely on.

## Decision

Option 1. The C# index-name rule (`_` → `/`) is offered as a helper for types that want a
name derived from their Rust type name; the trait method itself is explicit, because Rust has
no reflection on type names that is stable enough to rely on.

## Consequences

- LINQ-expression index definitions are `n/a` in the port map; `IndexDefinition`, the field
  options, `IndexCreation` and every index operation are ported.
- Integration tests are the only check that a map compiles; the "test index" operation can
  help users check maps before deploying.
- Vector fields in index definitions are 7.2 only and are added on `v7.2`.

## Refinements made while building Phase 4

- `create_index_definition(&self, conventions: &DocumentConventions)` takes the conventions,
  as C#'s task reads its `Conventions` property; tasks that ignore them just don't use the
  argument.
- `execute_index` and `IndexCreation::create_indexes` are request builders (`.database(…)`,
  `.conventions(…)`) that implement `IntoFuture`, in place of C#'s overloads.
- Index fields, maps, additional sources and configuration use `indexmap::IndexMap`/`IndexSet`,
  so a definition serializes in insertion order, byte for byte as C# does. `indexmap` 2.x is
  stable, and `serde_json` uses it to preserve order too. Like the `http` types in ADR-0007, it
  is an accepted public dependency: the crate re-exports it as `ravendb_client::indexmap`, and
  `documents::indexes` re-exports the two types.
- A failed `create_indexes` returns `Error::Aggregate` with the server's errors as they are
  (for example `IndexCompilation`), not C#'s re-wrapped "Failed to compile index" messages.

## Validation

- Unit tests compare serialized `IndexDefinition` JSON with what the C# client sends for the
  same index (captured fixtures).
- Phase 4 exit: the ported index test areas pass.

## Open questions

- Whether a `#[derive(Index)]` (or an attribute on the struct) should supply the name and
  output type for typed queries against the index.
- How map-reduce result types connect to typed queries (`session.query_index::<UsersByName, Result>()`).
