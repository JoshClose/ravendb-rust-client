# Changelog

All notable changes to this release series are recorded here. Each entry names the
upstream RavenDB.Client version it is synced to. Release headings are
`## <crate version> (<date>)`; the release workflow publishes that section as the
GitHub Release notes.

## Unreleased

- `ravendb-test-driver` pulls a missing image (the server's or the reaper's) up to four times
  when the registry can't be reached or refuses the pull, instead of failing at once.

## 7.2.0-alpha.3 (2026-12-13)

The third pre-release of this line, published together with `6.2.0-alpha.2` from `v6.2`.
It closes the gaps that `PARITY.md` listed as `partial` and that were not deliberate
differences, merged forward from the `6.2.x` series and completed for 7.2, and it changes
parts of the `7.2.0-alpha.2` API (the entries marked **Breaking**). Synced to
RavenDB.Client 7.2.11. As with every pre-release, Cargo only picks it when the requirement
names it: `ravendb-client = "7.2.0-alpha.3"`.

- **Breaking:** session attachments are streamed. `attachments().store_stream` and
  `attachments().store_with_parameters` are no longer `async` and no longer read a stream
  into memory: the stream is read while `save_changes` sends the batch (the blocking
  `store_stream` needs `Read + Send + 'static`). `store`, `store_for` and
  `PutAttachmentCommandData::new` take bytes or a stream (`impl Into<AttachmentContent>`),
  and `CommandData::attachment_content` returns `Option<&AttachmentContent>` (`None` for
  content that is in remote storage). A stream is sent once: a batch can't be sent again
  after one of its streams was read, and a used stream is refused (in bulk insert too). The
  commands part of a multipart batch is compressed as the conventions say.
- AI conversations send their attachments the same way. `AiConversation::add_attachment`
  takes bytes or a stream (`impl Into<AttachmentContent>`), which is read while the turn is
  sent, and the JSON parts of a turn with attachments are compressed as the conventions
  say, as the C# client sends them. A turn can't be sent again after one of its streams
  was read.
- **Breaking:** the subscription worker's `on_established` event is named
  `on_established_subscription_connection`, as in C# and like the worker's other events.
- The `on_before_query` event on the store and the session (`BeforeQueryEvent`), which can
  change a query's customization before it is sent, its tag (`with_tag`) included;
  `advanced().store_identifier()`.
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
- Subscriptions: the `SubscriptionTryout` DTO; `SubscriptionWorker::on_closed`, which runs
  after the worker's status became `Stopped`; the store's request events now run for the
  sessions a batch opens; a worker no longer redirects to a node with recorded failures,
  and it acknowledges an empty batch with the previous batch's change vector, as C# does.
  `enable` and `disable` send `ToggleOngoingTaskStateOperation`.
- The blocking API has the same additions.

## 7.2.0-alpha.2 (2026-12-13)

The second pre-release of this line. It adds the two areas that were deferred at
`7.2.0-alpha.1`: conversations with AI agents, and the CDC sink operations that try a sink
out. Synced to RavenDB.Client 7.2.11. As with every pre-release, Cargo only picks it when
the requirement names it: `ravendb-client = "7.2.0-alpha.2"`.

- Conversations with AI agents. `store.ai().conversation(agent_id, conversation_id, …)`
  runs turns from a user prompt and returns typed answers (`run`, `run_with_schema`,
  `stream`, `stream_with_schema`). It answers the agent's actions through handlers or by
  hand (`required_actions`, `add_action_response`), and adds artificial actions and
  attachments. `conversation_messages` reads a conversation back. The operations
  underneath are `RunConversationOperation` and `GetConversationMessagesOperation`, and
  the blocking API has the same calls. Synced to RavenDB.Client 7.2.11.
- CDC sinks: the operations that try a sink out before it is added.
  `GetCdcSinkSchemaOperation` (`cdc_sink::schema`) reads the source database's tables,
  columns and keys, `TestCdcSinkMappingOperation` (`cdc_sink::test`) previews the documents
  a table's rows would become, and `VerifyCdcSinkOperation` runs a sink dry. They are
  `internal` in C# and public here. With them, every file of RavenDB.Client 7.2.11 is
  ported or accounted for (`PARITY.md`). Synced to RavenDB.Client 7.2.11.
- `ravendb-test-driver` starts server containers with
  `--add-host=host.docker.internal:host-gateway`, so a server reaches the host at
  `host.docker.internal` on Linux as on Docker Desktop.

## 7.2.0-alpha.1 (2026-12-12)

