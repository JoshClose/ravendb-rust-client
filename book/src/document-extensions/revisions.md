# Revisions

With revisions turned on for a collection, the server keeps a copy of a document each time
it changes, and one more when it is deleted. You can read those copies, put a document back
the way it was, and delete the copies you no longer want.

This page covers the operations and raw commands, then reading revisions and forcing new
ones through the session (`session.advanced().revisions()`, see
[In the session](#in-the-session)).

| Task | Rust | Executor |
|---|---|---|
| Configure revisions | `ConfigureRevisionsOperation` | `store.maintenance().send` |
| Configure the revisions-bin cleaner | `ConfigureRevisionsBinCleanerOperation` | `store.maintenance().send` |
| Read a document's revisions | `GetRevisionsOperation<T>` | `store.operations().send` |
| Read revisions by change vector or date | `GetRevisionsCommand` | `RequestExecutor::execute` |
| List the revisions bin | `GetRevisionsBinEntryCommand` | `RequestExecutor::execute` |
| Delete revisions | `DeleteRevisionsOperation` | `store.maintenance().send` |
| Revert documents | `RevertRevisionsByIdOperation` | `store.operations().send` |
| Apply the configuration to old revisions | `EnforceRevisionsConfigurationOperation` | `store.operations().start` |
| Move orphaned revisions into the bin | `AdoptOrphanedRevisionsOperation` | `store.operations().start` |
| Count revisions per collection | `GetCollectionRevisionsStatisticsOperation` | `store.maintenance().send` |

The operations are in `ravendb_client::documents::operations::revisions`, the commands in
`ravendb_client::documents::commands`.

## Configuration

A `RevisionsConfiguration` has an optional default, used for every collection it doesn't
name, and settings per collection. Each setting is a `RevisionsCollectionConfiguration`:

- `minimum_revisions_to_keep`: older revisions beyond this number are deleted when the
  document next changes. `None` keeps them all.
- `minimum_revision_age_to_keep`: revisions younger than this are kept regardless of the
  number.
- `disabled`: create no new revisions. Existing ones stay.
- `purge_on_delete`: delete a document's revisions together with the document, instead of
  keeping them in the revisions bin.
- `maximum_revisions_to_delete_upon_document_update`: limits how many old revisions one
  update deletes.

```rust
{{#include ../../examples/src/revisions.rs:configure}}
```

The operation replaces the whole configuration; send everything you want to keep.
Collection names are compared without regard to case, and the server refuses two names
that differ only in case.

Some configurations need a license; a server without one refuses them with
`Error::LicenseLimit`.

### The revisions bin

When a document with revisions is deleted (and `purge_on_delete` is off), its revisions
stay, and the deletion becomes one more revision. The revisions bin lists those deleted
documents. A cleaner removes old entries; configure it with
`ConfigureRevisionsBinCleanerOperation`:

```rust
{{#include ../../examples/src/revisions.rs:bin_cleaner}}
```

`RevisionsBinConfiguration::new()` starts from the server's defaults: enabled, entries kept
for 30 days, a run every 5 minutes.

## Reading revisions

`GetRevisionsOperation<T>` returns a page of a document's revisions, newest first, each
deserialized as `T`. Use `serde_json::Value` to get the raw documents with their
`@metadata`. `total_results` is the number of revisions the document has, which tells you
when to stop paging:

```rust
{{#include ../../examples/src/revisions.rs:get_revisions}}
```

For anything else, use `GetRevisionsCommand`. It reads revisions by document id (with paging),
by change vector, by several change vectors, or as of a date. Its result is a
`BlittableArrayResult` whose `results` are the raw revisions:

```rust
{{#include ../../examples/src/revisions.rs:commands}}
```

- `metadata_only(true)` returns each revision's `@metadata` without its content.
- A single change vector that matches nothing gives `None`. With several change vectors the
  results keep their order, and a change vector that matches nothing gives a `null` entry.

`GetRevisionsCommand::before(id, date)` returns the revision that was current at that date:

```rust
{{#include ../../examples/src/revisions.rs:before}}
```

`parse_date_time` reads .NET's round-trip format (`2026-01-31T12:00:00.1234567Z`, with or
without the fraction) into a `chrono::DateTime<Utc>`, which is what the date arguments of
this page take.

`GetRevisionsBinEntryCommand` lists the revisions bin, the last revision of each deleted
document:

```rust
{{#include ../../examples/src/revisions.rs:bin}}
```

## Deleting revisions

`DeleteRevisionsOperation` deletes all the revisions of some documents, only those created in
a date range, or, for one document, the revisions with given change vectors. It returns the
number it deleted:

```rust
{{#include ../../examples/src/revisions.rs:delete}}
```

`remove_force_created_revisions(true)` includes revisions created on demand rather than by
the configuration. The arguments are checked before anything is sent, as C# checks them, and
a bad combination fails with `Error::InvalidArgument`: no ids, an empty id, a range whose end
isn't after its start, or change vectors together with several ids or a range.

## Reverting documents

`RevertRevisionsByIdOperation` puts documents back the way they were in chosen revisions.
Pass one document and a change vector, or a map of ids to change vectors. The revert saves
the document again, so it creates a new revision.

```rust
{{#include ../../examples/src/revisions.rs:revert}}
```

## Applying the configuration to existing revisions

The configuration is applied to a document's revisions when the document changes. To apply
it to all existing revisions at once, for example after lowering
`minimum_revisions_to_keep`, start `EnforceRevisionsConfigurationOperation`. It runs on the
server in the background, like the other
[long-running operations](../client-api/operations.md#long-running-operations):

```rust
{{#include ../../examples/src/revisions.rs:enforce}}
```

A completed operation's result is an `OperationResult::Other`; convert it with
`EnforceConfigurationResult::try_from`. Besides `removed_revisions` it tells how many
documents and revisions were scanned, and where the run stopped. `collections` limits the run
to some collections, and `include_force_created` includes revisions created on demand.

`max_ops_per_second` throttles the run. Set it with the method of the same name, which
returns `Error::InvalidOperation` unless the value is positive (a value assigned to the field
directly is checked when the operation is sent):

```rust
{{#include ../../examples/src/revisions.rs:throttle}}
```

### Resuming a run

A run that was stopped can continue where it left off. Fill
`RevisionsOperationContinuationParameters` from the previous result: `last_processed_etags`
becomes `start_from_etags`, `etag_barriers_used` becomes `etag_barriers`, and `node_tags`
stays `node_tags`. Etags belong to one node, so the resumed run must go to the node that ran
the first one; when `node_tags` names a node for the database, the operation is sent there.

```rust
{{#include ../../examples/src/revisions.rs:resume}}
```

## Revisions per collection

`GetCollectionRevisionsStatisticsOperation` returns the database's number of revisions and
the number in each collection:

```rust
{{#include ../../examples/src/revisions.rs:collection_stats}}
```

The operations module re-exports it as
`ravendb_client::documents::operations::GetCollectionRevisionsStatisticsOperation`, next to
the other statistics operations.

## Orphaned revisions

Revisions of a deleted document that lack the final "deleted" revision are orphaned: they
don't show in the revisions bin. `AdoptOrphanedRevisionsOperation` finds them and adds that
revision, which moves them into the bin. It takes the same `collections` and continuation
parameters as the enforcement, and its result is an `AdoptOrphanedRevisionsResult`:

```rust
{{#include ../../examples/src/revisions.rs:adopt}}
```

## In the session

`session.advanced().revisions()` returns `RevisionsSessionOperations`. Its reads return
revisions as `Doc<T>` handles that the session tracks as read-only snapshots. You can read
their metadata with `metadata_for` and `change_vector_for`, but `save_changes` never writes
them. They don't replace the document's own entity in the session either: loading the
document still returns the current version.

| Method | Returns |
|---|---|
| `get_for::<T>(id)`, with `.start(n)` and `.page_size(n)` (0 and 25 by default) | `Vec<Doc<T>>`, newest first |
| `get_metadata_for(id)`, same paging | the `@metadata` of each revision |
| `get::<T>(change_vector)` | `Option<Doc<T>>` |
| `get_many::<T, _, _>(change_vectors)` | a map from change vector to `Option<Doc<T>>` |
| `get_before::<T>(id, date)` | the revision that was current at `date` |
| `get_count_for(id)` | the number of revisions, as `i64` |

```rust
{{#include ../../examples/src/revisions.rs:session_read}}
```

Each read is one request, counted against the session's request limit. A revision that a
load included (`include_revisions(path)` or `include_revisions_before(date)` on the load
builder) is served from the session without a request. Dates match to 100 nanoseconds, the
precision the server keeps.

### Forcing a revision

`force_revision_creation_for(&doc, ForceRevisionStrategy::Before)` makes the next
`save_changes` create a revision of the document as it was stored before the session's
changes. This works even when revisions aren't configured for its collection.
`force_revision_creation_for_id` does the same by document id, for a document the session
doesn't track:

```rust
{{#include ../../examples/src/revisions.rs:session_force}}
```

- The entity must be tracked, and the document must already exist on the server. A new
  document fails in `save_changes`, with the server's error.
- Asking twice for the same document with the same strategy is fine. Asking with a different
  strategy fails with `Error::InvalidOperation`.

### Lazily

`revisions().lazily()` returns `LazyRevisionsOperations`, with the same reads (except the
count). Each returns a `Lazy` that runs with the session's other lazy operations, all in one
request, when the first value is asked for:

```rust
{{#include ../../examples/src/revisions.rs:session_lazy}}
```

## Differences from C#

- C#'s constructor overloads become named constructors and builder methods:
  `GetRevisionsCommand::by_id`, `before`, `by_change_vector` and `by_change_vectors`;
  `DeleteRevisionsOperation::new` (several ids) or `for_document`, then `range` or
  `change_vectors`.
- Argument checks that C# makes in constructors happen when the operation is sent, with the
  same rules.
- `RevertRevisionsByIdOperation` compresses its request body according to the store's
  conventions; C# always compresses it.
- The results of the long-running operations are read with `TryFrom<OperationResult>`.
- In the session, C#'s `GetForAsync(id, start, pageSize)` becomes `get_for(id)` with
  `start` and `page_size` builder methods. `GetAsync(id, date)` becomes `get_before`, and
  `GetAsync(changeVectors)` becomes `get_many`. `ForceRevisionCreationFor(id)` becomes
  `force_revision_creation_for_id`, and its strategy is a required argument.
- A session with tracking off doesn't track the revisions it returns.
