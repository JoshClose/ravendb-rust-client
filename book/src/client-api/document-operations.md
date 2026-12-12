# Document operations

These operations work on a database's documents without a session: statistics, patches,
and the settings that make the server change documents on its own (expiration, refresh,
archiving). Send them through `store.operations()` or `store.maintenance()` as the
[Operations](operations.md) page explains. Attachments, counters, time series and revisions
have their own pages under [Document extensions](../document-extensions.md), and compare
exchange has [its own page](../compare-exchange.md).

## Statistics

Three levels of statistics are available, from cheapest to most detailed:

| Operation | Returns | Includes |
|---|---|---|
| `GetEssentialStatisticsOperation` | `EssentialDatabaseStatistics` | counts of documents, revisions, attachments, counters, time series segments, conflicts, tombstones and the indexes |
| `GetStatisticsOperation` | `DatabaseStatistics` | the counts, plus etags, sizes, the database id and change vector |
| `GetDetailedStatisticsOperation` | `DetailedDatabaseStatistics` | `DatabaseStatistics` (it dereferences to it), plus identities, compare exchange entries and deleted time series ranges |

`GetCollectionStatisticsOperation` counts the documents of each collection, and
`GetDetailedCollectionStatisticsOperation` adds each collection's sizes:

```rust
{{#include ../../examples/src/document_operations.rs:statistics}}
```

## Patching a document

`PatchOperation` runs a JavaScript patch on one document. The script sees the document as
`this` and its arguments as `args`. `patch_if_missing` gives a second script that runs
when the document doesn't exist, creating it:

```rust
{{#include ../../examples/src/document_operations.rs:patch}}
```

There are three ways to send a patch:

- `send_patch(op)` returns the `PatchStatus`: `Patched`, `Created`, `NotModified` (the
  script changed nothing) or `DocumentDoesNotExist`.
- `send_patch_for::<T>(op)` also returns the patched document, deserialized as `T`.
- `send(op)` returns the full `PatchResult` (status, documents, change vector, collection,
  last modified), or `None` when the document doesn't exist or nothing changed.

```rust
{{#include ../../examples/src/document_operations.rs:patch_document}}
```

`change_vector(cv)` patches only if the document's change vector is `cv`; otherwise the
server fails with `Error::Concurrency`. With `skip_patch_if_change_vector_mismatch(true)`
the server skips the patch instead. It answers a skipped patch with `304 Not Modified`, so
`send_patch` reports `NotModified`, as the C# client does.

### Testing a patch

`test(true)` runs the patch without saving the change. `return_debug_information(true)`
returns the original document and what the script printed with `output(...)`:

```rust
{{#include ../../examples/src/document_operations.rs:patch_debug}}
```

To patch many documents, use `PatchByQueryOperation` (see
[Long-running operations](operations.md#long-running-operations)).

## JSON patch

`JsonPatchOperation` applies an RFC 6902 patch (`add`, `remove`, `replace`, `move`,
`copy`, `test`) built with `JsonPatchDocument`. Paths are JSON pointers, so `/` and `~` in
property names are written `~1` and `~0`:

```rust
{{#include ../../examples/src/document_operations.rs:json_patch}}
```

## Expiration, refresh and archiving

The server can act on documents when a time in their metadata passes:

| Metadata | Configured with | The server |
|---|---|---|
| `@expires` | `ConfigureExpirationOperation` | deletes the document |
| `@refresh` | `ConfigureRefreshOperation` | removes `@refresh`, which updates the document (and triggers subscriptions, ETL and replication) |
| `@archive-at` | `ConfigureDataArchivalOperation` | archives the document |

Each configuration has `disabled`, how often the server checks (in seconds) and the most
documents it handles per run. Times are UTC strings in RavenDB's format, as
`ravendb_client::serde::format_date_time` writes them:

```rust
{{#include ../../examples/src/document_operations.rs:expiration}}
```

The configurations are part of the database record (`DatabaseRecord::expiration`,
`refresh` and `data_archival`); read them back with `serde_json::from_value`. Archived
documents are skipped by indexes and subscriptions unless their
`ArchivedDataProcessingBehavior` says otherwise.

## Recording transactions

For diagnosing a problem, the server can record a database's write transactions to a file
on the server (gzip-compressed JSON), and replay a recording into another database:

```rust
{{#include ../../examples/src/document_operations.rs:recording}}
```

`ReplayTransactionsRecordingOperation` uploads a recording: from memory (`new(bytes, id)`),
which can be retried on another node, or from a stream or reader (`from_stream`,
`from_reader`), which is read once while it is sent. The operation id comes from
`GetNextOperationIdCommand` and lets you kill a replay that runs too long.

## Schema validation

RavenDB 7.2 can check documents against a JSON schema per collection. Once
`ConfigureSchemaValidationOperation` sets the schemas, the server refuses writes that break
them with `Error::SchemaValidation`; `StartSchemaValidationOperation` checks the documents
already stored, in a background operation whose result lists the invalid ones:

```rust
{{#include ../../examples/src/document_operations.rs:schema_validation}}
```

`GetSchemaValidationConfigurationOperation` reads the schemas back, and they are part of the
database record (`DatabaseRecord::schema_validation`). Collection names match ignoring case.
Each `SchemaDefinition` can be `disabled`, and `StartSchemaValidationParameters` can cap the
documents checked and the errors returned, or start from an etag. Configuring schemas needs
a license that includes the feature.

## Other commands

A few commands have no operation. Run them with `store.request_executor(None)?.execute(&mut
command, None)`:

| Command | Returns |
|---|---|
| `GetConflictsCommand::new(id)` | the conflicting versions of a document |
| `GetDocumentSizeCommand::new(id)` | the size of a stored document (`None` if it doesn't exist) |
| `GetCollectionFieldsCommand::new(collection, prefix)` | the field names of a collection's documents (the Studio's view) |
| `PreviewCollectionCommand::new(collection)` | a preview of a collection's documents (the Studio's view) |
| `GetNextServerOperationIdCommand::new()` | an id for a server-wide operation |
