# Ongoing tasks

Ongoing tasks are the database's background jobs: backups, replication to other databases,
ETL to other systems, and sinks that read messages or database changes into documents. All of them are
maintenance operations, so they go through `store.maintenance()` (see
[Operations](client-api/operations.md)), and they live in modules that follow the C#
namespaces:

| Module | Tasks | C# namespace |
|---|---|---|
| `documents::operations::backups` | periodic and one-time backups, backup status | `Raven.Client.Documents.Operations.Backups` |
| `server_wide::operations` (`RestoreBackupOperation`) | restore into a new database | `Raven.Client.ServerWide.Operations` |
| `documents::operations::replication` | external replication, hub and sink (pull) replication, hub access | `…Operations.Replication` |
| `documents::operations::etl` | Raven, SQL, OLAP, Elasticsearch, Snowflake and queue (Kafka, RabbitMQ, Azure Queue Storage, Amazon SQS) ETL | `…Operations.ETL` |
| `documents::operations::queue_sink` | Kafka, RabbitMQ and Azure Service Bus sinks | `…Operations.QueueSink` |
| `documents::operations::cdc_sink` | CDC sinks from PostgreSQL, SQL Server or MySQL | `…Operations.CdcSink` |
| `documents::operations::ai` | embeddings generation and GenAI tasks (see [AI integrations](ai.md)) | `…Operations.AI` |
| `documents::operations::connection_strings` | the connection strings tasks use | `…Operations.ConnectionStrings` |
| `documents::operations::ongoing_tasks` | read, enable, disable and delete any task | `…Operations.OngoingTasks` |

Snowflake ETL, the Amazon SQS and Azure Service Bus brokers, CDC sinks and the AI tasks
are new in RavenDB 7.2 and exist only in the `7.2.x` series. Server-wide backup and
replication tasks (`ServerWide.Operations.OngoingTasks`) are on the
[Server and cluster operations](client-api/server-operations.md) page.

> **Licenses.** Most tasks need a license. Without one, the server answers with
> `Error::LicenseLimit`, which names the limit in `limit_type`. A server without a license
> still runs local backups and restores.

## Backups

A periodic backup task backs the database up on a cron schedule. `BackupConfiguration`
holds what to back up and where to; `PeriodicBackupConfiguration` adds the schedule:

```rust
{{#include ../examples/src/ongoing_tasks.rs:periodic_backup}}
```

- `BackupType::Backup` writes the documents as JSON. `BackupType::Snapshot` copies the
  database files, including indexes, and needs a license.
- Besides `LocalSettings`, a configuration can upload to S3 (`S3Settings`), Azure
  (`AzureSettings`), Google Cloud (`GoogleCloudSettings`), Glacier (`GlacierSettings`) and
  FTP (`FtpSettings`). Each can take its credentials from a script
  (`GetBackupConfigurationScript`) instead of storing them.
- Paths and folders are on the server, not on your machine.
- `StartBackupOperation` runs the task now. It's a long-running operation, so use `start`
  and wait on the handle. `DelayBackupOperation` postpones a backup that is running.

A one-time backup doesn't need a task. Restoring creates a new database from a backup
folder, and is a server operation:

```rust
{{#include ../examples/src/ongoing_tasks.rs:backup_and_restore}}
```

A backup's result is `OperationResult::Backup` with a `BackupResult`: where each
destination's files went (`local_backup`, `s3_backup`, …) and, in `smuggler`, the counts of
what it wrote, as an export reports them. A restore's is `OperationResult::Restore` with a
`RestoreResult`.

To restore from the cloud, pass a `RestoreFromS3Configuration`,
`RestoreFromAzureConfiguration` or `RestoreFromGoogleCloudConfiguration` instead.
`RestoreBackupOperation::new` takes any of them.

## Connection strings and replication

A task that writes to another database or system names a connection string rather than
holding the address itself. There's one connection string type per target:
`RavenConnectionString`, `SqlConnectionString`, `OlapConnectionString`,
`ElasticSearchConnectionString`, `QueueConnectionString` and, with RavenDB 7.2,
`SnowflakeConnectionString` and `AiConnectionString`. External replication copies
every document to another RavenDB database:

```rust
{{#include ../examples/src/ongoing_tasks.rs:external_replication}}
```

Updating a task uses the same operation: read the task, change it, send it back with its
`task_id` set.

Pull replication goes the other way: the source defines a hub
(`PutPullReplicationAsHubOperation`), and each destination adds a sink that connects to it
(`UpdatePullReplicationAsSinkOperation`). On a secured server, the hub grants access per
sink certificate with `RegisterReplicationHubAccessOperation`.

Connection strings come back from `GetConnectionStringsOperation`, either all of them or
one by name and type:

```rust
{{#include ../examples/src/ongoing_tasks.rs:connection_strings}}
```

Passwords, keys and other secrets in connection strings and backup settings print as `***`
in `Debug` output, so logging a configuration is safe. They are still sent to the server and
serialized in full.

## ETL

