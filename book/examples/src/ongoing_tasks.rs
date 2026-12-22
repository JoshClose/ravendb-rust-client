//! Samples for the "Ongoing tasks" page (`book/src/ongoing-tasks.md`).

// ANCHOR: periodic_backup
use ravendb_client::documents::operations::backups::{
    BackupConfiguration, BackupType, GetPeriodicBackupStatusOperation, PeriodicBackupConfiguration,
    RetentionPolicy, StartBackupOperation, UpdatePeriodicBackupOperation,
};
use ravendb_client::prelude::*;
use std::time::Duration;

/// Adds a nightly backup task to a folder on the server, runs a full backup now and returns
/// the task's id.
pub async fn add_nightly_backup(store: &DocumentStore, folder: &str) -> Result<i64> {
    let mut configuration = PeriodicBackupConfiguration::new(
        "nightly",
        BackupConfiguration::local(BackupType::Backup, folder),
    );
    configuration.full_backup_frequency = Some("0 2 * * *".into()); // cron, server time
    configuration.incremental_backup_frequency = Some("0 * * * *".into());
    // Keep backups for a week.
    configuration.retention_policy = Some(RetentionPolicy::new(Duration::from_secs(7 * 86_400)));
    let task_id = store
        .maintenance()
        .send(UpdatePeriodicBackupOperation::new(configuration))
        .await?
        .task_id;

    // Run a full backup now instead of waiting for 2 AM.
    store
        .maintenance()
        .start(StartBackupOperation::new(true, task_id))
        .await?
        .wait_for_completion_with_timeout(Duration::from_secs(60))
        .await?;

    let status = store
        .maintenance()
        .send(GetPeriodicBackupStatusOperation::new(task_id))
        .await?
        .status
        .expect("the task has run");
    println!("last full backup: {:?}", status.last_full_backup);
    Ok(task_id)
}
// ANCHOR_END: periodic_backup

// ANCHOR: backup_and_restore
use ravendb_client::documents::operations::OperationResult;
use ravendb_client::documents::operations::backups::{BackupOperation, RestoreBackupConfiguration};
use ravendb_client::server_wide::operations::RestoreBackupOperation;

/// Backs the database up once, without a task, and restores the backup as a new database.
pub async fn copy_through_a_backup(store: &DocumentStore, folder: &str, copy: &str) -> Result<()> {
    let result = store
        .maintenance()
        .start(BackupOperation::new(BackupConfiguration::local(
            BackupType::Backup,
            folder,
        ))?)
        .await?
        .wait_for_completion_with_timeout(Duration::from_secs(60))
        .await?
        .expect("a backup has a result");
    let OperationResult::Backup(backup) = result else {
        panic!("not a backup result: {result:?}");
    };
    println!(
        "backed up {} documents",
        backup.smuggler.documents.read_count
    );
    // Each backup goes to its own subfolder.
    let directory = backup
        .local_backup
        .backup_directory
        .expect("a local backup has a directory");

    let restored = store
        .maintenance()
        .server()
        .start(RestoreBackupOperation::new(
            RestoreBackupConfiguration::new(copy, format!("{folder}/{directory}")),
        ))
        .await?
        .wait_for_completion_with_timeout(Duration::from_secs(60))
        .await?;
    if let Some(OperationResult::Restore(restore)) = restored {
        println!(
            "restored {} documents",
            restore.smuggler.documents.read_count
        );
    }
    Ok(())
}
// ANCHOR_END: backup_and_restore

// ANCHOR: external_replication
use ravendb_client::documents::operations::connection_strings::PutConnectionStringOperation;
use ravendb_client::documents::operations::etl::RavenConnectionString;
use ravendb_client::documents::operations::replication::{
    ExternalReplication, UpdateExternalReplicationOperation,
};

/// Replicates the store's database to `database` on the servers at `urls`.
pub async fn replicate_to(store: &DocumentStore, database: &str, urls: &[&str]) -> Result<i64> {
    // Tasks that reach another database name a connection string, not the database itself.
    let connection_string =
        RavenConnectionString::new("backup-site", database, urls.iter().copied());
    store
        .maintenance()
        .send(PutConnectionStringOperation::new(connection_string))
        .await?;

    let mut replication = ExternalReplication::new(database, "backup-site")?;
    replication.name = Some("to the backup site".into());
    // Hold changes back for five minutes, to undo mistakes on the destination.
    replication.delay_replication_for = Duration::from_secs(300);
    let result = store
        .maintenance()
        .send(UpdateExternalReplicationOperation::new(replication))
        .await?;
    Ok(result.task_id)
}
// ANCHOR_END: external_replication

