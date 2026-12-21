//! Server-wide operations against a single-node server: the database lifecycle (state, lock
//! mode, topology, settings, record updates), logs, traffic watch, server-wide configuration,
//! analyzers, sorters and tasks, and the server-wide commands.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/Server/DatabasesTest.ts`,
//! `test/Ported/DatabaseSettingsOperationTest.ts`,
//! `test/Ported/Documents/Commands/ReorderDatabaseMembersTest.ts`,
//! `test/Ported/Server/PromoteDatabaseTest.ts`,
//! `test/Ported/Server/Documents/CompressAllCollectionsTest.ts`,
//! `test/Ported/Server/Replication/ConflictSolverTest.ts` (the solver part),
//! `test/ServerWide/IsDatabaseLoadedCommandTests.ts`,
//! `test/ServerWide/PutSecretKeyCommandTests.ts`, `test/Ported/Issues/RavenDB_16328.ts`,
//! `test/Ported/Issues/RavenDB_16328_Analyzers.ts`,
//! `test/Ported/Server/Documents/Replication/ServerWideReplicationTest.ts` and
//! `test/Documents/PeriodicBackup/ServerWideBackup.ts` and `test/Ported/Server/LogsConfigurationTest.ts`;
//! and from the Java client's `TrafficWatchConfigurationTest.java` (MIT). The other
//! tests follow the behavior of the C# operations.
//!
//! Server-wide settings (logs, traffic watch, client configuration, tasks) are shared by every
//! database on the server; each test restores what it changes.

// Without `licensed-tests`, the imports and helpers only the licensed tests use are unused.
#![cfg_attr(not(feature = "licensed-tests"), allow(unused_imports, dead_code))]

