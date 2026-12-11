# Testing your app

`ravendb-test-driver` runs tests against a real RavenDB server. Each call to
`ravendb_test_driver::database()` creates a new, empty database, so tests don't see each
other's documents and can run in parallel.

```rust
{{#include ../examples/src/testing.rs:test_with_database}}
```

## Where the server comes from

- If `RAVENDB_TEST_URL` is set, the driver uses that server, for example one started with
  `cargo xtask test-server up` in this repository.
- Otherwise it starts a RavenDB container in Docker the first time a test needs one, from
  the image this release line is tested against, and removes it when the test process exits.
  `RAVENDB_TEST_IMAGE` picks another image.

Tests that need a server are usually marked `#[ignore = "requires a RavenDB server"]`, so a
plain `cargo test` runs without Docker and `cargo test -- --include-ignored` runs everything.

## Clusters and licensed features

`ravendb_test_driver::cluster()` starts a three-node cluster, with helpers to stop and start
nodes for failover tests. A cluster needs a RavenDB license; a free developer license works.
The driver reads it from `RAVEN_License` (the license JSON) or from the file named by
`RAVENDB_TEST_LICENSE_FILE`. Without a license, `cluster()` returns `None`, so tests can
skip themselves.

The driver's API may still change: it is finalized, with the rest of the public test-driver
API, in Phase 8.