The first release from this branch, published together with `6.2.0-alpha.1` from `v6.2`.
Synced to RavenDB.Client 7.2.11. It is a pre-release: the API can still change before
`7.2.0`, which will be the baseline that `cargo-semver-checks` compares later 7.x releases
with. Cargo only picks it when the requirement names it: `ravendb-client = "7.2.0-alpha.1"`.

- Project scaffolding (Phase 0). Synced to RavenDB.Client 7.2.11.
- Transport and document store (Phase 1): `DocumentStore`, the request executor (topology
  discovery and refresh, failover, read and load balancing, the HTTP cache, compression,
  client configuration, TLS client certificates), `DocumentConventions` with the ported
  inflector, HiLo id generation, the raw document commands and batches, operation
  executors and handles, the database lifecycle operations, and the full error mapping.
  `ravendb-test-driver` can start a three-node cluster. Synced to RavenDB.Client 7.2.11,
  with its additions: zstd as the default compression, `optimistic_concurrency_mode` and
  `session_patch_behavior` conventions, remote attachment parameters, HiLo ids by
  collection and type, the AI and schema-validation errors, and the new license limits.
- Changes API (Phase 6): `store.changes(database)` with document, collection, prefix, index,
  operation, counter and time-series subscriptions as `Stream`s, reconnecting with C#'s
  back-off; operation handles wait for completion through it (`OperationStatusFetchMode`).
- Indexes (Phase 4): `IndexDefinition` with field options, spatial and analyzer settings,
  configuration, additional sources and assemblies; map, multi-map, map-reduce, JavaScript,
  counters and time-series indexes through the `IndexCreationTask` trait and
  `IndexCreation::create_indexes`; every index operation (put, get, delete, reset, enable,
  disable, start, stop, lock, priority, errors, statistics, performance, terms, has-changed).
  Synced to RavenDB.Client 7.2.11, with its additions: vector fields (`VectorOptions`,
  `AutoVectorOptions`, `VectorOptionsFactory`, `IndexDefinitionBuilder::vector`), schema
  definitions on index definitions, and `IndexCreation` without the one-by-one fallback.
- Document operations (Phase 4): attachments (streamed put and get, get many, head),
  compare exchange, counters, time series (get, ranges, statistics, batches, configuration,
  policies, value names), revisions (configuration, bin cleaner, get, delete, revert,
  enforce, adopt orphaned), expiration, refresh, data archival, transactions recording,
  essential, detailed and collection statistics, single-document and JSON patches, and the
  conflicts, document-size, collection-fields and preview commands. `DatabaseRecord` has
  typed revisions, time-series, expiration, refresh and data-archival configuration.
  Synced to RavenDB.Client 7.2.11, with its additions: remote attachments
  (`RemoteAttachmentsConfiguration` with S3 and Azure destinations, configure and get
  operations, typed `DatabaseRecord::remote_attachments`, remote parameters on puts and on
  attachment details, `StoreAttachmentParameters`, `count_of_remote_attachments`),
  `DeleteAttachmentsOperation`, `GetCollectionRevisionsStatisticsOperation`, and
  `max_ops_per_second` for enforcing the revisions configuration. Counter batches no longer
  send `FromEtl`, as 7.2 doesn't.
- The session (Phase 2): `#[derive(Document)]`, `store.open_session()`, `Doc<T>` handles
  with an identity map, `load` (includes, `load_many`, by prefix, conditional), `store`
  with HiLo and server-generated ids, `delete`, `save_changes` in one batch with
  optimistic concurrency and deferred commands, change tracking (dirty flags or full
  diff, `what_changed`), unknown-field preservation, the advanced operations (evict,
  refresh, exists, metadata, …) and the session events. Synced to RavenDB.Client 7.2.11,
  with its additions: `optimistic_concurrency_mode` in `SessionOptions` and on the session
  (`WritesAndReads` also checks the documents the session read, sent as a
  `BatchTrackChanges` command; not with no tracking or cluster-wide transactions), the
  session's boolean `use_optimistic_concurrency` deprecated in its favor, and
  `register_for_concurrency_check`.
