# Server and cluster operations

These operations administer the server and the cluster rather than a database's documents.
Send them with `store.maintenance().server()`; the few that run against one database
(`Maintenance` in the table at the end) go through `store.maintenance()`. See
[Operations](operations.md) for how the executors work.

## Database state and records

Disable a database to take it offline (its record stays), and lock it against deletion:

```rust
{{#include ../../examples/src/server_operations.rs:state}}
```

`ToggleDatabasesStateOperation::many` and `SetDatabasesLockOperation::with_parameters` act
on several databases at once.

`UpdateDatabaseOperation` writes a whole record back. Pass the etag the record was read
with; if the record changed since, the server answers `Error::Concurrency`:

```rust
{{#include ../../examples/src/server_operations.rs:update_record}}
```

Other operations change one part of the record:

| Operation | Changes |
|---|---|
| `PutDatabaseSettingsOperation` (maintenance) | the database settings; they apply after the database reloads |
| `GetDatabaseSettingsOperation` (maintenance) | reads them |
| `UpdateDocumentsCompressionConfigurationOperation` (maintenance) | document compression |
| `ModifyConflictSolverOperation` | how replication conflicts are resolved |
| `ConfigureRevisionsForConflictsOperation` | revisions of conflicted documents |
| `UpdateUnusedDatabasesOperation` | database ids to drop from change vectors |
| `ConfigurePostgreSqlOperation` (maintenance) | the PostgreSQL protocol users |

## Database groups

A database lives on one or more nodes of the cluster, its database group. Add nodes, and
choose the order in which clients try the members:

```rust
{{#include ../../examples/src/server_operations.rs:database_group}}
```

- `AddDatabaseNodeOperation::new(db, None)` lets the server pick the node.
- `PromoteDatabaseNodeOperation` promotes a node that is still catching up.
- `ModifyDatabaseTopologyOperation` replaces the whole topology, and
  `SetDatabaseDynamicDistributionOperation` lets the cluster move the database between
  nodes on its own.
- `DeleteDatabasesOperation::new(db, true).from_node(tag)` removes the database from one node.

## Cluster nodes

The cluster commands add, remove, promote and demote nodes. They are internal in C#; here
they are public, and each is also a server operation:

```rust
{{#include ../../examples/src/server_operations.rs:cluster}}
```

