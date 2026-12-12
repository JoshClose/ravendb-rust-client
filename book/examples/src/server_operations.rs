//! Samples for the "Server and cluster operations" page
//! (`book/src/client-api/server-operations.md`).

// ANCHOR: state
use ravendb_client::prelude::*;
use ravendb_client::server_wide::DatabaseLockMode;
use ravendb_client::server_wide::operations::{
    SetDatabasesLockOperation, ToggleDatabasesStateOperation,
};

/// Takes a database offline, brings it back, and protects it from deletion.
pub async fn maintain(store: &DocumentStore, database: &str) -> Result<()> {
    let server = store.maintenance().server();
    let result = server
        .send(ToggleDatabasesStateOperation::new(database, true))
        .await?;
    assert!(result.disabled);
    server
        .send(ToggleDatabasesStateOperation::new(database, false))
        .await?;
    server
        .send(SetDatabasesLockOperation::new(
            database,
            DatabaseLockMode::PreventDeletesError,
        ))
        .await?;
    Ok(())
}
// ANCHOR_END: state

// ANCHOR: update_record
use ravendb_client::server_wide::operations::{
    GetDatabaseRecordOperation, UpdateDatabaseOperation,
};

/// Changes a database setting by writing its record back with the etag it was read with.
pub async fn set_map_batch_size(store: &DocumentStore, database: &str) -> Result<()> {
    let server = store.maintenance().server();
    let Some(current) = server
        .send(GetDatabaseRecordOperation::new(database))
        .await?
    else {
        return Ok(());
    };
    let etag = current.etag;
    let mut record = current.record;
    record
        .settings
        .insert("Indexing.MapBatchSize".into(), "128".into());
    // Fails with Error::Concurrency if someone changed the record since.
    server
        .send(UpdateDatabaseOperation::new(record, etag)?)
        .await?;
    Ok(())
}
// ANCHOR_END: update_record

// ANCHOR: database_group
use ravendb_client::server_wide::operations::{
    AddDatabaseNodeOperation, ReorderDatabaseMembersOperation,
};

/// Adds the database to node B. B joins as a promotable and becomes a member once it has
/// caught up.
pub async fn add_to_node_b(store: &DocumentStore, database: &str) -> Result<()> {
    store
        .maintenance()
        .server()
        .send(AddDatabaseNodeOperation::new(database, Some("B"))?)
        .await?;
    Ok(())
}

/// Makes B the first node clients try (every member must be listed).
pub async fn prefer_node_b(store: &DocumentStore, database: &str) -> Result<()> {
    store
        .maintenance()
        .server()
        .send(ReorderDatabaseMembersOperation::new(database, ["B", "A"])?)
        .await?;
    Ok(())
}
// ANCHOR_END: database_group

// ANCHOR: cluster
use ravendb_client::server_wide::commands::cluster::{
    DemoteClusterNodeCommand, PromoteClusterNodeCommand,
};

/// Turns node C into a watcher (it keeps its data but doesn't vote), then back.
pub async fn demote_and_promote(store: &DocumentStore) -> Result<()> {
    let server = store.maintenance().server();
    server.send(DemoteClusterNodeCommand::new("C")).await?;
    server.send(PromoteClusterNodeCommand::new("C")).await?;
    Ok(())
}
// ANCHOR_END: cluster

// ANCHOR: certificates
use ravendb_client::server_wide::operations::certificates::{
    CreateClientCertificateOperation, DatabaseAccess, SecurityClearance,
};

/// Generates a certificate that may read and write one database, and connects with it.
pub async fn connect_as_app(
    admin: &DocumentStore,
    database: &str,
    ca_pem: &[u8],
) -> Result<DocumentStore> {
    let generated = admin
        .maintenance()
        .server()
        .send(CreateClientCertificateOperation::new(
            "orders-app",
            [(database, DatabaseAccess::ReadWrite)],
            SecurityClearance::ValidUser,
        ))
        .await?;
    // A zip archive with the certificate as .pfx, .crt and .key files.
    let certificate =
        Certificate::from_pem(generated.certificate_pem()?)?.with_trusted_ca(ca_pem)?;
    DocumentStore::builder()
        .urls(admin.urls().to_vec())
        .database(database)
        .certificate(certificate)
        .initialize()
}
// ANCHOR_END: certificates