- Session features (Phase 2): lazy operations (`advanced().lazily()`, every queued load in
  one multi-get, `eagerly()`); counter, time-series, compare-exchange and revision includes
  (`IncludeBuilder`); the patch helpers in `advanced()` (`patch`, `increment`,
  `add_or_patch`, arrays and dictionaries); aggressive caching
  (`store.aggressively_cache_for`, task-local scopes, invalidation through the Changes API);
  attachments and revisions in the session (`advanced().attachments()`,
  `advanced().revisions()`); `session.counters_for(id)`; `session.time_series_for(id, name)`
  with typed values (`#[derive(TimeSeriesValues)]`), rollups and incremental time series;
  cluster-wide transactions with compare-exchange values
  (`advanced().cluster_transaction()`); `tracked_entities()` and `external_state()`.
  Sessions take the conventions' `disable_atomic_document_writes_in_cluster_wide_transaction`.
  Synced to RavenDB.Client 7.2.11, with its additions: the patch helpers send JSON Patch
  commands where they fit (`session_patch_behavior`, JSON Patch by default) and quote
  dictionary keys in JavaScript patches; `attachments().store_with_parameters` with
  `StoreAttachmentParameters` (remote parameters); and `WritesAndReads` keeps checking the
  documents the session read across patches, attachments, counters, time series and forced
  revisions. As the Node.js client does, a document the session patches, or whose
  attachments or counters it changes, is checked with its new change vector afterwards.
- Bulk insert, streaming, export/import and subscriptions (Phase 6): `store.bulk_insert()`
  with counters, time series and attachments in the same stream; `advanced().stream()`,
  `stream_starting_with`, `stream_query` and `load_into_stream`, with statistics before the
  first result; `store.smuggler()` export and import (files or streams, incremental
  imports, database-to-database); data subscriptions over RavenDB's TCP protocol (TLS
  included) with `store.subscriptions()` (create, update, enable, disable, drop, delete,
  state) and workers for documents and revisions, with batches tracked by sessions
  (ADR-0011). Synced to RavenDB.Client 7.2.11, with its additions: bulk inserts compress
  with the `Fastest` level by default, and their attachments take remote parameters;
  streamed queries send their `tag`; the database record parts 7.2 added (Snowflake, AI,
  GenAI, embeddings generation, remote attachments, schema validation, CDC sinks) in the
  smuggler's flags, defaults and progress; the subscription worker's `status()` and
  `on_state_changed` (`SubscriptionWorkerState`, `SubscriptionWorkerStatus`), with
  `on_established` public; batch sessions with `WritesAndReads` check the batch's
  documents; and the 7.2 replication TCP versions.
- Ongoing tasks (Phase 7): periodic and one-time backups to every destination, restore,
  external and hub/sink pull replication, ETL to RavenDB, SQL, OLAP, Elasticsearch and
  queues, connection strings, queue sinks, and the operations that read, toggle and delete
  ongoing tasks. `DatabaseRecord` types its backup, replication, ETL, connection string,
  queue sink, CDC sink and AI fields. Synced to RavenDB.Client 7.2.11, with its additions:
  Snowflake ETL and connection strings; the Amazon SQS and Azure Service Bus brokers (Service
  Bus as a queue sink source, with `AzureServiceBusSinkSource`); CDC sinks
  (`documents::operations::cdc_sink`: configuration, add and update, task information); AI
  integrations (`documents::operations::ai`): AI connection strings for every provider,
  embeddings generation and GenAI tasks with `StartingPointChangeVector`, AI agent
  configuration and its operations, and `store.ai()` for agents; `UpdateEtlOperation::
  reset_transformations`; `skip_overwrite_if_unchanged` for Raven ETL;
  `disable_checksum_validation` for S3 backups; and the connection strings' `UsedBy`. Not
  yet: conversations with AI agents, and the CDC sink schema and test operations.
- Server and cluster operations (Phase 5): database state, lock mode, record updates,
  settings, document compression, conflict solver and conflict revisions; database groups
  (add, promote, reorder nodes, topology, dynamic distribution) and the cluster node
  commands; sharding (`DatabaseRecordBuilder::sharded`, `maintenance().for_shard`, prefixed
  sharding, adding shards, orchestrator topology); certificates; logs and traffic watch;
  server-wide backups, external replication, client and Studio configuration, analyzers and
  sorters; PostgreSQL integration, offline migration, compaction and OS information.
  `DatabaseRecord` is typed (its `SchemaValidation` since Phase 8), and `DatabaseRecordBuilder` covers
  indexes, analyzers, sorters, document settings, ongoing tasks and connection strings as
  C#'s does. Synced to RavenDB.Client 7.2.11, with its changes: the RavenDB 7 logging
  configuration (`LogLevel`, `LogFilter`, and the server, Microsoft and admin logs);
  server-wide connection strings (`server_wide::operations::connection_strings`); disabled
  certificates and the single sign-on fields of certificates and certificate edits;
  `DatabaseInfo::tasks_errors`; the builder's Snowflake and AI entry points; and
  `RemoteAttachmentsS3Settings::storage_class` as an `S3StorageClass`.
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
  Synced to RavenDB.Client 7.2.11, with its query features: vector search
  (`vector_search`, `vector_search_with` and `documents::queries::vector`, with
  `vector_quantizer`); query tags (`with_tag` on queries, raw queries and customizations,
  sent by the query command and lazy queries); `NullsOrdering` (`nulls` after an ordering);
  and server-side `now()` and `today()` (`MethodCall::now`, `now_with_offset`, `today`,
  with `where_greater_than_method` and the other comparisons).