An ETL task runs a JavaScript transformation over a collection and loads the result into
the target. `Transformation` holds the script, and each target has its configuration type
(`RavenEtlConfiguration`, `SqlEtlConfiguration`, `OlapEtlConfiguration`,
`ElasticSearchEtlConfiguration`, `QueueEtlConfiguration`, and `SnowflakeEtlConfiguration` with
RavenDB 7.2). `AddEtlOperation` takes any of
them:

```rust
{{#include ../examples/src/ongoing_tasks.rs:raven_etl}}
```

`UpdateEtlOperation` replaces a task's configuration, and `ResetEtlOperation` makes a
transformation start over from the first document. With RavenDB 7.2,
`UpdateEtlOperation::reset_transformations` does both in one request.

A queue sink is the reverse of queue ETL: it reads messages from Kafka, RabbitMQ or (7.2)
Azure Service Bus and runs a script that stores them as documents. Add one with
`AddQueueSinkOperation` and a `QueueSinkConfiguration`. For Service Bus,
`AzureServiceBusSinkSource` builds the entries of a script's `queues`: a queue name, or a
topic and subscription.

## CDC sinks

A CDC sink (RavenDB 7.2) follows the change stream of a relational database and writes the
rows of the tables you map as documents, through a SQL connection string. Child tables can
be embedded in their parent's documents (`embedded_tables`) or referenced by id
(`linked_tables`):

```rust
{{#include ../examples/src/ongoing_tasks.rs:cdc_sink}}
```

`UpdateCdcSinkOperation` replaces a sink's configuration.

### Trying a sink out first

Three operations help before a sink is added. None of them saves anything, and they work
through a connection string that isn't saved in the database yet:

- `GetCdcSinkSchemaOperation` (in `cdc_sink::schema`) reads the source's tables: columns
  with their types, primary keys, foreign keys, and whether a sink can capture them. Each
  column carries a suggested type, `Json` for JSON columns and `Attachment` for binary ones.
- `TestCdcSinkMappingOperation` (in `cdc_sink::test`) previews a table's mapping. The server
  reads the table's first rows, or one row by its primary key, and returns the documents
  they would become, with the table's patch applied and the patch's `output()` lines. Run it
  as a delete (`TestCdcSinkOperation::Delete`) to see what a deleted row would do.
- `VerifyCdcSinkOperation` is a dry run. The server reads one row of every table the way a
  running sink would, and removes what it set up at the source for the run.

This sample builds a sink for one table from what the source reports, then previews and
dry-runs it:

```rust
{{#include ../examples/src/ongoing_tasks.rs:cdc_sink_plan}}
```

A request the server can't serve comes back as a result, not as an error: an unreachable
source or an unknown connection string is in the schema's or the preview's `errors`, and a
failed dry run has `success` set to `false` and the reason in `error`. A row whose patch
throws has its own `error`, and the other rows are still returned. The preview covers a
table's own rows only; embedded and linked tables are left out, with a warning.

Differences from C#, where these operations are `internal` (RavenDB's Studio uses the
endpoints): they are public here, and the request classes are builder methods on the
operations. RavenDB 7.2.11 runs a dry run only through a connection sent with the request,
so give `VerifyCdcSinkOperation` its `connection`; the other two also take the name of a
saved connection string.

## Managing tasks

`GetOngoingTaskInfoOperation` reads any task by id or by name, with the state, the node
running it and type-specific details. `ToggleOngoingTaskStateOperation` disables and
enables a task, and `DeleteOngoingTaskOperation` removes it:

```rust
{{#include ../examples/src/ongoing_tasks.rs:manage_tasks}}
```

C# returns a base class (`OngoingTask`) that you cast to the task type. In Rust it's the
`OngoingTask` enum, with one variant per type. Each variant's struct dereferences to the
shared fields (`OngoingTaskCommon`), and the enum has accessors for them (`task_id()`,
`task_state()`, …).

Hubs are the exception: read a hub with `GetPullReplicationTasksInfoOperation`, which also
lists the sinks connected to it. `GetOngoingTaskInfoOperation::new` refuses
`OngoingTaskType::PullReplicationAsHub`, as C# does.

The database record also holds every task, typed. `GetDatabaseRecordOperation` returns them
in `periodic_backups`, `external_replications`, `raven_etls` and the other task fields.
A new database can start with its tasks: `DatabaseRecordBuilder` adds them to the record
it builds (C#'s `WithEtls`, `WithBackups`, `WithReplication` and `WithConnectionStrings`
become `add_raven_etl`, `add_periodic_backup`, `add_external_replication`,
`add_raven_connection_string` and their siblings):

```rust
{{#include ../examples/src/ongoing_tasks.rs:record_builder}}
```

## Differences from C#

- `TimeSpan` properties such as `DelayReplicationFor` are `std::time::Duration`; the
  remaining time of a backup that is late (`NextBackup::time_span`) can be negative, so it's
  a `chrono::TimeDelta`.
- Flags enums (`PullReplicationMode`, `PreventDeletionsMode`) are structs with constants
  that combine with `|`: `PullReplicationMode::HUB_TO_SINK | PullReplicationMode::SINK_TO_HUB`.
- Operations whose C# constructor validates its arguments return a `Result` from `new`
  (`ExternalReplication::new`, `BackupOperation::new`, …), so a mistake fails before
  anything is sent.