| Command | Request |
|---|---|
| `AddClusterNodeCommand::new(url, tag, watcher)` | add a node (a watcher doesn't vote) |
| `RemoveClusterNodeCommand::new(tag)` | remove a node |
| `PromoteClusterNodeCommand::new(tag)` | make a watcher a member |
| `DemoteClusterNodeCommand::new(tag)` | make a member a watcher |
| `WaitForRaftIndexCommand::new(index)` | wait until a node applied a Raft index |
| `GetClusterTopologyCommand` | the cluster topology and the leader |

Run them on a request executor to target one node, as with any other command.

## Certificates

On a secured server, certificates decide who may do what. Generate one for an application
and connect with it:

```rust
{{#include ../../examples/src/server_operations.rs:certificates}}
```

- `CreateClientCertificateOperation` returns `CertificateRawData`: the zip archive the
  server generates. `files()` lists its entries; `certificate_pem()` joins the `.crt` and
  `.key` files for `Certificate::from_pem`. `.password(…)` protects the archive's `.pfx`.
- `PutClientCertificateOperation::from_pem` registers a certificate you already have (its
  public part only).
- `GetCertificatesOperation`, `GetCertificateOperation`, `GetCertificatesMetadataOperation`
  and `GetCertificateMetadataOperation` read the registered certificates;
  `EditClientCertificateOperation` changes the name, permissions or clearance, and
  `DeleteCertificateOperation` removes one. On RavenDB 7.2,
  `EditClientCertificateParameters::disabled(true)` turns a certificate off without removing
  it, and its single sign-on fields (`sso_identifiers`, `sso_server_public_key_pinning_hashes`,
  `allow_any_sso_server`) change only when set: `None` keeps what the server has, and an
  empty list clears it.
- `ReplaceClusterCertificateOperation` replaces the server certificate of the whole cluster.
- `PutSecretKeyCommand` stores the key of an encrypted database before you create it.

Permissions are `DatabaseAccess::{Read, ReadWrite, Admin}` per database. Clearances are
`SecurityClearance::{ClusterAdmin, ClusterNode, Operator, ValidUser, UnauthenticatedClients}`.

## Server-wide configuration

Logs and traffic watch:

```rust
{{#include ../../examples/src/server_operations.rs:traffic_watch}}
```

The logs of a RavenDB 7 server have a minimum level and filters, for the server logs, the
Microsoft logs and the admin logs the Studio streams. `GetLogsConfigurationOperation` reads
all of them; `SetLogsConfigurationOperation::logs`, `::microsoft_logs` and `::admin_logs`
change one, until the next restart unless `persist` is `true`:

```rust
{{#include ../../examples/src/server_operations.rs:logs}}
```

A server-wide connection string (RavenDB 7.2) is defined once and copied into the record
of every database not in its excluded databases, where tasks can use it:

```rust
{{#include ../../examples/src/server_operations.rs:server_wide_connection_string}}
```

`ServerWideConnectionString` holds any connection string type (`AnyConnectionString`).
`RemoveServerWideConnectionStringOperation` needs only the name and type of the connection
string. Server-wide connection strings need a license that includes them.

Server-wide tasks apply to every database, present and future, except the ones excluded:

```rust
{{#include ../../examples/src/server_operations.rs:server_wide_task}}
```

- `PutServerWideBackupConfigurationOperation` and its `Get` twins do the same for backups.
  A `ServerWideBackupConfiguration` is a `PeriodicBackupConfiguration` (see
  [Ongoing tasks](../ongoing-tasks.md#backups)) plus the excluded databases:
  `ServerWideBackupConfiguration::new(task).excluding(["Scratch"])`.
- `ToggleServerWideTaskStateOperation` disables or enables a task;
  `DeleteServerWideTaskOperation` removes it from every database.
- `PutServerWideClientConfigurationOperation` sets the client configuration of every
  database, and `PutServerWideAnalyzersOperation` and `PutServerWideSortersOperation` add
  analyzers (`AnalyzerDefinition`) and sorters (`SorterDefinition`) every index and query
  can use.

Server-wide tasks need a license that includes them; without one the server answers
`Error::LicenseLimit`.

## Coming from C#

| C# | Rust |
|---|---|
| `new ToggleDatabasesStateOperation("db", disable: true)` | `ToggleDatabasesStateOperation::new("db", true)` |
| `new UpdateDatabaseOperation(record, etag)` | `UpdateDatabaseOperation::new(record, etag)?` |
| `new ReorderDatabaseMembersOperation("db", order, fixedTopology: true)` | `ReorderDatabaseMembersOperation::with_fixed("db", order, true)?` |
| `new CreateClientCertificateOperation(name, permissions, clearance, password)` | `CreateClientCertificateOperation::new(name, permissions, clearance).password(password)` |
| `new PutClientCertificateOperation(name, x509, permissions, clearance)` | `PutClientCertificateOperation::from_pem(name, pem, permissions, clearance)?` |
| `new SetLogsConfigurationOperation(new SetLogsConfigurationOperation.LogsConfiguration(LogLevel.Info))` | `SetLogsConfigurationOperation::logs(SetLogsParameters::new(LogLevel::Info), false)` |
| `new PutServerWideConnectionStringOperation(new ServerWideConnectionString { ConnectionString = cs })` | `PutServerWideConnectionStringOperation::new(ServerWideConnectionString::new(cs))?` |
| `PutTrafficWatchConfigurationOperation.Parameters` | `TrafficWatchConfiguration` |
| internal `AddClusterNodeCommand` | public `AddClusterNodeCommand` |
