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
