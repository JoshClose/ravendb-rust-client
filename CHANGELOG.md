# Changelog

All notable changes to this release series are recorded here. Each entry names the
upstream RavenDB.Client version it is synced to. Release headings are
`## <crate version> (<date>)`; the release workflow publishes that section as the
GitHub Release notes.

## Unreleased

- `ravendb-test-driver` pulls a missing image (the server's or the reaper's) up to four times
  when the registry can't be reached or refuses the pull, instead of failing at once.

## 6.2.0-alpha.2 (2026-12-13)

The second pre-release of this line, published together with `7.2.0-alpha.3` from `v7.2`.
It closes the gaps that `PARITY.md` listed as `partial` and that were not deliberate
differences, and it changes parts of the `6.2.0-alpha.1` API (the entries marked
**Breaking**). Synced to RavenDB.Client 6.2.24. As with every pre-release, Cargo only
picks it when the requirement names it: `ravendb-client = "6.2.0-alpha.2"`.

- **Breaking:** session attachments are streamed. `attachments().store_stream` is no longer
  `async` and no longer reads the stream into memory: the stream is read while
  `save_changes` sends the batch (the blocking form needs `Read + Send + 'static`). `store`,
  `store_for` and `PutAttachmentCommandData::new` take bytes or a stream
  (`impl Into<AttachmentContent>`), and `CommandData::attachment_content` returns
  `Option<&AttachmentContent>`. A stream is sent once: a batch can't be sent again after one
  of its streams was read, and a used stream is refused (in bulk insert too). The commands
  part of a multipart batch is compressed as the conventions say.
- **Breaking:** the subscription worker's `on_established` event is named
  `on_established_subscription_connection`, as in C# and like the worker's other events.
- The `on_before_query` event on the store and the session (`BeforeQueryEvent`), which can
  change a query's customization before it is sent; `advanced().store_identifier()`.
- `CommandData::on_before_save_changes`, so a custom deferred command gets the call the
  built-in ones get. A deferred `DeletePrefixedCommandData` now raises `on_before_delete`.
- Time series are streamed entry by entry: `stream()` on the session's time-series handles
  (plain, typed, incremental and rollup) reads one document's series, and
  `stream_time_series()` on `DocumentQuery` and `RawDocumentQuery` reads the series of each
  query result. The typed query results `TypedTimeSeriesRawResult`,
  `TypedTimeSeriesAggregationResult` and `TypedTimeSeriesRangeAggregation` are new.
- Bulk insert has the typed time-series writer: `typed_time_series_for::<V>(id, name)`.
- Document metadata: the `MetadataExt` trait gives every metadata map the typed getters
  (`get_string`, `get_object`, `get_objects`, …), and `MetadataDictionary` changes nested
  objects in place (`get_object_mut`, `get_objects_mut`). `MetadataDictionary::clear` now
  keeps the reserved keys (`@collection`, `@id`, …) as C# does; an `insert` of the same
  value and a `remove` of a missing key no longer count as changes.
- Subscriptions: the `SubscriptionTryout` DTO; `SubscriptionWorker::on_closed`; the store's
  request events now run for the sessions a batch opens; a worker no longer redirects to a
  node with recorded failures, and it acknowledges an empty batch with the previous batch's
  change vector, as C# does. `enable` and `disable` send `ToggleOngoingTaskStateOperation`.
- The blocking API has the same additions.
- `ravendb-test-driver` starts server containers with
  `--add-host=host.docker.internal:host-gateway`, so a server reaches the host at
  `host.docker.internal` on Linux as on Docker Desktop.

## 6.2.0-alpha.1 (2026-12-12)

The first release from this branch, published together with `7.2.0-alpha.1` from `v7.2`.
Synced to RavenDB.Client 6.2.24. It is a pre-release: the API can still change before
`6.2.0`, which will be the baseline that `cargo-semver-checks` compares later 6.x releases
with. Cargo only picks it when the requirement names it: `ravendb-client = "6.2.0-alpha.1"`.

- Project scaffolding (Phase 0). Synced to RavenDB.Client 6.2.24.
- Transport and document store (Phase 1): `DocumentStore`, the request executor (topology
  discovery and refresh, failover, read and load balancing, the HTTP cache, compression,
  client configuration, TLS client certificates), `DocumentConventions` with the ported
  inflector, HiLo id generation, the raw document commands and batches, operation
  executors and handles, the database lifecycle operations, and the full error mapping.
  `ravendb-test-driver` can start a three-node cluster.