// ANCHOR: traffic_watch
use ravendb_client::server_wide::operations::traffic_watch::{
    GetTrafficWatchConfigurationOperation, PutTrafficWatchConfigurationOperation,
    TrafficWatchConfiguration, TrafficWatchMode,
};

/// Logs slow requests to one database to the server's log file.
pub async fn watch_slow_requests(store: &DocumentStore, database: &str) -> Result<()> {
    let server = store.maintenance().server();
    let mut configuration = TrafficWatchConfiguration::new(TrafficWatchMode::ToLogFile);
    configuration.databases = Some(vec![database.to_owned()]);
    configuration.minimum_duration_in_ms = 500;
    server
        .send(PutTrafficWatchConfigurationOperation::new(configuration))
        .await?;
    let current = server
        .send(GetTrafficWatchConfigurationOperation::new())
        .await?;
    assert_eq!(current.minimum_duration_in_ms, 500);
    // Off again.
    server
        .send(PutTrafficWatchConfigurationOperation::new(
            TrafficWatchConfiguration::new(TrafficWatchMode::Off),
        ))
        .await?;
    Ok(())
}
// ANCHOR_END: traffic_watch

// ANCHOR: logs
use ravendb_client::server_wide::operations::logs::{
    GetLogsConfigurationOperation, LogFilter, LogFilterAction, LogLevel,
    SetLogsConfigurationOperation, SetLogsParameters,
};

/// Logs everything from the indexing code at `Debug` for a while, then goes back to what
/// the server had (RavenDB 7.x).
pub async fn debug_indexing(store: &DocumentStore) -> Result<()> {
    let server = store.maintenance().server();
    let before = server
        .send(GetLogsConfigurationOperation::new())
        .await?
        .logs
        .unwrap_or_default();
    let indexing = LogFilter::new(
        LogLevel::Debug,
        LogLevel::Fatal,
        "contains('${logger}', 'Raven.Server.Documents.Indexes')",
        LogFilterAction::Log,
    );
    // Not persisted: a restart brings back the configured level.
    server
        .send(SetLogsConfigurationOperation::logs(
            SetLogsParameters::new(LogLevel::Debug)
                .filter(indexing)
                .default_action(before.current_log_filter_default_action.clone()),
            false,
        ))
        .await?;
    // … reproduce the problem, read the logs …
    let mut restore = SetLogsParameters::new(before.current_min_level.clone())
        .default_action(before.current_log_filter_default_action.clone());
    restore.filters = before.current_filters.clone();
    server
        .send(SetLogsConfigurationOperation::logs(restore, false))
        .await?;
    Ok(())
}
// ANCHOR_END: logs

// ANCHOR: server_wide_connection_string
use ravendb_client::documents::operations::etl::sql::SqlConnectionString;
use ravendb_client::server_wide::operations::connection_strings::{
    GetServerWideConnectionStringsOperation, PutServerWideConnectionStringOperation,
    RemoveServerWideConnectionStringOperation, ServerWideConnectionString,
};

/// Gives every database but `scratch` the reporting database's connection string, then
/// takes it away again (RavenDB 7.2).
pub async fn share_reporting_database(store: &DocumentStore, connection: &str) -> Result<usize> {
    let server = store.maintenance().server();
    let reporting = SqlConnectionString::new("reporting", connection, "Npgsql");
    server
        .send(PutServerWideConnectionStringOperation::new(
            ServerWideConnectionString::new(reporting.clone()).excluding(["scratch"]),
        )?)
        .await?;
    // Each database now has it as "Server Wide Connection String, reporting".
    let all = server
        .send(GetServerWideConnectionStringsOperation::new())
        .await?;
    server
        .send(RemoveServerWideConnectionStringOperation::new(&reporting)?)
        .await?;
    Ok(all.results.len())
}
// ANCHOR_END: server_wide_connection_string

// ANCHOR: server_wide_task
use ravendb_client::server_wide::operations::ongoing_tasks::{
    DeleteServerWideTaskOperation, OngoingTaskType, PutServerWideExternalReplicationOperation,
    ServerWideExternalReplication,
};