// ANCHOR: raven_etl
use ravendb_client::documents::operations::etl::{
    AddEtlOperation, RavenEtlConfiguration, Transformation,
};

/// Sends a trimmed copy of each employee to the database behind the `backup-site`
/// connection string. Returns `None` when the server's license has no ETL.
pub async fn add_employee_etl(store: &DocumentStore) -> Result<Option<i64>> {
    let script = Transformation::new(
        "Names",
        "loadToPeople({ Name: this.FirstName + ' ' + this.LastName })",
        ["Employees"],
    );
    let etl = RavenEtlConfiguration::new("employees to people", "backup-site", [script]);
    match store.maintenance().send(AddEtlOperation::new(etl)).await {
        Ok(result) => Ok(Some(result.task_id)),
        Err(Error::LicenseLimit { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}
// ANCHOR_END: raven_etl

// ANCHOR: manage_tasks
use ravendb_client::documents::operations::ongoing_tasks::{
    DeleteOngoingTaskOperation, GetOngoingTaskInfoOperation, OngoingTask, OngoingTaskState,
    OngoingTaskType, ToggleOngoingTaskStateOperation,
};

/// Pauses the backup task named `name`, prints what the server reports about it, and then
/// deletes it.
pub async fn pause_and_remove_backup(store: &DocumentStore, name: &str) -> Result<()> {
    let maintenance = store.maintenance();
    let Some(task) = maintenance
        .send(GetOngoingTaskInfoOperation::by_name(
            name,
            OngoingTaskType::Backup,
        ))
        .await?
    else {
        return Ok(()); // no such task
    };
    let task_id = task.task_id();

    maintenance
        .send(ToggleOngoingTaskStateOperation::new(
            task_id,
            OngoingTaskType::Backup,
            true, // disable
        ))
        .await?;

    // The result is an enum with one variant per task type.
    if let Some(OngoingTask::Backup(backup)) = maintenance
        .send(GetOngoingTaskInfoOperation::new(
            task_id,
            OngoingTaskType::Backup,
        )?)
        .await?
    {
        assert_eq!(backup.task_state, OngoingTaskState::Disabled);
        println!(
            "{:?} backs up to {:?}, next run {:?}",
            backup.task_name, backup.backup_destinations, backup.next_backup
        );
    }

    maintenance
        .send(DeleteOngoingTaskOperation::new(
            task_id,
            OngoingTaskType::Backup,
        ))
        .await?;
    Ok(())
}
// ANCHOR_END: manage_tasks

// ANCHOR: connection_strings
use ravendb_client::documents::operations::connection_strings::{
    ConnectionStringType, GetConnectionStringsOperation,
};

/// Lists the names of the database's RavenDB connection strings, and reads one by name.
pub async fn raven_connection_strings(store: &DocumentStore) -> Result<Vec<String>> {
    let all = store
        .maintenance()
        .send(GetConnectionStringsOperation::new())
        .await?;
    let one = store
        .maintenance()
        .send(GetConnectionStringsOperation::by_name(
            "backup-site",
            ConnectionStringType::Raven,
        ))
        .await?;
    // Debug output never shows secrets such as passwords and keys.
    println!("{one:?}");
    Ok(all.raven_connection_strings.into_keys().collect())
}
// ANCHOR_END: connection_strings

// ANCHOR: cdc_sink
use ravendb_client::documents::operations::cdc_sink::{
    AddCdcSinkOperation, CdcColumnMapping, CdcSinkConfiguration, CdcSinkTableConfig,
};
use ravendb_client::documents::operations::etl::sql::SqlConnectionString;

/// Keeps a `Customers` collection in step with the `customers` table of a PostgreSQL
/// database (RavenDB 7.2). Returns `None` when the server's license has no CDC sink.
pub async fn mirror_customers(store: &DocumentStore, postgres: &str) -> Result<Option<i64>> {
    store
        .maintenance()
        .send(PutConnectionStringOperation::new(SqlConnectionString::new(
            "crm", postgres, "Npgsql",
        )))
        .await?;

    // Rows of `customers`, keyed by `id`; each mapped column becomes a property.
    let mut table = CdcSinkTableConfig::new("Customers", "customers", ["id"]);
    table.columns = vec![
        CdcColumnMapping::new("id", "Id"),
        CdcColumnMapping::new("name", "Name"),
        CdcColumnMapping::new("email", "Email"),
    ];
    let sink = CdcSinkConfiguration::new("crm customers", "crm", [table]);
    assert!(sink.validate(true, None)?.is_empty());
    match store
        .maintenance()
        .send(AddCdcSinkOperation::new(sink))
        .await
    {
        Ok(result) => Ok(Some(result.task_id)),
        Err(Error::LicenseLimit { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}
// ANCHOR_END: cdc_sink

// ANCHOR: cdc_sink_plan
use ravendb_client::documents::operations::cdc_sink::schema::GetCdcSinkSchemaOperation;
use ravendb_client::documents::operations::cdc_sink::test::{
    TestCdcSinkMappingOperation, VerifyCdcSinkOperation,
};

/// Works a CDC sink for one table of `source` out from the table itself, and tries it
/// before anything is saved (RavenDB 7.2). Returns the sink when it would work.
pub async fn plan_sink(
    store: &DocumentStore,
    source: SqlConnectionString,
    table: &str,
    collection: &str,
) -> Result<Option<CdcSinkConfiguration>> {
    let maintenance = store.maintenance();

    // What the source has: its tables, with their columns and keys.
    let schema = maintenance
        .send(GetCdcSinkSchemaOperation::with_connection(source.clone()))
        .await?;
    let found = schema
        .tables
        .iter()
        .find(|t| t.source_table_name.as_deref() == Some(table));
    let Some(found) = found else {
        eprintln!(
            "no table named {table}; the server said {:?}",
            schema.errors
        );
        return Ok(None);
    };

    // A sink for that table: every column a sink can read, under its own name and stored
    // the way the server suggests (JSON columns as objects, binary ones as attachments).
    let mut mapped = CdcSinkTableConfig::new(collection, table, &found.primary_key_columns);
    mapped.source_table_schema = found.source_table_schema.clone();
    for column in found.columns.iter().filter(|c| c.is_cdc_capturable) {
        let name = column.name.clone().unwrap_or_default();
        let mut mapping = CdcColumnMapping::new(&name, &name);
        mapping.column_type = column.suggested_type.clone();
        mapped.columns.push(mapping);
    }
    let connection_name = source.name.clone().unwrap_or_default();
    let sink = CdcSinkConfiguration::new(format!("{table} sink"), connection_name, [mapped]);

    // The documents the table's first rows would become.
    let mut preview = TestCdcSinkMappingOperation::new(sink.clone(), table)
        .connection(source.clone())
        .max_rows(3);
    if let Some(schema) = &found.source_table_schema {
        preview = preview.source_table_schema(schema);
    }
    let preview = maintenance.send(preview).await?;
    for row in &preview.results {
        println!("{:?} would be {:?}", row.document_id, row.document);
    }

    // A dry run: the server reads the table the way the running sink would.
    let check = maintenance
        .send(VerifyCdcSinkOperation::new(sink.clone()).connection(source))
        .await?;
    Ok((preview.errors.is_empty() && check.success).then_some(sink))
}
// ANCHOR_END: cdc_sink_plan

// ANCHOR: record_builder
use ravendb_client::server_wide::operations::{CreateDatabaseOperation, DatabaseRecordBuilder};

/// A new database that starts with its connection string, external replication and nightly
/// backup in place.
pub fn create_with_tasks(name: &str, folder: &str) -> Result<CreateDatabaseOperation> {
    let mut nightly = PeriodicBackupConfiguration::new(
        "nightly",
        BackupConfiguration::local(BackupType::Backup, folder),
    );
    nightly.full_backup_frequency = Some("0 2 * * *".into());
    let record = DatabaseRecordBuilder::regular(name)?
        .add_raven_connection_string(RavenConnectionString::new(
            "backup-site",
            name,
            ["https://backup.example.com"],
        ))?
        .add_external_replication(ExternalReplication::new(name, "backup-site")?)
        .add_periodic_backup(nightly);
    CreateDatabaseOperation::new(record)
}
// ANCHOR_END: record_builder

/// The PostgreSQL container of ravendb-client's CDC sink tests, the source of the
/// `plan_sink` sample. Declared here, not in `mod tests`, so the path starts at `src/`.
#[cfg(test)]
#[path = "../../../crates/ravendb-client/tests/support/postgres.rs"]
mod postgres;

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::server_wide::operations::{
        DeleteDatabasesOperation, GetDatabaseRecordOperation,
    };

    #[test]
    fn invalid_arguments_fail_before_sending() {
        assert!(ExternalReplication::new("", "backup-site").is_err());
        assert!(create_with_tasks("Northwind", "/backups").is_ok());
        assert!(create_with_tasks("no/slashes", "/backups").is_err());
        assert!(
            GetOngoingTaskInfoOperation::new(1, OngoingTaskType::PullReplicationAsHub).is_err()
        );
    }

    /// Runs `plan_sink` against a PostgreSQL container (started with the `docker` command).
    /// No sink is added, so it needs no license.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_cdc_sink_plan_sample_runs() -> std::result::Result<(), Box<dyn std::error::Error>>
    {
        let source = super::postgres::Postgres::start()?.database(
            "create table customers (id serial primary key, name text not null, profile jsonb);
             insert into customers (name, profile) values ('Ada', '{\"vip\": true}'), ('Grace', null);",
        )?;
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;

        let sink = plan_sink(
            &store,
            source.connection_string("crm"),
            "customers",
            "Customers",
        )
        .await?
        .expect("a sink that would work");
        assert_eq!(sink.connection_string_name.as_deref(), Some("crm"));
        let table = &sink.tables[0];
        assert_eq!(table.collection_name.as_deref(), Some("Customers"));
        assert_eq!(table.source_table_schema.as_deref(), Some("public"));
        assert_eq!(table.primary_key_columns, ["id"]);
        let mut columns: Vec<_> = table
            .columns
            .iter()
            .map(|c| (c.column.as_deref().unwrap(), c.column_type.as_str()))
            .collect();
        columns.sort_unstable();
        assert_eq!(
            columns,
            [("id", "Default"), ("name", "Default"), ("profile", "Json")]
        );
        assert!(sink.validate(true, None)?.is_empty());

        assert!(
            plan_sink(
                &store,
                source.connection_string("crm"),
                "no_such_table",
                "Nothing"
            )
            .await?
            .is_none()
        );

        store.close().await;
        db.delete().await?;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let destination = ravendb_test_driver::database().await?;
        let store = db.store()?;
        let folder = format!("/tmp/backups/{}", db.name());

        // Needs a license: an unlicensed server refuses periodic backups.
        #[cfg(feature = "licensed-tests")]
        {
            let task_id = add_nightly_backup(&store, &folder).await?;
            assert!(task_id > 0);
        }

        let copy = format!("{}_copy", db.name());
        copy_through_a_backup(&store, &format!("{folder}-once"), &copy).await?;
        let restored = store
            .maintenance()
            .server()
            .send(GetDatabaseRecordOperation::new(&copy))
            .await?;
        assert!(restored.is_some());
        store
            .maintenance()
            .server()
            .send(DeleteDatabasesOperation::new(&copy, true))
            .await?;

        // External replication needs a license; without one, the server refuses the task
        // after the connection string is in place.
        let replication =
            match replicate_to(&store, destination.name(), &[destination.server_url()]).await {
                Ok(task_id) => Some(task_id),
                Err(Error::LicenseLimit { .. }) => None,
                Err(e) => return Err(e.into()),
            };
        // The server_operations samples add a server-wide external replication and remove it
        // again. While it exists, the server gives every database a copy of it and of its
        // connection string, named "Server Wide External Replication, …" and "Server Wide Raven
        // Connection String …". Those samples run in parallel with these, so leave them out.
        let ours = |name: &str| !name.starts_with("Server Wide ");
        let mut names = raven_connection_strings(&store).await?;
        names.retain(|name| ours(name));
        assert_eq!(names, ["backup-site".to_owned()]);
        if let Some(etl) = add_employee_etl(&store).await? {
            assert!(etl > 0);
        }
        // No PostgreSQL runs here; the sink is only stored.
        if let Some(sink) =
            mirror_customers(&store, "Host=localhost;Database=crm;Username=u;Password=p").await?
        {
            assert!(sink > 0);
        }

        #[cfg(feature = "licensed-tests")]
        pause_and_remove_backup(&store, "nightly").await?;
        let record = store
            .maintenance()
            .server()
            .send(GetDatabaseRecordOperation::new(db.name()))
            .await?
            .expect("the test database exists");
        assert!(record.periodic_backups.is_empty());
        let replications: Vec<_> = record
            .external_replications
            .iter()
            .filter(|r| r.name.as_deref().is_none_or(ours))
            .map(|r| r.task_id)
            .collect();
        assert_eq!(replications, Vec::from_iter(replication));

        store.close().await;
        db.delete().await?;
        destination.delete().await?;
        Ok(())
    }
}
