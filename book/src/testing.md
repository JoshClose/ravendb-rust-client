# Testing your app

`ravendb-test-driver` runs tests against a real RavenDB server. Add it as a dev-dependency;
each test gets a database of its own, so tests don't see each other's documents and can run
in parallel.

## A fresh database per test

`ravendb_test_driver::database()` creates a new, empty database on the test server.

```rust
{{#include ../examples/src/testing.rs:test_with_database}}
```

A dropped database is deleted, even when the test panics. The driver lets at most four
database creations run at once, and retries one when a server that is still starting
answers `408 Request Timeout`, so a large suite can start all its tests together.

## The test driver

`TestDriver` is the Rust form of the C# client's `RavenTestDriver`: build one with the
hooks your tests share, then ask it for a document store connected to a database of its own.

```rust
{{#include ../examples/src/testing.rs:test_driver}}
```

The hooks run in this order for every store:

| Hook | Runs | C# `RavenTestDriver` |
|---|---|---|
| `database_prefix` | Names the database `<prefix>_<unique id>` (default `test`). | the calling method's name |
| `pre_configure_database` | Changes the database record before the database is created. | `PreConfigureDatabase` |
| `conventions` | Changes the store's conventions. The driver turns off the topology cache first. | `PreInitialize(store.Conventions)` |
| `pre_initialize` | Changes the store builder before the store is initialized. | `PreInitialize` |
| `import_dump` | Imports a `.ravendbdump` file into the new database. | `DatabaseDumpFilePath` |
| `setup_database` | Async; fills the database. An error fails `document_store` with `Error::Setup`. | `SetupDatabase` |

`DocumentStoreOptions::wait_for_indexing_timeout` then waits for the indexes to catch up,
as `GetDocumentStoreOptions.WaitForIndexingTimeout` does. `wait_for_indexing` waits on its
own: it fails with `Error::Timeout`, listing the indexing errors, when an index stays stale.

The store derefs to `DocumentStore`. Dropping it deletes its database (ignoring errors);
`close().await` closes the store, deletes the database and reports errors. While debugging, call
`wait_for_user_to_continue_the_test()` to open the database in the Studio and pause until
you create a document with the ID `Debug/Done`.

## Where the server comes from

- If `RAVENDB_TEST_URL` is set, the driver uses that server, for example one started with
  `cargo xtask test-server up` in this repository.
- Otherwise it starts a RavenDB container in Docker the first time a test needs one, from
  the image this release line is tested against, and removes it when the test process exits.
  `RAVENDB_TEST_IMAGE` picks another image. If Docker doesn't have the image yet, the driver
  pulls it, and tries again a few times when the registry can't be reached or refuses.

The server in the container reaches the machine that runs the tests at
`host.docker.internal`, on Linux as on Docker Desktop (the driver starts it with
`--add-host=host.docker.internal:host-gateway`). Tests can serve something the server calls,
such as a stand-in for an AI agent's model, on a port of their own. A container with a
published port is reached the same way: this project's CDC sink tests run PostgreSQL in one
and give the server `host.docker.internal` and that port as the source database.

`configure_server` replaces these defaults for the whole test process, like C#'s
`ConfigureServer`; it must run before the first test asks for the server.
`TestServerOptions` sets the image, the URL of a running server, the license and extra
server settings (passed to the container as `RAVEN_<setting>` variables).

```rust
{{#include ../examples/src/testing.rs:configure_server}}
```

`TestServer::start_with(options)` starts a dedicated server for one test instead of the
shared one.

Tests that need a server are usually marked `#[ignore = "requires a RavenDB server"]`, so a
plain `cargo test` runs without Docker and `cargo test -- --include-ignored` runs everything.

## Clusters and licensed features

`ravendb_test_driver::cluster()` starts a three-node cluster, with helpers to stop and start
nodes for failover tests. A cluster needs a RavenDB license; a free developer license works.
The driver reads it from `RAVEN_License` (the license JSON) or from the file named by
`RAVENDB_TEST_LICENSE_FILE`. Without a license, `cluster()` returns `None`, so tests can
skip themselves.

Some features (periodic backups, more than two revisions to keep, time-series rollups,
server-wide analyzers and sorters, revisions subscriptions, ...) refuse to run on an
unlicensed server. This repository's tests and samples for them are behind the test-only
`licensed-tests` features of `ravendb-client` and the docs samples, which have no effect on
the library:

```sh
cargo test --workspace -- --include-ignored    # any server
cargo test --workspace --features licensed-tests -- --include-ignored  # licensed server
```

CI turns the feature on when the `RAVEN_License` secret is available and warns when the
licensed tests were compiled out, as in pull requests from forks. Your own suite can do the
same with a feature of its own.
