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
- The session (Phase 2): `#[derive(Document)]`, `store.open_session()`, `Doc<T>` handles
  with an identity map, `load` (includes, `load_many`, by prefix, conditional), `store`
  with HiLo and server-generated ids, `delete`, `save_changes` in one batch with
  optimistic concurrency and deferred commands, change tracking (dirty flags or full
  diff, `what_changed`), unknown-field preservation, the advanced operations (evict,
  refresh, exists, metadata, …) and the session events.
