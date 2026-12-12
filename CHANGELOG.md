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
