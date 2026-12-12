# Operations

An operation is a ready-made request: it builds the command, sends it through the right
request executor and returns a typed result. The store gives you one executor per level:

| Executor | Reaches | Trait | C# |
|---|---|---|---|
| `store.operations()` | the documents of a database | `Operation` | `IOperation<T>` |
| `store.maintenance()` | a database's administration (statistics, identities, …) | `MaintenanceOperation` | `IMaintenanceOperation<T>` |
| `store.maintenance().server()` | the server or cluster (databases, versions, …) | `ServerOperation` | `IServerOperation<T>` |

Each executor has two ways to run an operation:

- `send(op).await` returns the operation's result.
- `start(op).await` is for long-running operations. The server answers at once with an
  operation id, and you get an `OperationHandle` to wait on. C# overloads `Send` for
  this; Rust has a separate method.

> **Status.** The executors, operation handles, statistics, identities, delete and patch by
> query, and database create, read, list and delete work. Index operations are on the
> [Indexes](../querying/indexes.md) page, the other maintenance operations on
> [Document operations](document-operations.md), the ongoing tasks on
> [Ongoing tasks](../ongoing-tasks.md), and server and cluster operations on
> [their own page](server-operations.md).

## Database operations

Maintenance operations go to the store's default database:

```rust
{{#include ../../examples/src/operations.rs:statistics}}
```

`for_database` returns an executor for another database. It shares the store's request
executors, so it costs nothing to create:

```rust
{{#include ../../examples/src/operations.rs:for_database}}
```

`store.operations().for_database(name)` works the same way.

### Identities

Identities are the counters behind ids such as `orders|`, which the server turns into
`orders/1`, `orders/2`, and so on. You can read them, take the next value, or move them:

```rust
{{#include ../../examples/src/operations.rs:identities}}
```

Identity names are listed with the separator the server appends (`orders|`).

## Long-running operations

Deleting or patching many documents runs on the server in the background. `start` returns
an `OperationHandle` as soon as the server accepts the operation:

```rust
{{#include ../../examples/src/operations.rs:long_running}}
```

- `wait_for_completion()` waits until the operation completes, then returns its result.
  `wait_for_completion_with_timeout(duration)` stops waiting with `Error::Timeout` after
  `duration`; the operation itself keeps running.
- An operation that fails on the server returns the server's error, mapped like any other
  error (a failing patch script gives `Error::JavaScript`, for example).
- A canceled operation returns `Error::OperationCanceled`.
- `kill()` asks the server to stop the operation.
- `on_progress(handler)` calls `handler` with each progress report the handle receives.
- The handle follows the operation on the node that runs it (`node_tag()`), through the
  [Changes API](changes.md#node-specific-changes-and-operations), as C# does. It polls the
  state every second when the WebSocket can't connect, or when the
  `operation_status_fetch_mode` convention is `OperationStatusFetchMode::Polling`.

### Queries with parameters and options

`DeleteByQueryOperation` and `PatchByQueryOperation` take RQL text or an `IndexQuery`
with parameters. `QueryOperationOptions` controls how the server runs them:

```rust
{{#include ../../examples/src/operations.rs:patch_by_query}}
```

| Option | Effect |
|---|---|
| `allow_stale` | Run on a stale index instead of failing |
| `stale_timeout` | How long to wait for the index to catch up first |
| `max_ops_per_second` | Throttle the operation (must be greater than 0) |
| `retrieve_details` | List each affected document in the result's `details` (`BulkOperationDetails::Patch` or `::Delete`) |
| `index_patch_options` | Wait for indexes to catch up after the changes |

To write the query with the [query builder](../querying/querying.md), pass its
`index_query()?` (C#'s `GetIndexQuery()`). The C# overloads that take a LINQ expression
aren't ported.

```rust
{{#include ../../examples/src/operations.rs:by_query_builder}}
```

## Server operations

### Create a database

`CreateDatabaseOperation::new` takes a `DatabaseRecord` or a `DatabaseRecordBuilder`. The
builder covers what C#'s does: topology, settings, indexes, analyzers and sorters,
revisions, expiration, refresh and time-series settings, ongoing tasks and connection
strings, client and Studio configuration, and integrations.

```rust
{{#include ../../examples/src/operations.rs:create_database}}
```

- The replication factor is the topology's (1 when there is none).
  `CreateDatabaseOperation::with_replication_factor(record, n)` sets it directly.
- Database names are checked before anything is sent.
- `GetDatabaseRecordOperation` returns `None` when the database doesn't exist. The record
  comes with its etag.

`DatabaseRecord` types every field (indexes, revisions, ETL, backups, sharding, …) and
serializes them in the same order as C#, so a record read from the server can be written
back unchanged.

### Delete a database

```rust
{{#include ../../examples/src/operations.rs:delete_database}}
```

- `hard_delete` also removes the files from disk.
- `from_node(tag)` deletes the database from one node only.
- `DeleteDatabasesOperation::with_parameters` deletes several databases at once.
- `DeleteDatabasesOperation::for_shard` deletes a shard of a sharded database from a node.

`GetDatabaseNamesOperation` lists database names a page at a time.

### Target a node

Server operations go through the store's cluster request executor, which picks a node
(the server forwards what only the leader can do). `for_node(tag)` sends them to one node
instead. It fails if the tag isn't in the cluster
topology; tags are case-insensitive.

```rust
{{#include ../../examples/src/operations.rs:for_node}}
```

`CompactDatabaseOperation` is a long-running server operation: start it with
`store.maintenance().server().start(…)` and wait on the handle.

## Coming from C#

| C# | Rust |
|---|---|
| `store.Operations.Send(op)` | `store.operations().send(op).await` |
| `store.Operations.Send(op)` returning `Operation` | `store.operations().start(op).await` |
| `operation.WaitForCompletion(timeout)` | `handle.wait_for_completion_with_timeout(timeout).await` |
| `store.Maintenance.ForDatabase(name)` | `store.maintenance().for_database(name)` |
| `store.Maintenance.Server.ForNode(tag)` | `store.maintenance().server().for_node(tag).await` |
| `new CreateDatabaseOperation(b => b.Regular("db")…)` | `CreateDatabaseOperation::new(DatabaseRecordBuilder::regular("db")?…)` |
| `new DeleteDatabasesOperation("db", true, "A", timeout)` | `DeleteDatabasesOperation::new("db", true).from_node("A").time_to_wait_for_confirmation(timeout)` |