- Changes API (Phase 6): `store.changes(database)` with document, collection, prefix, index,
  operation, counter and time-series subscriptions as `Stream`s, reconnecting with C#'s
  back-off; operation handles wait for completion through it (`OperationStatusFetchMode`).
- Indexes (Phase 4): `IndexDefinition` with field options, spatial and analyzer settings,
  configuration, additional sources and assemblies; map, multi-map, map-reduce, JavaScript,
  counters and time-series indexes through the `IndexCreationTask` trait and
  `IndexCreation::create_indexes`; every index operation (put, get, delete, reset, enable,
  disable, start, stop, lock, priority, errors, statistics, performance, terms, has-changed).
- Document operations (Phase 4): attachments (streamed put and get, get many, head),
  compare exchange, counters, time series (get, ranges, statistics, batches, configuration,
  policies, value names), revisions (configuration, bin cleaner, get, delete, revert,
  enforce, adopt orphaned), expiration, refresh, data archival, transactions recording,
  essential, detailed and collection statistics, single-document and JSON patches, and the
  conflicts, document-size, collection-fields and preview commands. `DatabaseRecord` has
  typed revisions, time-series, expiration, refresh and data-archival configuration.
- The session (Phase 2): `#[derive(Document)]`, `store.open_session()`, `Doc<T>` handles
  with an identity map, `load` (includes, `load_many`, by prefix, conditional), `store`
  with HiLo and server-generated ids, `delete`, `save_changes` in one batch with
  optimistic concurrency and deferred commands, change tracking (dirty flags or full
  diff, `what_changed`), unknown-field preservation, the advanced operations (evict,
  refresh, exists, metadata, …) and the session events.
- Session features (Phase 2): lazy operations (`advanced().lazily()`, every queued load in
  one multi-get, `eagerly()`); counter, time-series, compare-exchange and revision includes
  (`IncludeBuilder`); the patch helpers in `advanced()` (`patch`, `increment`,
  `add_or_patch`, arrays and dictionaries); aggressive caching
  (`store.aggressively_cache_for`, task-local scopes, invalidation through the Changes API);
  attachments and revisions in the session (`advanced().attachments()`,
  `advanced().revisions()`); `session.counters_for(id)`; `session.time_series_for(id, name)`
  with typed values (`#[derive(TimeSeriesValues)]`), rollups and incremental time series;
  cluster-wide transactions with compare-exchange values
  (`advanced().cluster_transaction()`). Sessions take the conventions'
  `disable_atomic_document_writes_in_cluster_wide_transaction`.
- Bulk insert, streaming, export/import and subscriptions (Phase 6): `store.bulk_insert()`
  with counters, time series and attachments in the same stream; `advanced().stream()`,
  `stream_starting_with`, `stream_query` and `load_into_stream`, with statistics before the
  first result; `store.smuggler()` export and import (files or streams, incremental
  imports, database-to-database); data subscriptions over RavenDB's TCP protocol (TLS
  included) with `store.subscriptions()` (create, update, enable, disable, drop, delete,
  state) and workers for documents and revisions, with batches tracked by sessions
  (ADR-0011).
- Ongoing tasks (Phase 7): periodic and one-time backups to every destination, restore,
  external and hub/sink pull replication, ETL to every 6.2 target (RavenDB, SQL, OLAP,
  Elasticsearch, Kafka, RabbitMQ, Azure Queue Storage), connection strings, queue sinks, and
  the operations that read, toggle and delete ongoing tasks. `DatabaseRecord` types its
  backup, replication, ETL, connection string and queue sink fields.
- Server and cluster operations (Phase 5): database state, lock mode, record updates,
  settings, document compression, conflict solver and conflict revisions; database groups
  (add, promote, reorder nodes, topology, dynamic distribution) and the cluster node
  commands; sharding (`DatabaseRecordBuilder::sharded`, `maintenance().for_shard`, prefixed
  sharding, adding shards, orchestrator topology); certificates; logs and traffic watch;
  server-wide backups, external replication, client and Studio configuration, analyzers and
  sorters; PostgreSQL integration, offline migration, compaction and OS information.
  `DatabaseRecord` is now fully typed, and `DatabaseRecordBuilder` covers indexes,
  analyzers, sorters, document settings, ongoing tasks and connection strings as C#'s does.