use ravendb_client::documents::commands::PutDocumentCommand;
use ravendb_client::documents::indexes::analysis::AnalyzerDefinition;
use ravendb_client::documents::indexes::{FieldIndexing, IndexDefinition, SearchEngineType};
use ravendb_client::documents::operations::GetStatisticsOperation;
use ravendb_client::documents::operations::backups::{
    BackupType, FtpSettings, PeriodicBackupConfiguration, RestoreBackupConfiguration,
};
use ravendb_client::documents::operations::configuration::ClientConfiguration;
use ravendb_client::documents::operations::indexes::PutIndexesOperation;
use ravendb_client::documents::operations::integrations::postgresql::ConfigurePostgreSqlOperation;
use ravendb_client::documents::operations::revisions::RevisionsCollectionConfiguration;
use ravendb_client::documents::queries::sorting::SorterDefinition;
use ravendb_client::http::RavenCommand;
use ravendb_client::prelude::*;
use ravendb_client::server_wide::commands::{
    GetNodeInfoCommand, GetRawStreamResultCommand, IsDatabaseLoadedCommand, PutSecretKeyCommand,
    WaitForRaftIndexCommand,
};
use ravendb_client::server_wide::operations::analyzers::{
    DeleteServerWideAnalyzerOperation, PutServerWideAnalyzersOperation,
};
use ravendb_client::server_wide::operations::configuration::{
    GetDatabaseSettingsOperation, GetServerWideBackupConfigurationOperation,
    GetServerWideBackupConfigurationsOperation, GetServerWideClientConfigurationOperation,
    PutDatabaseSettingsOperation, PutServerWideBackupConfigurationOperation,
    PutServerWideClientConfigurationOperation, ServerWideBackupConfiguration,
};
use ravendb_client::server_wide::operations::documents_compression::UpdateDocumentsCompressionConfigurationOperation;
use ravendb_client::server_wide::operations::integrations::postgresql::{
    PostgreSqlConfiguration, PostgreSqlUser,
};
use ravendb_client::server_wide::operations::logs::{
    GetLogsConfigurationOperation, LogFilter, LogFilterAction, LogLevel,
    SetLogsConfigurationOperation, SetLogsParameters,
};
use ravendb_client::server_wide::operations::ongoing_tasks::{
    DeleteServerWideTaskOperation, GetServerWideExternalReplicationOperation,
    GetServerWideExternalReplicationsOperation, OngoingTaskType,
    PutServerWideExternalReplicationOperation, ServerWideExternalReplication,
    ToggleServerWideTaskStateOperation,
};
use ravendb_client::server_wide::operations::sorters::{
    DeleteServerWideSorterOperation, PutServerWideSortersOperation,
};
use ravendb_client::server_wide::operations::traffic_watch::{
    GetTrafficWatchConfigurationOperation, PutTrafficWatchConfigurationOperation,
    TrafficWatchChangeType, TrafficWatchConfiguration, TrafficWatchMode,
};
use ravendb_client::server_wide::operations::{
    AddDatabaseNodeOperation, ConfigureRevisionsForConflictsOperation, CreateDatabaseOperation,
    DeleteDatabasesOperation, GetDatabaseRecordOperation, ModifyConflictSolverOperation,
    ModifyDatabaseTopologyOperation, PromoteDatabaseNodeOperation, ReorderDatabaseMembersOperation,
    RestoreBackupOperation, SetDatabaseDynamicDistributionOperation, SetDatabasesLockOperation,
    ToggleDatabasesStateOperation, UpdateDatabaseOperation, UpdateUnusedDatabasesOperation,
};
use ravendb_client::server_wide::{
    DatabaseLockMode, DatabaseRecord, DatabaseRecordWithEtag, DocumentsCompressionConfiguration,
    ScriptResolver,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::time::{Duration, Instant};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// Polls `check` every 100 ms until it returns true or `timeout` passes.
async fn wait_until<F, Fut>(timeout: Duration, mut check: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let started = Instant::now();
    loop {
        if check().await {
            return true;
        }
        if started.elapsed() > timeout {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn record_with_etag(
    store: &DocumentStore,
    name: &str,
) -> ravendb_client::Result<DatabaseRecordWithEtag> {
    Ok(store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(name))
        .await?
        .expect("the database exists"))
}

async fn record(store: &DocumentStore, name: &str) -> ravendb_client::Result<DatabaseRecord> {
    Ok(record_with_etag(store, name).await?.record)
}

async fn put(store: &DocumentStore, id: &str) -> ravendb_client::Result<()> {
    let mut command = PutDocumentCommand::new(id, None, &json!({ "Name": id }))?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
}

/// True when the error says the server's license doesn't cover the feature; the test then
/// prints a note and returns.
fn license_missing(error: &Error) -> bool {
    if matches!(error, Error::LicenseLimit { .. }) {
        eprintln!("skipping: the server's license doesn't cover this feature ({error})");
        return true;
    }
    false
}

// Node DatabasesTest "canDisableAndEnableDatabase".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_disable_and_enable_database() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let server = store.maintenance().server();

    let result = server
        .send(ToggleDatabasesStateOperation::new(db.name(), true))
        .await?;
    assert_eq!(result.name.as_deref(), Some(db.name()));
    assert!(result.disabled && result.success, "{result:?}");
    assert!(record(&store, db.name()).await?.disabled);

    let result = server
        .send(ToggleDatabasesStateOperation::new(db.name(), false))
        .await?;
    assert_eq!(result.name.as_deref(), Some(db.name()));
    assert!(!result.disabled);
    assert!(!record(&store, db.name()).await?.disabled);

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node DatabasesTest "Cannot add node if single node cluster".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn cannot_add_a_database_node_on_a_single_node_cluster() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let error = store
        .maintenance()
        .server()
        .send(AddDatabaseNodeOperation::new(db.name(), None)?)
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("already exists on all the nodes of the cluster"),
        "{error}"
    );
    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node ReorderDatabaseMembersTest and PromoteDatabaseTest (a single node can't show much),
// plus the topology operations.
// Needs a license: dynamic database distribution is licensed. An unlicensed 6.2.24 server
// answers with a NullReferenceException: `ToggleDynamicDatabaseDistribution` throws the
// `licenseLimit` that `CanDynamicallyDistributeNodes(withNotification: false)` leaves null.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_send_topology_operations() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let server = store.maintenance().server();

    server
        .send(ReorderDatabaseMembersOperation::new(db.name(), ["A"])?)
        .await?;
    let error = server
        .send(ReorderDatabaseMembersOperation::new(db.name(), ["A", "B"])?)
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("doesn't correspond to the existing nodes"),
        "{error}"
    );

    let result = server
        .send(PromoteDatabaseNodeOperation::new(db.name(), "A")?)
        .await;
    // A is already a member; C# returns the result or fails with "already a member".
    if let Err(error) = result {
        assert!(error.to_string().contains("member"), "{error}");
    }

    server
        .send(SetDatabaseDynamicDistributionOperation::new(
            db.name(),
            false,
        )?)
        .await?;
    assert!(
        !record(&store, db.name())
            .await?
            .topology
            .unwrap()
            .dynamic_nodes_distribution
    );
    server
        .send(SetDatabaseDynamicDistributionOperation::new(
            db.name(),
            true,
        )?)
        .await
        .or_else(|e| {
            // Dynamic distribution needs a license.
            if license_missing(&e) { Ok(()) } else { Err(e) }
        })?;

    let mut topology = record(&store, db.name()).await?.topology.unwrap();
    topology.priority_order = Some(vec!["A".to_owned()]);
    let result = server
        .send(ModifyDatabaseTopologyOperation::new(db.name(), topology)?)
        .await?;
    assert!(result.raft_command_index > 0);
    let topology = record(&store, db.name()).await?.topology.unwrap();
    assert_eq!(
        topology.priority_order.as_deref(),
        Some(&["A".to_owned()][..])
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_set_the_lock_mode_and_update_the_record() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let server = store.maintenance().server();

    server
        .send(SetDatabasesLockOperation::new(
            db.name(),
            DatabaseLockMode::PreventDeletesError,
        ))
        .await?;
    assert_eq!(
        record(&store, db.name()).await?.lock_mode,
        DatabaseLockMode::PreventDeletesError
    );
    let error = server
        .send(DeleteDatabasesOperation::new(db.name(), true))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("delete"), "{error}");
    server
        .send(SetDatabasesLockOperation::new(
            db.name(),
            DatabaseLockMode::Unlock,
        ))
        .await?;

    // UpdateDatabaseOperation writes the record back with its etag. The server can still change
    // a new database's record on its own (its topology) between our read and our write, which
    // the etag check rightly refuses; read again and retry when that happens.
    let mut attempt = 0;
    let (etag, updated, result) = loop {
        let current = record_with_etag(&store, db.name()).await?;
        let etag = current.etag;
        let mut updated = current.record;
        updated
            .settings
            .insert("Indexing.MapBatchSize".to_owned(), "128".to_owned());
        match server
            .send(UpdateDatabaseOperation::new(updated.clone(), etag)?)
            .await
        {
            Ok(result) => break (etag, updated, result),
            Err(Error::Concurrency { .. }) if attempt < 5 => attempt += 1,
            Err(error) => return Err(error.into()),
        }
    };
    assert!(result.raft_command_index > etag);
    assert_eq!(
        record(&store, db.name()).await?.settings["Indexing.MapBatchSize"],
        "128"
    );
    // The old etag is stale now.
    let error = server
        .send(UpdateDatabaseOperation::new(updated, etag)?)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Concurrency { .. }), "{error:?}");

    // Unused database ids are validated against the database's own ids unless asked not to.
    server
        .send(UpdateUnusedDatabasesOperation::new(
            db.name(),
            ["AAAAAAAAAAAAAAAAAAAAAA"],
        )?)
        .await?;
    assert!(
        record(&store, db.name())
            .await?
            .unused_database_ids
            .contains("AAAAAAAAAAAAAAAAAAAAAA")
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node DatabaseSettingsOperationTest.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_put_and_get_database_settings() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let settings = store
        .maintenance()
        .send(GetDatabaseSettingsOperation::new(db.name()))
        .await?
        .expect("settings");
    assert!(
        !settings
            .settings
            .contains_key("Tombstones.CleanupIntervalInMin")
    );

    let values = [
        ("Storage.PrefetchResetThresholdInGb", "10"),
        ("Storage.TimeToSyncAfterFlushInSec", "35"),
        ("Tombstones.CleanupIntervalInMin", "10"),
    ];
    store
        .maintenance()
        .send(PutDatabaseSettingsOperation::new(db.name(), values))
        .await?;
    // The settings apply after a reload.
    let server = store.maintenance().server();
    server
        .send(ToggleDatabasesStateOperation::new(db.name(), true))
        .await?;
    server
        .send(ToggleDatabasesStateOperation::new(db.name(), false))
        .await?;

    let settings = store
        .maintenance()
        .send(GetDatabaseSettingsOperation::new(db.name()))
        .await?
        .expect("settings");
    for (key, value) in values {
        assert_eq!(settings.settings.get(key).map(String::as_str), Some(value));
    }

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node CompressAllCollectionsTest.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_configure_documents_compression() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let mut configuration = DocumentsCompressionConfiguration::new(false, Vec::<String>::new());
    configuration.compress_all_collections = true;
    let result = store
        .maintenance()
        .send(UpdateDocumentsCompressionConfigurationOperation::new(
            configuration,
        ))
        .await;
    match result {
        Err(error) if license_missing(&error) => {}
        result => {
            assert!(result?.raft_command_index.unwrap_or_default() > 0);
            let compression = record(&store, db.name())
                .await?
                .documents_compression
                .unwrap();
            assert!(compression.compress_all_collections);
            assert!(!compression.compress_revisions);
        }
    }

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node ConflictSolverTest (the solver part) and the revisions-for-conflicts configuration.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_modify_the_conflict_solver() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let server = store.maintenance().server();

    let result = server
        .send(ModifyConflictSolverOperation::new(
            db.name(),
            Some(HashMap::new()),
            false,
        )?)
        .await?;
    assert_eq!(result.key.as_deref(), Some(db.name()));
    assert!(result.raft_command_index.unwrap() > 0);

    let scripts = HashMap::from([("Users".to_owned(), ScriptResolver::new("return docs[0];"))]);
    let result = server
        .send(ModifyConflictSolverOperation::new(
            db.name(),
            Some(scripts),
            true,
        )?)
        .await?;
    assert!(result.raft_command_index.unwrap() > 0);
    let solver = record(&store, db.name())
        .await?
        .conflict_solver_config
        .expect("a solver");
    assert!(solver.resolve_to_latest);
    assert_eq!(
        solver.resolve_by_collection.unwrap()["Users"]
            .script
            .as_deref(),
        Some("return docs[0];")
    );

    let result = server
        .send(ConfigureRevisionsForConflictsOperation::new(
            db.name(),
            RevisionsCollectionConfiguration::new().minimum_revisions_to_keep(5),
        )?)
        .await?;
    assert!(result.raft_command_index.unwrap() > 0);
    let revisions = record(&store, db.name())
        .await?
        .revisions_for_conflicts
        .expect("the configuration");
    assert_eq!(revisions.minimum_revisions_to_keep, Some(5));

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node.js LogsConfigurationTest: canGetAndSetLogging (the RavenDB 7 logging configuration).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_and_set_logging() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let server = store.maintenance().server();

    let initial = server
        .send(GetLogsConfigurationOperation::new())
        .await?
        .logs
        .expect("the server logs");
    assert!(initial.path.is_some());
    let target = if initial.current_min_level == LogLevel::Debug {
        LogLevel::Info
    } else {
        LogLevel::Debug
    };
    let result = async {
        server
            .send(SetLogsConfigurationOperation::logs(
                SetLogsParameters::new(target.clone()),
                false,
            ))
            .await?;
        let logs = server
            .send(GetLogsConfigurationOperation::new())
            .await?
            .logs
            .expect("the server logs");
        assert_eq!(logs.current_min_level, target);
        // Not persisted: the configured level is unchanged.
        assert_eq!(logs.min_level, initial.min_level);
        Ok::<(), Error>(())
    }
    .await;
    server
        .send(SetLogsConfigurationOperation::logs(
            SetLogsParameters::new(initial.current_min_level.clone()),
            false,
        ))
        .await?;
    result?;

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node.js LogsConfigurationTest: canSetLogFilters.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_set_log_filters() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let server = store.maintenance().server();

    let initial = server
        .send(GetLogsConfigurationOperation::new())
        .await?
        .logs
        .expect("the server logs");
    let filter = LogFilter::new(
        LogLevel::Info,
        LogLevel::Fatal,
        "contains('${logger}', 'Raven.Server.Documents')",
        LogFilterAction::Log,
    );
    let result = async {
        server
            .send(SetLogsConfigurationOperation::logs(
                SetLogsParameters::new(initial.current_min_level.clone())
                    .filter(filter.clone())
                    .default_action(LogFilterAction::Ignore),
                false,
            ))
            .await?;
        let logs = server
            .send(GetLogsConfigurationOperation::new())
            .await?
            .logs
            .expect("the server logs");
        assert_eq!(logs.current_filters, std::slice::from_ref(&filter));
        assert_eq!(
            logs.current_log_filter_default_action,
            LogFilterAction::Ignore
        );
        Ok::<(), Error>(())
    }
    .await;
    let mut restore = SetLogsParameters::new(initial.current_min_level.clone())
        .default_action(initial.current_log_filter_default_action.clone());
    restore.filters = initial.current_filters.clone();
    server
        .send(SetLogsConfigurationOperation::logs(restore, false))
        .await?;
    result?;

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Java TrafficWatchConfigurationTest.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_and_set_the_traffic_watch_configuration() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let server = store.maintenance().server();

    let initial = server
        .send(GetTrafficWatchConfigurationOperation::new())
        .await?;
    assert_eq!(initial.traffic_watch_mode, TrafficWatchMode::Off);

    let mut configuration = TrafficWatchConfiguration::new(TrafficWatchMode::Off);
    configuration.databases = Some(vec!["test1".into(), "test2".into()]);
    configuration.status_codes = Some(vec![200, 404, 500]);
    configuration.minimum_response_size_in_bytes = 11;
    configuration.minimum_request_size_in_bytes = 22;
    configuration.minimum_duration_in_ms = 33;
    configuration.http_methods = Some(vec!["GET".into(), "POST".into()]);
    configuration.change_types = Some(vec![
        TrafficWatchChangeType::Queries,
        TrafficWatchChangeType::Counters,
        TrafficWatchChangeType::BulkDocs,
    ]);
    configuration.certificate_thumbprints = Some(vec![
        "0123456789ABCDEF0123456789ABCDEF01234567".into(),
        "FEDCBA9876543210FEDCBA9876543210FEDCBA98".into(),
    ]);
    server
        .send(PutTrafficWatchConfigurationOperation::new(
            configuration.clone(),
        ))
        .await?;
    let read = server
        .send(GetTrafficWatchConfigurationOperation::new())
        .await;
    server
        .send(PutTrafficWatchConfigurationOperation::new(initial))
        .await?;
    let read = read?;
    assert_eq!(read.traffic_watch_mode, configuration.traffic_watch_mode);
    assert_eq!(read.databases, configuration.databases);
    assert_eq!(read.status_codes, configuration.status_codes);
    assert_eq!(read.minimum_response_size_in_bytes, 11);
    assert_eq!(read.minimum_request_size_in_bytes, 22);
    assert_eq!(read.minimum_duration_in_ms, 33);
    assert_eq!(read.http_methods, configuration.http_methods);
    assert_eq!(read.change_types, configuration.change_types);
    assert_eq!(
        read.certificate_thumbprints,
        configuration.certificate_thumbprints
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Needs a license: an unlicensed server refuses the server-wide client configuration.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_put_and_get_the_server_wide_client_configuration() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let server = store.maintenance().server();

    let initial = server
        .send(GetServerWideClientConfigurationOperation::new())
        .await?;
    // A disabled configuration doesn't change how other tests' stores behave.
    let mut configuration = ClientConfiguration::default();
    configuration.disabled = true;
    configuration.max_number_of_requests_per_session = Some(77);
    configuration.set_identity_parts_separator(Some('-'))?;
    server
        .send(PutServerWideClientConfigurationOperation::new(
            configuration,
        ))
        .await?;
    let read = server
        .send(GetServerWideClientConfigurationOperation::new())
        .await;
    let restore = initial.unwrap_or_else(|| {
        let mut disabled = ClientConfiguration::default();
        disabled.disabled = true;
        disabled
    });
    server
        .send(PutServerWideClientConfigurationOperation::new(restore))
        .await?;
    let read = read?.expect("a configuration");
    assert!(read.disabled);
    assert_eq!(read.max_number_of_requests_per_session, Some(77));
    assert_eq!(read.identity_parts_separator(), Some('-'));
    assert!(read.etag > 0);

    store.close().await;
    db.delete().await?;
    Ok(())
}

/// Port of the Node.js test's `RavenDB_16328_Analyzer` (an ASCII-folding analyzer).
const ANALYZER_CODE: &str = "using System.IO;
using Lucene.Net.Analysis;
using Lucene.Net.Analysis.Standard;

namespace SlowTests.Data.RavenDB_14939
{
    public class MyAnalyzer : StandardAnalyzer
    {
        public MyAnalyzer()
            : base(Lucene.Net.Util.Version.LUCENE_30)
        {
        }

        public override TokenStream TokenStream(string fieldName, TextReader reader)
        {
            return new ASCIIFoldingFilter(base.TokenStream(fieldName, reader));
        }
    }
}
";

/// The Node.js test's `sorterCode` (`RavenDB_8355`).
const SORTER_CODE: &str = "using System;
using System.Collections.Generic;
using Lucene.Net.Index;
using Lucene.Net.Search;
using Lucene.Net.Store;

namespace SlowTests.Data.RavenDB_8355
{
    public class MySorter : FieldComparator
    {
        private readonly string _args;

        public MySorter(string fieldName, int numHits, int sortPos, bool reversed, List<string> diagnostics)
        {
            _args = $\"{fieldName}:{numHits}:{sortPos}:{reversed}\";
        }

        public override int Compare(int slot1, int slot2)
        {
            throw new InvalidOperationException($\"Catch me: {_args}\");
        }

        public override void SetBottom(int slot)
        {
            throw new InvalidOperationException($\"Catch me: {_args}\");
        }

        public override int CompareBottom(int doc, IState state)
        {
            throw new InvalidOperationException($\"Catch me: {_args}\");
        }

        public override void Copy(int slot, int doc, IState state)
        {
            throw new InvalidOperationException($\"Catch me: {_args}\");
        }

        public override void SetNextReader(IndexReader reader, int docBase, IState state)
        {
            throw new InvalidOperationException($\"Catch me: {_args}\");
        }

        public override IComparable this[int slot] => throw new InvalidOperationException($\"Catch me: {_args}\");
    }
}
";

/// Puts a Lucene index whose `Name` field uses the analyzer.
fn index_with_analyzer(analyzer: &str) -> Result<PutIndexesOperation> {
    Ok(PutIndexesOperation::new([IndexDefinition::builder(
        "Customers/ByName",
    )
    .map("from c in docs.Customers select new { c.Name }")
    .index("Name", FieldIndexing::Search)
    .analyze("Name", analyzer)
    .search_engine_type(SearchEngineType::Lucene)
    .build()?]))
}

/// A customer of RavenDB_16328_Analyzers.ts.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Customer {
    #[serde(default)]
    id: Option<String>,
    name: String,
}

// Node RavenDB_16328_Analyzers "canUseCustomAnalyzer" (up to the count; the re-indexing
// errors after the delete are covered by the database-level test in tests/queries).
// Needs a license: an unlicensed server refuses server-wide analyzers.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_a_server_wide_analyzer() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let name = format!("MyAnalyzer{}", uuid::Uuid::new_v4().simple());

    let error = store
        .maintenance()
        .send(index_with_analyzer(&name)?)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::IndexCompilation { .. }), "{error:?}");
    assert!(
        error.to_string().contains(&format!(
            "Cannot find analyzer type '{name}' for field: Name"
        )),
        "{error}"
    );

    let server = store.maintenance().server();
    server
        .send(PutServerWideAnalyzersOperation::new([
            AnalyzerDefinition::new(&name, ANALYZER_CODE.replace("MyAnalyzer", &name)),
        ])?)
        .await?;
    let result = async {
        store
            .maintenance()
            .send(index_with_analyzer(&name)?)
            .await?;
        let mut session = store.open_session()?;
        for name in [
            "Rogério",
            "Rogerio",
            "Paulo Rogerio",
            "Paulo Rogério",
            "Paulo Rogerio Secondado",
            "Paulo Rogério Secondado",
        ] {
            session
                .store(Customer {
                    id: None,
                    name: name.to_owned(),
                })
                .await?;
        }
        session.save_changes().await?;
        // The analyzer folds accents, so both spellings match.
        let count = session
            .query_index::<Customer>("Customers/ByName")
            .wait_for_non_stale_results(None)
            .search("Name", "Rogério*")
            .count()
            .await?;
        assert_eq!(count, 6);
        Ok::<(), Box<dyn std::error::Error>>(())
    }
    .await;
    server
        .send(DeleteServerWideAnalyzerOperation::new(&name))
        .await?;
    result?;

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node RavenDB_16328 "canUseCustomSorter".
// Needs a license: an unlicensed server refuses server-wide sorters.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_put_and_delete_server_wide_sorters() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let server = store.maintenance().server();
    let name = format!("MySorter{}", uuid::Uuid::new_v4().simple());
    let code = SORTER_CODE.replace("MySorter", &name);

    let sorter = |name: &str, code: &str| {
        PutServerWideSortersOperation::new([SorterDefinition::new(name, code)])
    };
    server.send(sorter(&name, &code)?).await?;
    let result = async {
        // The same sorter again, then an update.
        server.send(sorter(&name, &code)?).await?;
        let code = code.replace("Catch me", "Catch me 2");
        server.send(sorter(&name, &code)?).await?;
        // The class name must match the sorter name.
        let error = server
            .send(sorter(&format!("{name}_OtherName"), &code)?)
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::SorterCompilation { .. }),
            "{error:?}"
        );
        Ok::<(), Error>(())
    }
    .await;
    server
        .send(DeleteServerWideSorterOperation::new(&name))
        .await?;
    result?;

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node ServerWideReplicationTest "canStoreServerWideExternalReplication".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_store_server_wide_external_replication() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let server = store.maintenance().server();

    let mut configuration = ServerWideExternalReplication::new(store.urls().to_vec());
    configuration.disabled = true;
    configuration.delay_replication_for = Duration::from_secs(180);
    configuration.mentor_node = Some("A".to_owned());
    let result = match server
        .send(PutServerWideExternalReplicationOperation::new(
            configuration.clone(),
        ))
        .await
    {
        Err(error) if license_missing(&error) => return Ok(()),
        result => result?,
    };
    let name = result.name.clone().expect("a task name");
    assert!(result.raft_command_index > 0);

    let outcome = async {
        let stored = server
            .send(GetServerWideExternalReplicationOperation::new(&name))
            .await?
            .expect("the task");
        assert!(stored.disabled);
        assert_eq!(stored.delay_replication_for, Duration::from_secs(180));
        assert_eq!(stored.mentor_node.as_deref(), Some("A"));
        assert_eq!(
            stored.topology_discovery_urls.as_deref(),
            Some(store.urls())
        );
        let all = server
            .send(GetServerWideExternalReplicationsOperation::new())
            .await?
            .unwrap_or_default();
        assert!(all.iter().any(|t| t.name.as_deref() == Some(name.as_str())));

        // The task is added to existing databases.
        let replications = record(&store, db.name()).await?.external_replications;
        assert_eq!(replications.len(), 1, "{replications:?}");

        // Excluding the database removes it again.
        let mut update = stored.clone();
        update.excluded_databases = Some(vec![db.name().to_owned()]);
        server
            .send(PutServerWideExternalReplicationOperation::new(update))
            .await?;
        assert!(
            record(&store, db.name())
                .await?
                .external_replications
                .is_empty()
        );

        server
            .send(ToggleServerWideTaskStateOperation::new(
                &name,
                OngoingTaskType::Replication,
                false,
            ))
            .await?;
        let stored = server
            .send(GetServerWideExternalReplicationOperation::new(&name))
            .await?
            .expect("the task");
        assert!(!stored.disabled);
        Ok::<(), Error>(())
    }
    .await;
    server
        .send(DeleteServerWideTaskOperation::new(
            &name,
            OngoingTaskType::Replication,
        ))
        .await?;
    outcome?;
    assert!(
        server
            .send(GetServerWideExternalReplicationOperation::new(&name))
            .await?
            .is_none()
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node ServerWideBackup "canCrudServerWideBackup".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_crud_server_wide_backup() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let server = store.maintenance().server();

    let mut settings = PeriodicBackupConfiguration::default();
    settings.disabled = true;
    settings.full_backup_frequency = Some("0 2 * * 0".to_owned());
    settings.incremental_backup_frequency = Some("0 2 * * 1".to_owned());
    let result = match server
        .send(PutServerWideBackupConfigurationOperation::new(
            ServerWideBackupConfiguration::new(settings.clone()),
        ))
        .await
    {
        Err(error) if license_missing(&error) => return Ok(()),
        result => result?,
    };
    let mut names = vec![result.name.clone().expect("a task name")];

    let outcome = async {
        let mut ftp = FtpSettings::default();
        ftp.url = Some("http://url:8080".to_owned());
        ftp.disabled = true;
        settings.ftp_settings = Some(ftp);
        let result = server
            .send(PutServerWideBackupConfigurationOperation::new(
                ServerWideBackupConfiguration::new(settings),
            ))
            .await?;
        names.push(result.name.clone().expect("a task name"));

        let backups = server
            .send(GetServerWideBackupConfigurationsOperation::new())
            .await?
            .unwrap_or_default();
        let ours: Vec<_> = backups
            .iter()
            .filter(|b| {
                b.name
                    .as_deref()
                    .is_some_and(|n| names.iter().any(|m| m == n))
            })
            .collect();
        assert_eq!(ours.len(), 2);
        assert!(ours.iter().all(|b| b.disabled));
        assert!(record(&store, db.name()).await?.periodic_backups.len() >= 2);

        // Update one of them.
        let mut update = ours[1].clone();
        update.backup_type = BackupType::Snapshot;
        server
            .send(PutServerWideBackupConfigurationOperation::new(update))
            .await?;
        let read = server
            .send(GetServerWideBackupConfigurationOperation::new(&names[1]))
            .await?
            .expect("the task");
        assert_eq!(read.backup_type, BackupType::Snapshot);
        assert!(read.task_id > 0);
        Ok::<(), Error>(())
    }
    .await;
    for name in &names {
        server
            .send(DeleteServerWideTaskOperation::new(
                name,
                OngoingTaskType::Backup,
            ))
            .await?;
    }
    outcome?;

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node IsDatabaseLoadedCommandTests.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reports_whether_the_database_is_loaded() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put(&store, "users/1").await?;

    let is_loaded = || async {
        let mut command = IsDatabaseLoadedCommand::new();
        store
            .request_executor(None)
            .unwrap()
            .execute(&mut command, None)
            .await
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.database_name.as_deref(), Some(db.name()));
        result.is_loaded
    };
    assert!(is_loaded().await);

    let server = store.maintenance().server();
    server
        .send(ToggleDatabasesStateOperation::new(db.name(), true))
        .await?;
    assert!(wait_until(Duration::from_secs(10), || async { !is_loaded().await }).await);
    server
        .send(ToggleDatabasesStateOperation::new(db.name(), false))
        .await?;
    // The server unloads a disabled database under a lock (ResourceCache.RemoveLockAndReturn):
    // the database stops counting as loaded when the lock is taken, but until it has closed,
    // every request to it fails with DatabaseDisabled ("has been unloaded and locked"), even
    // once it is enabled again. So the first request after enabling it may need to be retried.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match store
            .maintenance()
            .send(GetStatisticsOperation::new())
            .await
        {
            Ok(_) => break,
            Err(Error::DatabaseDisabled { .. }) if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(error) => return Err(error.into()),
        }
    }
    assert!(is_loaded().await);

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node PutSecretKeyCommandTests "rejects a key that is not 256 bits".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn rejects_a_secret_key_that_is_not_256_bits() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let mut command = PutSecretKeyCommand::new(
        format!("secret-{}", uuid::Uuid::new_v4().simple()),
        "AAAAAAAAAAAAAAAAAAAAAA==",
    );
    let error = store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("must be 256 bits, but was 128 bits")
            // Unsecured servers refuse secrets before looking at the key.
            || error.to_string().contains("HTTPS"),
        "{error}"
    );
    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_wait_for_a_raft_index_and_read_raw_results() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let result = store
        .maintenance()
        .server()
        .send(SetDatabasesLockOperation::new(
            db.name(),
            DatabaseLockMode::Unlock,
        ))
        .await;
    result?;
    let index = record_with_etag(&store, db.name()).await?.etag;

    let executor = store.request_executor(None)?;
    executor
        .execute(&mut WaitForRaftIndexCommand::new(index), None)
        .await?;

    let mut raw = GetRawStreamResultCommand::new("/build/version")?;
    executor.execute(&mut raw, None).await?;
    let version: serde_json::Value = serde_json::from_slice(&raw.into_result().expect("a body"))?;
    assert!(version["BuildVersion"].as_i64().is_some(), "{version}");

    let mut info = GetNodeInfoCommand::new();
    executor.execute(&mut info, None).await?;
    let info = info.into_result();
    let os = info.os_info.expect("the OS info");
    assert!(os.full_name.is_some(), "{os:?}");

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_configure_postgresql() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let configuration = PostgreSqlConfiguration::new([PostgreSqlUser::new("user", "pass")]);
    match store
        .maintenance()
        .send(ConfigurePostgreSqlOperation::new(configuration))
        .await
    {
        Err(error) if license_missing(&error) => {}
        Err(error) => {
            // The integration is off unless the server enables it.
            assert!(error.to_string().contains("PostgreSQL"), "{error}");
        }
        Ok(result) => {
            assert!(result.raft_command_index.unwrap_or_default() > 0);
            let integrations = record(&store, db.name()).await?.integrations.unwrap();
            let users = integrations
                .postgre_sql
                .unwrap()
                .authentication
                .unwrap()
                .users;
            assert_eq!(users[0].username.as_deref(), Some("user"));
        }
    }
    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn restoring_from_a_missing_backup_fails() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let restore = RestoreBackupConfiguration::new(
        format!("restored_{}", uuid::Uuid::new_v4().simple()),
        "/nonexistent/backups",
    );
    let result = store
        .maintenance()
        .server()
        .start(RestoreBackupOperation::new(restore))
        .await;
    match result {
        Err(error) => assert!(error.to_string().contains("nonexistent"), "{error}"),
        Ok(operation) => {
            let error = operation
                .wait_for_completion_with_timeout(Duration::from_secs(30))
                .await
                .unwrap_err();
            assert!(error.to_string().contains("nonexistent"), "{error}");
        }
    }
    store.close().await;
    db.delete().await?;
    Ok(())
}

/// Creating a database and deleting it again, through the operations in this phase.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn creates_databases_that_pick_up_server_wide_state() -> TestResult {
    let server = ravendb_test_driver::TestServer::shared().await?;
    let store = server.store()?;
    let name = format!("rust_client_{}", uuid::Uuid::new_v4().simple());
    let operations = store.maintenance().server();
    operations
        .send(CreateDatabaseOperation::new(DatabaseRecord::new(&name))?)
        .await?;
    operations
        .send(ToggleDatabasesStateOperation::many([name.as_str()], true)?)
        .await?;
    assert!(record(&store, &name).await?.disabled);
    operations
        .send(DeleteDatabasesOperation::new(&name, true))
        .await?;
    store.close().await;
    Ok(())
}
