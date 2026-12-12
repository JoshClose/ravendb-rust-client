# Changelog

All notable changes to this release series are recorded here. Each entry names the
upstream RavenDB.Client version it is synced to. Release headings are
`## <crate version> (<date>)`; the release workflow publishes that section as the
GitHub Release notes.

## Unreleased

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
  `DatabaseRecord` is typed except `SchemaValidation`, and `DatabaseRecordBuilder` covers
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
