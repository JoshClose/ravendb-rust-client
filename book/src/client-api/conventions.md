# Conventions

`DocumentConventions` holds the settings that decide how the client talks to the server
and how it names and identifies documents: timeouts, load balancing, collection names,
document ids and the type names written into metadata. The defaults are the C# client's,
so a Rust application and a .NET application can share a database.

> **Phase 1 status.** Transport settings, collection names, HiLo ids and type-name
> metadata work. The conventions that the session uses (the identity property, entity
> change tracking) arrive with sessions in Phase 2.

## Build conventions

Conventions are built once and don't change afterwards. Start from
`DocumentConventions::builder()`, which has the C# defaults, set what you need, and pass the
result to the store:

```rust
{{#include ../../examples/src/conventions.rs:build}}
```

`build` checks the values and fails on the ones C# rejects, such as `|` as the identity-parts
separator. A store keeps its conventions for its whole life; to change one, create a new
store. `to_builder()` gives a builder that starts from existing conventions.

Request bodies are compressed with zstd by default, as the C# client does since RavenDB 7.2.
`http_compression_algorithm(HttpCompressionAlgorithm::Gzip)` switches to gzip, and
`use_http_compression(false)` turns compression off.

## Session defaults

Some conventions are defaults for the sessions opened from the store (sessions arrive in
Phase 2):

```rust
{{#include ../../examples/src/conventions.rs:session_defaults}}
```

- `optimistic_concurrency_mode` decides which documents a session checks for changes made
  by others when it saves: none (the default), the documents it writes
  (`OptimisticConcurrencyMode::Writes`), or every document it has read too
  (`OptimisticConcurrencyMode::WritesAndReads`). `SessionOptions::optimistic_concurrency_mode`
  overrides it for a session (see [the session page](session.md#saving-and-concurrency)).
- `use_optimistic_concurrency` is the older form, deprecated as in C#: `true` means
  `Writes`. A builder that sets both fails in `build`.
- `session_patch_behavior` decides whether the session's `patch` methods send JSON Patch
  where it fits (`SessionPatchBehavior::JsonPatch`, the default) or always JavaScript
  patches (`JavaScript`). See [patching from the session](session.md#patching-from-the-session).

## Collection names

Every document belongs to a collection, stored in its `@collection` metadata. The client
derives the collection from the Rust type: it takes the last segment of the type's path and
pluralizes it with the same English rules as the C# client, so `my_app::models::User` and
`MyApp.Models.User` both give `Users`.

| Type | Collection | Id prefix |
|---|---|---|
| `User` | `Users` | `users` |
| `Person` | `People` | `people` |
| `Category` | `Categories` | `categories` |
| `OrderLine` | `OrderLines` | `OrderLines` |
| `Box<User>` | `BoxesOfUsers` | `BoxesOfUsers` |
| `serde_json::Value` | none | |

The pluralizer copies the C# rules exactly, odd results included (`Human` becomes `Humen`),
because both clients must agree on the names. Generic types add `Of` and the collection of
each type argument. `serde_json::Value`, closures, tuples and arrays have no collection, and
trait objects are an error, as interfaces are in C#.

The id prefix comes from the collection: a name with at most one capital letter is
lower-cased (`Users` → `users`), and any other name is kept as it is.

To choose collections yourself, give `find_collection_name` a closure. It returns `None` for
the types it leaves to the default:

```rust
{{#include ../../examples/src/conventions.rs:collection_names}}
```

`transform_type_collection_name_to_document_id_prefix` replaces the prefix rule, and
`find_collection_name_for_dynamic` decides the collection of `serde_json::Value` documents,
for example from one of their properties.

## Document ids

New documents get ids such as `users/1-A`: the prefix, a separator, a number and the tag of
the node that handed out the number. The numbers come from the HiLo algorithm. The client
reserves a range of numbers per prefix from the server (32 at first, more when they are used
quickly) and hands them out without another request until the range runs out. Many clients
can do this at the same time without ever producing the same id.

The store sets this up when it is created. When it closes, it gives the numbers it didn't use
back to the server, so the next range continues where this one stopped:

```rust
{{#include ../../examples/src/conventions.rs:hilo}}
```

`identity_parts_separator` changes the separator between the prefix and the number (default
`/`). `store.hilo_id_generator()` also generates numbers per collection, type or entity, ids
for a collection or a type (`generate_document_id_for_collection`,
`generate_document_id_for_type`), and both for other databases than the default one.

### Your own ids

`register_id_convention` decides the ids of one type. Other types keep using HiLo:

```rust
{{#include ../../examples/src/conventions.rs:id_conventions}}
```

The closure returns a future that can't borrow the entity, so copy what the id needs first.
To replace HiLo for every type, set `async_document_id_generator`; the store then has no HiLo
generator, and `store.hilo_id_generator()` returns an error.

## Sharing documents with .NET

The C# client writes the .NET type of each document into its `Raven-Clr-Type` metadata, and
uses it to pick a type when it loads documents of several types from one collection. This
client writes `Raven-Rust-Type` with the Rust type name instead. For documents that a C#
application reads too, register the .NET type name, and the client writes `Raven-Clr-Type`:

```rust
{{#include ../../examples/src/conventions.rs:dotnet_interop}}
```

C# also names JSON properties in PascalCase. Add `#[serde(rename_all = "PascalCase")]` to
types that both applications use, so the property names match.
