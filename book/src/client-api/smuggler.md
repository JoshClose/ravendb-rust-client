# Export and import

The smuggler copies a database's data out of and into RavenDB: documents with their
attachments, counters, time series and revisions, plus indexes, identities, compare-exchange
values, subscriptions and the database record's settings. An export is a `.ravendbdump`
file, the format the Studio's *Export database* writes and the format of periodic backups.
It can also go to any writer, or straight into another database.

`store.smuggler()` returns a `DatabaseSmuggler` for the store's default database;
`for_database(name)` returns one for another database of the same server.

## Exporting

`export(options, path)` exports to a file, creating its folder if needed and replacing the
file if it exists:

```rust
{{#include ../../examples/src/smuggler.rs:export}}
```

`export` returns as soon as the server starts sending the export. The data is then written
to the file in the background. The returned `SmugglerOperation` follows the server
operation: `wait_for_completion()` returns once the server has finished and the whole export
is written. Its result is an `OperationResult`, and `as_smuggler()` gives the
`SmugglerResult` with what was exported (see [Results](#results)).

## Importing

`import(options, path)` uploads a `.ravendbdump` file. It returns once the file has been
uploaded, and `wait_for_completion()` returns once the server has imported it:

```rust
{{#include ../../examples/src/smuggler.rs:import}}
```

The target database must exist. An import adds to what the database already has, and
documents with the same id are replaced.

## Choosing what to move

`DatabaseSmugglerExportOptions` and `DatabaseSmugglerImportOptions` have the same settings,
as chained setters and public fields. `new()` gives the defaults:

| Setting | Default | What it does |
|---|---|---|
| `operate_on_types` | every kind but `TOMBSTONES` and `COMPARE_EXCHANGE_TOMBSTONES` | the kinds of items to move (`DatabaseItemType` flags) |
| `operate_on_database_record_types` | every part this client knows | the parts of the database record to move (`DatabaseRecordItemType` flags), when `operate_on_types` has `DATABASE_RECORD`; RavenDB 7.2 adds Snowflake, AI, GenAI, embeddings-generation, remote-attachments, schema-validation and CDC-sink parts |
| `collections` | empty (all) | export only the documents of these collections |
| `transform_script` | none | JavaScript run on each document; `this` is the document, and `throw 'skip'` leaves it out |
| `max_steps_for_transform_script` | 10,000 | the script's step limit per document |
| `include_expired` | true | include documents whose `@expires` time has passed |
| `include_artificial` | false | include the artificial documents of map-reduce indexes' output collections |
| `include_archived` | true | include archived documents |
| `remove_analyzers` | false | remove custom analyzers from index definitions |
| `encryption_key` | none | the key of an encrypted export or backup |
| `max_read_ops_per_second` | none | throttle reads on the source |
| `skip_corrupted_data` | false | skip documents the server can't read instead of failing |

Exports also have `compression_algorithm` (`ExportCompressionAlgorithm::Gzip` or `Zstd`;
by default the server chooses), and imports have `skip_revision_creation`, which keeps the
import from creating revisions of the documents it writes.

`DatabaseItemType` values combine with `|` and can be removed with `-`. An export of one
collection's documents with their attachments and counters, without one of their fields:

```rust
{{#include ../../examples/src/smuggler.rs:options}}
```

The same settings filter an import. A document the script skips is left out with its
attachments, counters, time series and revisions:

```rust
{{#include ../../examples/src/smuggler.rs:skip}}
```

## Writers and readers

`export_to_writer(options, writer)` writes the export to any `tokio::io::AsyncWrite`: a
socket, a compressed stream, an upload. The writer is flushed once the export is written,
then dropped; it isn't shut down. `import_from_reader(options, reader)` uploads from any
`AsyncRead`, and `import_from_stream(options, stream)` from a stream of `Bytes` chunks.
Neither holds the whole dump in memory.

To export into memory, pass one end of `tokio::io::duplex` and read the other end while the
export runs:

```rust
{{#include ../../examples/src/smuggler.rs:streams}}
```

## Database to database

`export_to_database(options, &target)` streams the export of one database into another,
without a file in between. The target is another `DatabaseSmuggler`, from the same store or
from a store for another server. The import uses the export's types, include options and
transform script, so a script runs on both sides. It returns the import operation once all the data has been
uploaded:

```rust
{{#include ../../examples/src/smuggler.rs:to_database}}
```

## Results

`wait_for_completion()` returns `Ok(Some(result))`, and `result.as_smuggler()` gives a
`SmugglerResult` with a count per kind of item: `documents`, `revision_documents`,
`tombstones`, `conflicts`, `identities`, `indexes`, `compare_exchange`, `counters`,
`time_series`, `subscriptions`, `database_record` and so on. Each count has `read_count`,
`errored_count`, `skipped` and `start_time`; documents and revisions also count their
`attachments` and the items `skipped_count` left out. `messages` is the operation's log,
including why items failed, and `elapsed` how long it took. The counts print as the server
logs them, such as `Read: 1,024. Size: 1.2 MBytes.`

Items that fail don't fail the operation: an import of counters whose documents don't exist
reports them in `counters.errored_count` and in `messages`. The operation fails as a whole
when the dump can't be read.

## Waiting, progress and cancelling

```rust
{{#include ../../examples/src/smuggler.rs:progress}}
```

- `on_progress(handler)` runs `handler` with the progress each time the client reads the
  operation's state, as `OperationProgress::Smuggler(progress)`. Short operations may finish
  before any progress is reported.
- `wait_for_completion_with_timeout(duration)` fails with `Error::Timeout` when the
  operation hasn't finished in time. The operation keeps running.
- `kill()` cancels the operation on the server.
- `id()` and `node_tag()` identify the server operation; `operation()` returns its
  `OperationHandle`.

A transfer that fails is returned by `wait_for_completion()`, and wins over the error of
the server operation it made fail: an export file that can't be written fails with
`Error::InvalidOperation` ("Cannot export to selected path …"). A file to import that
can't be opened fails `import` itself.

## Restoring a backup folder

A periodic backup writes a full backup, then incremental backups next to it.
`import_incremental(options, folder)` imports the folder's backup files in order: by
name, the full backup before the incremental ones of the same name, then by the time they
were written. Each file is imported once the previous one has completed. Every file but the
last also imports tombstones, so documents deleted between backups are deleted again; indexes
and subscriptions come from the last file only.

```rust
{{#include ../../examples/src/smuggler.rs:incremental}}
```

## Coming from C#

| C# | Rust |
|---|---|
| `store.Smuggler`, `Smuggler.ForDatabase(name)` | `store.smuggler()`, `smuggler.for_database(name)` |
| `ExportAsync(options, "file")` | `export(&options, "file")` |
| `ExportAsync(options, stream)` | `export_to_writer(&options, writer)` |
| `ExportAsync(options, otherSmuggler)` | `export_to_database(&options, &other)` |
| `ImportAsync(options, "file")`, `ImportAsync(options, stream)` | `import(&options, "file")`, `import_from_reader(&options, reader)` |
| `ImportIncrementalAsync(options, folder)` | `import_incremental(&options, folder)` |
| `Operation`, `WaitForCompletionAsync<SmugglerResult>()` | `SmugglerOperation`, `wait_for_completion()` then `as_smuggler()` |
| `DatabaseItemType.Documents \| DatabaseItemType.Indexes` | `DatabaseItemType::DOCUMENTS \| DatabaseItemType::INDEXES` |
| `new DatabaseSmugglerImportOptions(exportOptions)` | `DatabaseSmugglerImportOptions::from(&export_options)` |