- Blocking API (Phase 8): the `blocking` cargo feature adds `ravendb_client::blocking`, the
  same API with synchronous methods on a Tokio runtime each store owns, like
  `reqwest::blocking` (ADR-0013). Builders finish with `wait()`, queries with their
  terminal methods, and streams are iterators. The Changes API offers iterators and
  callbacks on a thread of their own; subscription workers run a synchronous processor on a
  thread of their own. Blocking calls panic inside a Tokio runtime. `store.as_async()` and
  `store.block_on(…)` reach the parts of the async API without a blocking form (the
  smuggler, raw commands). Synced to RavenDB.Client 7.2.11, with its APIs wrapped:
  `store.ai()` (AI agents), vector search, query tags, `nulls` and the server-side date
  comparisons on queries, `optimistic_concurrency_mode` and `register_for_concurrency_check`
  on sessions, remote attachment parameters for session and bulk-insert attachments, and the
  subscription worker's `status` and `on_state_changed`.
- Typed operation results (Phase 8): backups report `OperationResult::Backup` and
  `OperationResult::ShardedBackup` (and the matching progress variants) with the smuggler
  counts typed (`result.smuggler.documents.read_count`, `snapshot_backup`); restores report
  `OperationResult::Restore` with `RestoreResult` and `RestoreProgress`; and
  `BulkOperationResult::details` holds `BulkOperationDetails` (`PatchDetails`,
  `DeleteDetails`) instead of JSON. `BackupResult::from_operation_result` reads the new
  variant, so code matching `OperationResult::Other` for backups and restores needs updating.
  Schema validations report `OperationResult::ValidateSchema`.
- Smaller Phase 8 changes: the `sharding_batch_behavior` convention (C#'s
  `Conventions.Sharding.BatchBehavior`), which sessions use unless their options set
  `sharded_batch_behavior`; `EssentialIndexInformation` types its lock mode, priority, type and
  source type with the `documents::indexes` enums, as `IndexInformation` does; a session
  opened from a subscription batch holds the batch's included counters and time series, as
  C#'s `LoadDataToSession` does; saving a document that a cluster-wide transaction wrote
  sends that transaction's index (`Known-Raft-Index`), as C#'s `UpdateEntityDocumentInfo`
  does, so the server applies the transaction first (of a change vector joined with `|`, the
  last part is read, as in 7.2).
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
  database distribution, revisions subscriptions; on 7.2 also schema validation
  configurations, AI agents and GenAI tasks, enabling a CDC sink and remote attachments) are
  behind the test-only `licensed-tests`
  features of `ravendb-client` and `ravendb-book-examples`, which have no effect on the
  library (`cargo test --workspace --features licensed-tests`). CI enables them when the
  `RAVEN_License` secret is available and warns when the licensed tests were compiled out;
  the nightly `licensed` job runs the whole suite with them on each line's server.
- Embedded server (Phase 8): the new `ravendb-embedded` crate, ported from `Raven.Embedded`.
  `EmbeddedServer::start` downloads the official, self-contained RavenDB package for this
  platform (once per version, into the user cache directory or `server_directory`), runs
  it with `RavenServerRunner`'s settings, and returns once it listens; `document_store`
  creates databases on it; `restart`, `stop`, `on_process_exited` and
  `open_studio_in_browser` complete the API. It downloads RavenDB 7.2.11 by default
  (`SERVER_VERSION`, moved by `cargo xtask upstream bump`). RavenDB 7.2 removed the obsolete
  `AcceptEula`, so this line has no `ServerOptions::accept_eula`; use
  `LicensingOptions::eula_accepted`.
- Schema validation and vectors (Phase 8, RavenDB 7.2):
  `documents::operations::schema_validation` (`ConfigureSchemaValidationOperation`,
  `GetSchemaValidationConfigurationOperation`, and `StartSchemaValidationOperation`, which
  completes with a `ValidateSchemaResult`), with `DatabaseRecord::schema_validation` typed as
  `SchemaValidationConfiguration`; and `documents::RavenVector`, an embedding the server
  stores as a vector (`{"@vector": [...]}`), which vector searches accept as a value.
  Synced to RavenDB.Client 7.2.11.