/// Adds a (disabled) replication of every database to a second cluster, then removes it.
pub async fn replicate_everything(store: &DocumentStore, target_url: &str) -> Result<()> {
    let server = store.maintenance().server();
    let mut replication = ServerWideExternalReplication::new([target_url]);
    replication.disabled = true;
    replication.excluded_databases = Some(vec!["scratch".into()]);
    let result = server
        .send(PutServerWideExternalReplicationOperation::new(replication))
        .await?;
    let name = result.name.unwrap_or_default();
    server
        .send(DeleteServerWideTaskOperation::new(
            name,
            OngoingTaskType::Replication,
        ))
        .await?;
    Ok(())
}
// ANCHOR_END: server_wide_task

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::server_wide::operations::{
        CreateDatabaseOperation, DatabaseRecordBuilder, DeleteDatabasesOperation,
    };

    #[test]
    fn invalid_arguments_fail_before_sending() {
        assert!(AddDatabaseNodeOperation::new("no/slashes", None).is_err());
        assert!(ReorderDatabaseMembersOperation::new("db", Vec::<String>::new()).is_err());
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_single_node_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        maintain(&store, db.name()).await?;
        set_map_batch_size(&store, db.name()).await?;
        watch_slow_requests(&store, db.name()).await?;
        debug_indexing(&store).await?;
        match share_reporting_database(&store, "Host=localhost;Database=reports").await {
            Ok(count) => assert!(count >= 1),
            Err(Error::LicenseLimit { .. }) => {}
            Err(e) => return Err(e.into()),
        }
        match replicate_everything(&store, "http://127.0.0.1:1").await {
            Err(Error::LicenseLimit { .. }) => {}
            result => result?,
        }
        // Unlock it so the test database can be deleted.
        store
            .maintenance()
            .server()
            .send(SetDatabasesLockOperation::new(
                db.name(),
                DatabaseLockMode::Unlock,
            ))
            .await?;
        store.close().await;
        db.delete().await?;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_cluster_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let Some(cluster) = ravendb_test_driver::cluster().await? else {
            return Ok(());
        };
        let store = cluster.store()?;
        let leader = cluster.leader().await?;
        if leader != "C" {
            demote_and_promote(&store).await?;
            cluster.wait_for_members().await?;
        }

        let name = format!("group_{}", std::process::id());
        let server = store.maintenance().server();
        server
            .send(CreateDatabaseOperation::new(
                DatabaseRecordBuilder::regular(&name)?.with_topology(|t| t.add_node("A"))?,
            )?)
            .await?;
        add_to_node_b(&store, &name).await?;
        let started = std::time::Instant::now();
        loop {
            let record = server.send(GetDatabaseRecordOperation::new(&name)).await?;
            let topology = record.and_then(|r| r.record.topology).unwrap_or_default();
            if topology.members.len() == 2 {
                break;
            }
            assert!(started.elapsed().as_secs() < 60, "B didn't become a member");
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        prefer_node_b(&store, &name).await?;
        server
            .send(DeleteDatabasesOperation::new(&name, true))
            .await?;
        store.close().await;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_certificate_sample_runs() -> std::result::Result<(), Box<dyn std::error::Error>> {
        use ravendb_client::server_wide::operations::certificates::DeleteCertificateOperation;
        use ravendb_test_driver::{CA_CERT_ENV, URL_ENV};

        if !std::env::var(URL_ENV).is_ok_and(|url| url.starts_with("https://")) {
            return Ok(());
        }
        let db = ravendb_test_driver::database().await?;
        let admin = db.store()?;
        let ca = std::fs::read(std::env::var_os(CA_CERT_ENV).unwrap_or_default())?;
        let app = connect_as_app(&admin, db.name(), &ca).await?;
        let thumbprint = app.certificate().expect("a certificate").thumbprint();
        app.close().await;
        admin
            .maintenance()
            .server()
            .send(DeleteCertificateOperation::new(thumbprint))
            .await?;
        admin.close().await;
        db.delete().await?;
        Ok(())
    }
}
