# Changelog

All notable changes to this release series are recorded here. Each entry names the
upstream RavenDB.Client version it is synced to. Release headings are
`## <crate version> (<date>)`; the release workflow publishes that section as the
GitHub Release notes.

## Unreleased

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
  server-wide backups, external replication, client configuration, analyzers and sorters;
  PostgreSQL integration, offline migration, compaction and OS information.
  `DatabaseRecord` is now fully typed, and `DatabaseRecordBuilder` covers indexes,
  analyzers, sorters, document settings, ongoing tasks and connection strings as C#'s does.