- Queries (Phase 3): `session.query::<T>()`, `query_index`, `query_index_type` and
  `raw_query` build RQL byte for byte as C#'s `DocumentQuery` does (checked against cases
  generated with the C# client); conditions, full-text search, subclauses, ordering,
  paging, `distinct`, includes, projections (`select_fields`, `project_into`, JavaScript
  functions), group-by queries, filters, statistics, timings, explanations, highlighting,
  `wait_for_non_stale_results` and the terminals (`first`, `single`, `count`, `any`, …);
  facets (`aggregate_by`, `aggregate_using`), suggestions, spatial queries, more like this,
  time-series projections (`select_time_series`) and the sharded query context. Lazy
  queries (`lazily`, `count_lazily`, `long_count_lazily`, lazy facets and suggestions),
  query includes of counters, time series, compare exchange values and revisions
  (`with_includes`), streaming through the query builder (`stream`, `stream_into`,
  `after_stream_executed`, time-series query streams), and the database-level sorter and
  analyzer operations (`PutSortersOperation`, `PutAnalyzersOperation` and their deletes).
- Blocking API (Phase 8): the `blocking` cargo feature adds `ravendb_client::blocking`, the
  same API with synchronous methods on a Tokio runtime each store owns, like
  `reqwest::blocking` (ADR-0013). Builders finish with `wait()`, queries with their
  terminal methods, and streams are iterators. The Changes API offers iterators and
  callbacks on a thread of their own; subscription workers run a synchronous processor on a
  thread of their own. Blocking calls panic inside a Tokio runtime. `store.as_async()` and
  `store.block_on(…)` reach the parts of the async API without a blocking form (the
  smuggler, raw commands).
- Typed operation results (Phase 8): backups report `OperationResult::Backup` and
  `OperationResult::ShardedBackup` (and the matching progress variants) with the smuggler
  counts typed (`result.smuggler.documents.read_count`, `snapshot_backup`); restores report
  `OperationResult::Restore` with `RestoreResult` and `RestoreProgress`; and
  `BulkOperationResult::details` holds `BulkOperationDetails` (`PatchDetails`,
  `DeleteDetails`) instead of JSON. `BackupResult::from_operation_result` reads the new
  variant, so code matching `OperationResult::Other` for backups and restores needs updating.
- Smaller Phase 8 changes: the `sharding_batch_behavior` convention (C#'s
  `Conventions.Sharding.BatchBehavior`), which sessions use unless their options set
  `sharded_batch_behavior`; `EssentialIndexInformation` types its lock mode, priority, type and
  source type with the `documents::indexes` enums, as `IndexInformation` does; a session
  opened from a subscription batch holds the batch's included counters and time series, as
  C#'s `LoadDataToSession` does; saving a document that a cluster-wide transaction wrote
  sends that transaction's index (`Known-Raft-Index`), as C#'s `UpdateEntityDocumentInfo`
  does, so the server applies the transaction first.
- Test driver (Phase 8): `ravendb-test-driver` has a documented public API ported from
  `Raven.TestDriver`. `TestDriver` gives each test a `TestDocumentStore` on a database of
  its own, with hooks for the database prefix, the database record, conventions, the store
  builder, a dump to import and async setup; `wait_for_indexing` (also an option of
  `document_store_with`); `wait_for_user_to_continue_the_test`; and the database is deleted
  when the store is dropped or closed. `TestServerOptions` and `configure_server` set the
  image, an existing server's URL, the license and extra server settings.
  `ravendb_test_driver::database()` now limits concurrent database creation to four and
  retries the `408` a starting server answers, so tests no longer carry their own copy.
- Licensed tests (Phase 8): integration tests and docs samples that need a licensed server
  (periodic backups, more than two revisions to keep, a default revisions configuration,
  time-series rollups, server-wide analyzers, sorters and client configuration, dynamic
  database distribution, revisions subscriptions) are behind the test-only `licensed-tests`
  features of `ravendb-client` and `ravendb-book-examples`, which have no effect on the
  library (`cargo test --workspace --features licensed-tests`). CI enables them when the
  `RAVEN_License` secret is available and warns when the licensed tests were compiled out;
  the nightly `licensed` job runs the whole suite with them on each line's server.
- Embedded server (Phase 8): the new `ravendb-embedded` crate, ported from `Raven.Embedded`.
  `EmbeddedServer::start` downloads the official, self-contained RavenDB package for this
  platform (once per version, into the user cache directory or `server_directory`), runs
  it with `RavenServerRunner`'s settings, and returns once it listens; `document_store`
  creates databases on it; `restart`, `stop`, `on_process_exited` and
  `open_studio_in_browser` complete the API. It downloads RavenDB 6.2.24 by default
  (`SERVER_VERSION`, moved by `cargo xtask upstream bump`).
