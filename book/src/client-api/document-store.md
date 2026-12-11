# Document store

A `DocumentStore` is the entry point of the client. It holds the server URLs, the default
database, the conventions and the client certificate, and it keeps one request executor
per database. Create one store per application and share it: it is cheap to clone, and
every clone uses the same connections and caches.

> **Phase 1 status.** The store, the request executor (failover across a cluster, topology
> refresh, read and load balancing, client configuration from the server, TLS), raw
> commands and the database operations work. Sessions arrive in Phase 2.

## Create a store

```rust
{{#include ../../examples/src/document_store.rs:create_store}}
```

- `urls` lists one or more nodes of the cluster. All must use the same scheme.
- `database` sets the default database. It is optional; without it, use `for_database` or
  pass a database name explicitly.
- `conventions` is optional. `DocumentConventions::builder()` starts from the same defaults
  as the C# client; see [Conventions](conventions.md).
- `certificate` takes a client certificate for a secured server; see
  [Security and certificates](security.md).

`initialize` validates the URLs and returns the store. It doesn't need a Tokio runtime and
doesn't contact the server. The client fetches the topology with the first request, so a
server that is down shows up as an error from that request.

## Send raw commands

Until sessions arrive, the request executor runs commands directly. Each command builds
one HTTP request and parses its response; `into_result` hands back what it read.

```rust
{{#include ../../examples/src/document_store.rs:raw_commands}}
```

Responses to reads carry an ETag. The executor keeps them in an HTTP cache, sends the ETag
back with the next identical request, and replays the cached body when the server answers
`304 Not Modified`.

## Run operations

`store.operations()` sends operations to the default database, `store.maintenance()` sends
maintenance operations, and `store.maintenance().server()` sends server-wide operations
such as creating, listing and deleting databases. Each has `for_database(name)` to target
another database.

```rust
{{#include ../../examples/src/document_store.rs:server_operations}}
```

## Errors

Every call returns `ravendb_client::Result<T>`. Server errors map to the variants of
`ravendb_client::Error` that correspond to the C# exception types, for example
`Error::DatabaseDoesNotExist` or `Error::Concurrency`.

## Close the store

`store.close().await` marks the store as closed and releases its request executors. Later
calls on the store fail with `Error::InvalidOperation`.
