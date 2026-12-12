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
- Ongoing tasks (Phase 7): periodic and one-time backups to every destination, restore,
  external and hub/sink pull replication, ETL to every 6.2 target (RavenDB, SQL, OLAP,
  Elasticsearch, Kafka, RabbitMQ, Azure Queue Storage), connection strings, queue sinks, and
  the operations that read, toggle and delete ongoing tasks. `DatabaseRecord` types its
  backup, replication, ETL, connection string and queue sink fields.
