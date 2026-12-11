# ADR-0004: Conventions and .NET interop

- **Status:** Accepted (recommended option, 2026-12-11)
- **Date:** 2026-12-11
- **Related:** PLAN.md §4.4, §4.5 item 4, Phase 1; ADR-0001

## Context

Rust applications will share databases with .NET applications, and users will move from the
C# client. Documents written by one client must look as if the other wrote them:

- **Collection names** come from the type name through
  `DocumentConventions.DefaultGetCollectionName`, which pluralizes with
  `Documents/Conventions/Inflector.cs` (`User` → `Users`, `Person` → `People`).
- **Ids** are `<collection>/<number>-<node tag>` from HiLo (`HiLoIdGenerator`,
  `MultiDatabaseHiLoIdGenerator`, `HiLoIdGeneratorBase`), with the separator and prefix rules
  from `DocumentConventions`. Ids ending in `|` or `/` ask the server to generate them.
- **Metadata** carries `@collection` and `Raven-Clr-Type`, the .NET type name that C# uses to
  pick a type when loading polymorphic documents.
- **Property names** are written as the .NET property names (PascalCase) by default.
- Conventions are frozen once the store is initialized.

A Rust-native pluralizer or id scheme would produce different collection names and ids, so
documents from the two clients would not mix.

## Options

### Option 1: Port the conventions exactly (recommended)

- Port `Inflector.cs` rule for rule, including its irregular and uncountable lists and any
  quirks, and the HiLo and id-generation logic.
- The collection name comes from the Rust type name (the last path segment, so `app::User`
  gives `Users`), overridable with `#[ravendb(collection = "...")]` or a conventions closure.
- `Raven-Rust-Type` metadata by default, holding the Rust type name. Conventions can write
  `Raven-Clr-Type` instead, with a user-supplied .NET type name per Rust type, for
  applications that share documents with .NET code.
- `DocumentConventions` is a builder; `DocumentStore::initialize` freezes it, as in C#.

Pros: interop by default; matches what .NET users expect. Cons: we inherit the inflector's
quirks, on purpose.

### Option 2: Use a pluralization crate and Rust-style defaults

Pros: less code. Cons: collection names differ from .NET for irregular words; mixed
applications break.

## Decision

Option 1.

## Consequences

- `Documents/Conventions`, `Documents/Identity` and the inflector are ported in Phase 1 with
  status `ported`, not adapted.
- Users who want .NET-compatible property names add `#[serde(rename_all = "PascalCase")]` to
  their types; the guide's "Coming from C#" page says so.
- Typed field paths (ADR-0002) and the identity derive must use the serialized names.

## Validation

- Unit tests for the inflector and id generation. Expected values come from running the C#
  client's own functions over a word list in a small .NET program and committing the output
  as a fixture, not from copying the AGPL C# tests.
- An integration test that stores documents with the C# client and loads them with the Rust
  client (and the reverse) once `tools/wire-diff` exists.

## Open questions

- Should `#[derive(Document)]` default to PascalCase serialization for interop, or leave
  naming to serde as written? The second is less surprising for Rust users.
- What `Raven-Rust-Type` should contain: `std::any::type_name` (unstable across compiler
  versions) or a name the derive generates.
- Whether to support loading polymorphic documents by metadata type at all, or leave the
  target type to the caller.
