//! Checks every request in `tests/fixtures/server_wide/requests.json` against the Rust
//! command built from the same inputs, and the DTO files next to it against the Rust types.
//! The fixtures were captured from `RavenDB.Client` 6.2.24 by the generator in
//! `tests/fixtures/server_wide/generator`; the inputs of each case are repeated here.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::configuration::ClientConfiguration;
use crate::documents::operations::integrations::postgresql::ConfigurePostgreSqlOperation;
use crate::http::{
    LoadBalanceBehavior, RavenCommand, ReadBalanceBehavior, ResponseType, ServerNode,
};
use crate::serde::format_time_span;
use crate::server_wide::commands::cluster::{
    AddClusterNodeCommand, DemoteClusterNodeCommand, PromoteClusterNodeCommand,
    RemoveClusterNodeCommand,
};
use crate::server_wide::commands::{
    GetRawStreamResultCommand, IsDatabaseLoadedCommand, PutSecretKeyCommand,
    WaitForRaftIndexCommand,
};
use crate::server_wide::operations::analyzers::{
    DeleteServerWideAnalyzerOperation, PutServerWideAnalyzersOperation,
};
use crate::server_wide::operations::certificates::{
    CertificateDefinition, CreateClientCertificateOperation, DatabaseAccess,
    DeleteCertificateOperation, EditClientCertificateOperation, EditClientCertificateParameters,
    GetCertificateMetadataOperation, GetCertificateOperation, GetCertificatesMetadataOperation,
    GetCertificatesOperation, PutClientCertificateOperation, ReplaceClusterCertificateOperation,
    SecurityClearance,
};
use crate::server_wide::operations::configuration::{
    GetDatabaseSettingsOperation, GetServerWideBackupConfigurationOperation,
    GetServerWideBackupConfigurationsOperation, GetServerWideClientConfigurationOperation,
    PutDatabaseSettingsOperation, PutServerWideBackupConfigurationOperation,
    PutServerWideClientConfigurationOperation, ServerWideBackupConfiguration,
};
use crate::server_wide::operations::documents_compression::UpdateDocumentsCompressionConfigurationOperation;
use crate::server_wide::operations::integrations::postgresql::{
    PostgreSqlConfiguration, PostgreSqlUser,
};
use crate::server_wide::operations::logs::{
    GetLogsConfigurationOperation, LogMode, SetLogsConfigurationOperation,
    SetLogsConfigurationParameters,
};
use crate::server_wide::operations::migration::{
    OfflineMigrationConfiguration, OfflineMigrationOperation,
};
use crate::server_wide::operations::ongoing_tasks::{
    DeleteServerWideTaskOperation, GetServerWideExternalReplicationOperation,
    GetServerWideExternalReplicationsOperation, OngoingTaskType,
    PutServerWideExternalReplicationOperation, ServerWideExternalReplication,
    ToggleServerWideTaskStateOperation,
};
use crate::server_wide::operations::sorters::{
    DeleteServerWideSorterOperation, PutServerWideSortersOperation,
};
use crate::server_wide::operations::traffic_watch::{
    GetTrafficWatchConfigurationOperation, PutTrafficWatchConfigurationOperation,
    TrafficWatchChangeType, TrafficWatchConfiguration, TrafficWatchMode,
};
use crate::server_wide::operations::{
    AddDatabaseNodeOperation, ConfigureRevisionsForConflictsOperation, CreateDatabaseOperation,
    DatabaseRecordBuilder, ModifyConflictSolverOperation, ModifyDatabaseTopologyOperation,
    PromoteDatabaseNodeOperation, ReorderDatabaseMembersOperation, RestoreBackupOperation,
    ServerOperation, SetDatabaseDynamicDistributionOperation, SetDatabasesLockOperation,
    SetDatabasesLockParameters, ToggleDatabasesStateOperation, UpdateDatabaseOperation,
    UpdateUnusedDatabasesOperation,
};
use crate::server_wide::sharding::{
    AddDatabaseShardOperation, AddNodeToOrchestratorTopologyOperation,
    AddPrefixedShardingSettingOperation, DeletePrefixedShardingSettingOperation, MigrationStatus,
    OrchestratorConfiguration, OrchestratorTopology, PrefixedShardingSetting,
    RemoveNodeFromOrchestratorTopologyOperation, ShardBucketMigration, ShardBucketRange,
    ShardingConfiguration, UpdatePrefixedShardingSettingOperation,
};
use crate::server_wide::{
    ConflictSolver, DatabaseLockMode, DatabaseRecord, DatabaseRecordWithEtag, DatabaseTopology,
    DocumentsCompressionConfiguration, ScriptResolver,
};
use chrono::{DateTime, TimeZone, Utc};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashMap};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

static FIXTURES: LazyLock<Map<String, Value>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../tests/fixtures/server_wide/requests.json"
    ))
    .unwrap()
});

const CLIENT_PEM: &str = include_str!("../../tests/fixtures/server_wide/generator/client.pem");

/// The cases checked so far, to assert at the end that none was skipped by accident.
static CHECKED: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(Mutex::default);

fn node() -> ServerNode {
    ServerNode::new("http://127.0.0.1:8080", "db")
}

fn conventions() -> DocumentConventions {
    DocumentConventions::default()
}

fn server<O: ServerOperation>(operation: O) -> O::Command {
    operation.get_command(&conventions()).unwrap()
}

fn maintenance<O: MaintenanceOperation>(operation: O) -> O::Command {
    operation.get_command(&conventions()).unwrap()
}

fn fixed_time() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2024, 1, 2, 3, 4, 5).unwrap()
}

fn resolver(script: &str) -> ScriptResolver {
    let mut resolver = ScriptResolver::new(script);
    resolver.last_modified_time = fixed_time();
    resolver
}

/// Header names as C# writes them (the `http` crate keeps them lowercase).
fn canonical_header(name: &str) -> String {
    match name {
        "etag" => "ETag".to_owned(),
        "content-type" => "Content-Type".to_owned(),
        other => other.to_owned(),
    }
}

/// How the body is compared: byte for byte, or as JSON (for bodies whose objects come from a
/// `serde_json::Map`, which orders its keys).
#[derive(Clone, Copy, PartialEq)]
enum Body {
    Exact,
    Json,
}

fn check(case: &str, command: &impl RavenCommand) {
    check_with(case, command, Body::Exact);
}

fn check_with(case: &str, command: &impl RavenCommand, compare: Body) {
    let expected = FIXTURES
        .get(case)
        .unwrap_or_else(|| panic!("no fixture named {case}"));
    assert!(
        expected.get("error").is_none(),
        "{case}: the generator failed: {}",
        expected["error"]
    );
    let request = command.create_request(&node()).unwrap();
    assert_eq!(
        request.method.as_str(),
        expected["method"],
        "{case}: method"
    );
    assert_eq!(
        request.url,
        expected["url"].as_str().unwrap(),
        "{case}: url"
    );

    let headers: Map<String, Value> = request
        .headers
        .iter()
        .map(|(name, value)| {
            (
                canonical_header(name.as_str()),
                Value::String(value.to_str().unwrap().to_owned()),
            )
        })
        .collect();
    // C#'s content classes compute Content-Length; reqwest sets it when sending.
    let mut expected_headers = expected["headers"].as_object().unwrap().clone();
    expected_headers.remove("Content-Length");
    assert_eq!(headers, expected_headers, "{case}: headers");

    let body = request
        .body
        .as_ref()
        .map(|b| String::from_utf8(b.as_bytes().to_vec()).unwrap());
    match compare {
        Body::Exact => {
            assert_eq!(body.as_deref(), expected["body"].as_str(), "{case}: body");
        }
        Body::Json => {
            let actual: Value = serde_json::from_str(body.as_deref().unwrap()).unwrap();
            let wanted: Value = serde_json::from_str(expected["body"].as_str().unwrap()).unwrap();
            assert_eq!(actual, wanted, "{case}: body");
        }
    }

    assert_eq!(
        command.is_read_request(),
        expected["is_read_request"],
        "{case}: is_read_request"
    );
    let response_type = match command.response_type() {
        ResponseType::Empty => "Empty",
        ResponseType::Object => "Object",
        ResponseType::Raw => "Raw",
    };
    assert_eq!(
        response_type, expected["response_type"],
        "{case}: response_type"
    );
    assert_eq!(
        command.selected_node_tag(),
        expected["selected_node_tag"].as_str(),
        "{case}: selected_node_tag"
    );
    assert_eq!(
        command.timeout().map(|t| format_time_span(&t)).as_deref(),
        expected["timeout"].as_str(),
        "{case}: timeout"
    );
    assert_eq!(
        command.raft_unique_request_id().is_some(),
        expected["raft"],
        "{case}: raft"
    );
    CHECKED.lock().unwrap().insert(case.to_owned());
}

#[test]
fn database_lifecycle() {
    check(
        "add_database_node",
        &server(AddDatabaseNodeOperation::new("db", None).unwrap()),
    );
    check(
        "add_database_node_with_node",
        &server(AddDatabaseNodeOperation::new("db", Some("B")).unwrap()),
    );
    check(
        "add_database_node_shard",
        &server(AddDatabaseNodeOperation::for_shard("db", 1, Some("B")).unwrap()),
    );
    check(
        "promote_database_node",
        &server(PromoteDatabaseNodeOperation::new("db", "B").unwrap()),
    );
    check(
        "promote_database_node_shard",
        &server(PromoteDatabaseNodeOperation::for_shard("db", 2, "C").unwrap()),
    );
    check(
        "reorder_database_members",
        &server(ReorderDatabaseMembersOperation::new("db", ["B", "A", "C"]).unwrap()),
    );
    check(
        "reorder_database_members_fixed",
        &server(ReorderDatabaseMembersOperation::with_fixed("db", ["B", "A"], true).unwrap()),
    );

    let mut topology = DatabaseTopology::new();
    topology.members = vec!["A".into(), "B".into()];
    topology.promotables = vec!["C".into()];
    topology.replication_factor = 3;
    topology.dynamic_nodes_distribution = true;
    topology.priority_order = Some(vec!["B".into(), "A".into()]);
    check(
        "modify_database_topology",
        &server(ModifyDatabaseTopologyOperation::new("db", topology).unwrap()),
    );
    let mut topology = DatabaseTopology::new();
    topology.members = vec!["A".into()];
    check(
        "modify_database_topology_shard",
        &server(ModifyDatabaseTopologyOperation::for_shard("db", 1, topology).unwrap()),
    );

    check(
        "toggle_databases_state_disable",
        &server(ToggleDatabasesStateOperation::new("db", true)),
    );
    check(
        "toggle_databases_state_enable_many",
        &server(ToggleDatabasesStateOperation::many(["a", "b"], false).unwrap()),
    );
    check(
        "set_database_dynamic_distribution",
        &server(SetDatabaseDynamicDistributionOperation::new("db", true).unwrap()),
    );
    check(
        "set_database_dynamic_distribution_off",
        &server(SetDatabaseDynamicDistributionOperation::new("db", false).unwrap()),
    );
    check(
        "set_databases_lock",
        &server(SetDatabasesLockOperation::new(
            "db",
            DatabaseLockMode::PreventDeletesError,
        )),
    );
    check(
        "set_databases_lock_parameters",
        &server(
            SetDatabasesLockOperation::with_parameters(SetDatabasesLockParameters::new(
                ["a", "b"],
                DatabaseLockMode::PreventDeletesIgnore,
            ))
            .unwrap(),
        ),
    );

    let mut record = DatabaseRecord::new("db");
    let mut topology = DatabaseTopology::new();
    topology.members = vec!["A".into()];
    record.topology = Some(topology);
    check(
        "update_database",
        &server(UpdateDatabaseOperation::new(record, 7).unwrap()),
    );
    check(
        "update_database_replication_factor",
        &server(
            UpdateDatabaseOperation::with_replication_factor(DatabaseRecord::new("db"), 2, 7)
                .unwrap(),
        ),
    );
    check(
        "update_unused_databases",
        &server(UpdateUnusedDatabasesOperation::new("db", ["aaaaaaaaaaaaaaaaaaaaaa"]).unwrap()),
    );
    check(
        "update_unused_databases_validate",
        &server(
            UpdateUnusedDatabasesOperation::new(
                "db",
                ["aaaaaaaaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbbbbbbbb"],
            )
            .unwrap()
            .validate(true),
        ),
    );

    let scripts = HashMap::from([("Users".to_owned(), resolver("return docs[0];"))]);
    check(
        "modify_conflict_solver",
        &server(ModifyConflictSolverOperation::new("db", Some(scripts), true).unwrap()),
    );
    check(
        "modify_conflict_solver_latest",
        &server(ModifyConflictSolverOperation::new("db", None, true).unwrap()),
    );

    // RevisionsCollectionConfiguration, as C# writes it.
    #[derive(Serialize)]
    #[serde(rename_all = "PascalCase")]
    struct Revisions {
        minimum_revisions_to_keep: Option<i64>,
        #[serde(with = "crate::serde::time_span::option")]
        minimum_revision_age_to_keep: Option<Duration>,
        disabled: bool,
        purge_on_delete: bool,
        maximum_revisions_to_delete_upon_document_update: Option<i64>,
    }
    check(
        "configure_revisions_for_conflicts",
        &server(
            ConfigureRevisionsForConflictsOperation::new(
                "db",
                &Revisions {
                    minimum_revisions_to_keep: Some(5),
                    minimum_revision_age_to_keep: Some(Duration::from_secs(86_400)),
                    disabled: false,
                    purge_on_delete: true,
                    maximum_revisions_to_delete_upon_document_update: None,
                },
            )
            .unwrap(),
        ),
    );

    // RestoreBackupConfiguration, as C# writes it.
    #[derive(Serialize)]
    #[serde(rename_all = "PascalCase")]
    struct Restore {
        backup_location: &'static str,
        r#type: &'static str,
        database_name: &'static str,
        last_file_name_to_restore: Option<String>,
        data_directory: Option<String>,
        encryption_key: Option<String>,
        disable_ongoing_tasks: bool,
        skip_indexes: bool,
        shard_restore_settings: Option<Value>,
        backup_encryption_settings: Option<Value>,
        max_read_ops_per_second: Option<i32>,
    }
    let restore = Restore {
        backup_location: "/backups/db",
        r#type: "Local",
        database_name: "db",
        last_file_name_to_restore: None,
        data_directory: None,
        encryption_key: None,
        disable_ongoing_tasks: false,
        skip_indexes: false,
        shard_restore_settings: None,
        backup_encryption_settings: None,
        max_read_ops_per_second: None,
    };
    check(
        "restore_backup",
        &server(RestoreBackupOperation::new(&restore).unwrap()),
    );
    check(
        "restore_backup_node",
        &server(RestoreBackupOperation::new(&restore).unwrap().on_node("B")),
    );

    check(
        "update_documents_compression",
        &maintenance(UpdateDocumentsCompressionConfigurationOperation::new(
            DocumentsCompressionConfiguration::new(true, ["Users", "Orders"]),
        )),
    );
    check(
        "configure_postgresql",
        &maintenance(ConfigurePostgreSqlOperation::new(
            PostgreSqlConfiguration::new([PostgreSqlUser::new("user", "pass")]),
        )),
    );
}

#[test]
fn configuration() {
    check(
        "get_database_settings",
        &maintenance(GetDatabaseSettingsOperation::new("db")),
    );
    check(
        "put_database_settings",
        &maintenance(PutDatabaseSettingsOperation::new(
            "db",
            [
                ("Storage.PrefetchResetThresholdInGb", "10"),
                ("Indexing.MapBatchSize", "128"),
            ],
        )),
    );
    check(
        "get_server_wide_client_configuration",
        &server(GetServerWideClientConfigurationOperation::new()),
    );
    let mut client = ClientConfiguration::default();
    client.max_number_of_requests_per_session = Some(50);
    client.read_balance_behavior = Some(ReadBalanceBehavior::RoundRobin);
    client.load_balance_behavior = Some(LoadBalanceBehavior::UseSessionContext);
    client.load_balancer_context_seed = Some(5);
    client.set_identity_parts_separator(Some('-')).unwrap();
    check(
        "put_server_wide_client_configuration",
        &server(PutServerWideClientConfigurationOperation::new(client)),
    );

    check(
        "get_server_wide_backup_configurations",
        &server(GetServerWideBackupConfigurationsOperation::new()),
    );
    check(
        "get_server_wide_backup_configuration",
        &server(GetServerWideBackupConfigurationOperation::new(
            "Backup w/ name",
        )),
    );
    let backup = ServerWideBackupConfiguration::new(&serde_json::json!({
        "ExcludedDatabases": ["excluded"],
        "Name": null,
        "TaskId": 0,
        "Disabled": false,
        "MentorNode": null,
        "PinToMentorNode": false,
        "RetentionPolicy": null,
        "CreatedAt": null,
        "FullBackupFrequency": "0 2 * * 0",
        "IncrementalBackupFrequency": "0 2 * * 1",
        "BackupType": "Backup",
        "BackupUploadMode": "Default",
        "SnapshotSettings": null,
        "BackupEncryptionSettings": null,
        "MaxReadOpsPerSecond": null,
        "LocalSettings": {"FolderPath": "/backups", "ShardNumber": null, "Disabled": false, "GetBackupConfigurationScript": null},
        "S3Settings": null,
        "GlacierSettings": null,
        "AzureSettings": null,
        "FtpSettings": null,
        "GoogleCloudSettings": null,
    }))
    .unwrap();
    check_with(
        "put_server_wide_backup_configuration",
        &server(PutServerWideBackupConfigurationOperation::new(backup)),
        Body::Json,
    );

    check(
        "get_server_wide_external_replications",
        &server(GetServerWideExternalReplicationsOperation::new()),
    );
    check(
        "get_server_wide_external_replication",
        &server(GetServerWideExternalReplicationOperation::new(
            "Replication w/ name",
        )),
    );
    let mut replication = ServerWideExternalReplication::new(["http://b:8080", "http://c:8080"]);
    replication.name = Some("to backup site".into());
    replication.mentor_node = Some("A".into());
    replication.pin_to_mentor_node = true;
    replication.delay_replication_for = Duration::from_secs(300);
    replication.excluded_databases = Some(vec!["excluded".into()]);
    check(
        "put_server_wide_external_replication",
        &server(PutServerWideExternalReplicationOperation::new(replication)),
    );
    check(
        "delete_server_wide_task",
        &server(DeleteServerWideTaskOperation::new(
            "Backup w/ name",
            OngoingTaskType::Backup,
        )),
    );
    check(
        "toggle_server_wide_task_state",
        &server(ToggleServerWideTaskStateOperation::new(
            "Replication w/ name",
            OngoingTaskType::Replication,
            true,
        )),
    );

    #[derive(Serialize)]
    #[serde(rename_all = "PascalCase")]
    struct Definition {
        name: &'static str,
        code: &'static str,
    }
    check(
        "put_server_wide_analyzers",
        &server(
            PutServerWideAnalyzersOperation::new([
                Definition {
                    name: "MyAnalyzer",
                    code: "code 1",
                },
                Definition {
                    name: "Other",
                    code: "code 2",
                },
            ])
            .unwrap(),
        ),
    );
    check(
        "delete_server_wide_analyzer",
        &server(DeleteServerWideAnalyzerOperation::new("My Analyzer")),
    );
    check(
        "put_server_wide_sorters",
        &server(
            PutServerWideSortersOperation::new([Definition {
                name: "MySorter",
                code: "code",
            }])
            .unwrap(),
        ),
    );
    check(
        "delete_server_wide_sorter",
        &server(DeleteServerWideSorterOperation::new("My Sorter")),
    );
}

#[test]
fn logs_and_traffic_watch() {
    check(
        "get_logs_configuration",
        &server(GetLogsConfigurationOperation::new()),
    );
    let mut parameters = SetLogsConfigurationParameters::new(LogMode::Information);
    parameters.retention_time = Some(Duration::from_secs(3 * 86_400));
    parameters.retention_size = Some(512 * 1024 * 1024);
    parameters.compress = true;
    check(
        "set_logs_configuration",
        &server(SetLogsConfigurationOperation::new(parameters)),
    );
    check(
        "set_logs_configuration_defaults",
        &server(SetLogsConfigurationOperation::new(
            SetLogsConfigurationParameters::new(LogMode::None),
        )),
    );

    check(
        "get_traffic_watch_configuration",
        &server(GetTrafficWatchConfigurationOperation::new()),
    );
    let mut configuration = TrafficWatchConfiguration::new(TrafficWatchMode::ToLogFile);
    configuration.databases = Some(vec!["db1".into(), "db2".into()]);
    configuration.status_codes = Some(vec![200, 404]);
    configuration.minimum_response_size_in_bytes = 11;
    configuration.minimum_request_size_in_bytes = 22;
    configuration.minimum_duration_in_ms = 33;
    configuration.http_methods = Some(vec!["GET".into(), "POST".into()]);
    configuration.change_types = Some(vec![
        TrafficWatchChangeType::Queries,
        TrafficWatchChangeType::Documents,
    ]);
    configuration.certificate_thumbprints = Some(vec!["0123456789ABCDEF".into()]);
    configuration.persist = true;
    check(
        "put_traffic_watch_configuration",
        &server(PutTrafficWatchConfigurationOperation::new(configuration)),
    );
    check(
        "put_traffic_watch_configuration_defaults",
        &server(PutTrafficWatchConfigurationOperation::new(
            TrafficWatchConfiguration::new(TrafficWatchMode::Off),
        )),
    );
}

#[test]
fn certificates() {
    check(
        "create_client_certificate",
        &server(
            CreateClientCertificateOperation::new(
                "client 1",
                [
                    ("db1", DatabaseAccess::ReadWrite),
                    ("db2", DatabaseAccess::Admin),
                    ("db3", DatabaseAccess::Read),
                ],
                SecurityClearance::ValidUser,
            )
            .password("secret"),
        ),
    );
    check(
        "create_client_certificate_no_password",
        &server(CreateClientCertificateOperation::new(
            "admin",
            Vec::<(String, DatabaseAccess)>::new(),
            SecurityClearance::ClusterAdmin,
        )),
    );
    check(
        "put_client_certificate",
        &server(
            PutClientCertificateOperation::from_pem(
                "client 2",
                CLIENT_PEM,
                [("db1", DatabaseAccess::Read)],
                SecurityClearance::ValidUser,
            )
            .unwrap(),
        ),
    );
    check(
        "put_client_certificate_two_factor",
        &server(
            PutClientCertificateOperation::from_pem(
                "client 2",
                CLIENT_PEM,
                Vec::<(String, DatabaseAccess)>::new(),
                SecurityClearance::Operator,
            )
            .unwrap()
            .two_factor_authentication_key("JBSWY3DPEHPK3PXP"),
        ),
    );
    check(
        "delete_certificate",
        &server(DeleteCertificateOperation::new("0123456789ABCDEF")),
    );
    check(
        "edit_client_certificate",
        &server(EditClientCertificateOperation::new(
            EditClientCertificateParameters::new(
                "0123456789ABCDEF",
                "renamed",
                [
                    ("db1", DatabaseAccess::Admin),
                    ("db2", DatabaseAccess::Read),
                ],
                SecurityClearance::ValidUser,
            ),
        )),
    );
    check(
        "get_certificate",
        &server(GetCertificateOperation::new("0123456789ABCDEF")),
    );
    check(
        "get_certificates",
        &server(GetCertificatesOperation::new(5, 10)),
    );
    check(
        "get_certificate_metadata",
        &server(GetCertificateMetadataOperation::new("0123456789ABCDEF")),
    );
    check(
        "get_certificates_metadata",
        &server(GetCertificatesMetadataOperation::new()),
    );
    check(
        "get_certificates_metadata_name",
        &server(GetCertificatesMetadataOperation::with_name("client 1")),
    );
    check(
        "replace_cluster_certificate",
        &server(ReplaceClusterCertificateOperation::new(
            vec![1, 2, 3, 250],
            true,
        )),
    );
    check(
        "replace_cluster_certificate_later",
        &server(ReplaceClusterCertificateOperation::new(vec![9], false)),
    );
}

#[test]
fn migration() {
    let mut configuration = OfflineMigrationConfiguration::new(
        "/data/old",
        "/tools/Raven.StorageExporter.exe",
        DatabaseRecord::new("migrated"),
    );
    configuration.batch_size = Some(100);
    configuration.is_compressed = true;
    configuration.timeout = Some(Duration::from_secs(600));
    check(
        "offline_migration",
        &server(OfflineMigrationOperation::new(configuration)),
    );
}

#[test]
fn commands() {
    check(
        "add_cluster_node",
        &AddClusterNodeCommand::new("http://c:8080/a b", None, false),
    );
    check(
        "add_cluster_node_watcher",
        &AddClusterNodeCommand::new("http://d:8080", Some("D"), true),
    );
    check("remove_cluster_node", &RemoveClusterNodeCommand::new("C"));
    check("promote_cluster_node", &PromoteClusterNodeCommand::new("C"));
    check("demote_cluster_node", &DemoteClusterNodeCommand::new("C"));
    check("is_database_loaded", &IsDatabaseLoadedCommand::new());
    check(
        "put_secret_key",
        &PutSecretKeyCommand::new("db", "c2VjcmV0"),
    );
    check(
        "put_secret_key_overwrite",
        &PutSecretKeyCommand::new("db", "c2VjcmV0").overwrite(true),
    );
    check("wait_for_raft_index", &WaitForRaftIndexCommand::new(42));
    check(
        "wait_for_raft_index_node",
        &WaitForRaftIndexCommand::on_node(42, "B"),
    );
    check(
        "get_raw_stream_result",
        &GetRawStreamResultCommand::new("/admin/debug/info-package").unwrap(),
    );
    check(
        "get_raw_stream_result_relative",
        &GetRawStreamResultCommand::new("debug/routes")
            .unwrap()
            .body("payload")
            .method(http::Method::POST),
    );
}

#[test]
fn sharding() {
    check(
        "add_database_shard",
        &server(AddDatabaseShardOperation::new("db").unwrap()),
    );
    check(
        "add_database_shard_number",
        &server(
            AddDatabaseShardOperation::new("db")
                .unwrap()
                .shard_number(3)
                .dynamic_node_distribution(true),
        ),
    );
    check(
        "add_database_shard_nodes",
        &server(
            AddDatabaseShardOperation::new("db")
                .unwrap()
                .nodes(["A", "B c"])
                .shard_number(2),
        ),
    );
    check(
        "add_database_shard_replication_factor",
        &server(
            AddDatabaseShardOperation::new("db")
                .unwrap()
                .replication_factor(2)
                .dynamic_node_distribution(false),
        ),
    );
    check(
        "add_node_to_orchestrator_topology",
        &server(AddNodeToOrchestratorTopologyOperation::new("db", None).unwrap()),
    );
    check(
        "add_node_to_orchestrator_topology_node",
        &server(AddNodeToOrchestratorTopologyOperation::new("db", Some("B")).unwrap()),
    );
    check(
        "remove_node_from_orchestrator_topology",
        &server(RemoveNodeFromOrchestratorTopologyOperation::new("db", "B").unwrap()),
    );
    check(
        "add_prefixed_sharding_setting",
        &maintenance(AddPrefixedShardingSettingOperation::new(
            PrefixedShardingSetting::new("users/", [0, 2]),
        )),
    );
    check(
        "update_prefixed_sharding_setting",
        &maintenance(UpdatePrefixedShardingSettingOperation::new(
            PrefixedShardingSetting::new("users/", [1]),
        )),
    );
    check(
        "delete_prefixed_sharding_setting",
        &maintenance(DeletePrefixedShardingSettingOperation::new("users/").unwrap()),
    );

    let mut shard_1 = DatabaseTopology::new();
    shard_1.members = vec!["B".into()];
    let record = DatabaseRecordBuilder::sharded("db", |s| {
        s.orchestrator(|o| o.add_node("A")?.add_node("B"))?
            .add_shard(0, |t| t.add_node("A"))?
            .add_shard_topology(1, shard_1)?
            .add_shard(2, |t| {
                t.add_node("A")?
                    .add_node("B")?
                    .enable_dynamic_nodes_distribution()
            })
    })
    .unwrap();
    check(
        "create_sharded_database",
        &server(CreateDatabaseOperation::new(record).unwrap()),
    );

    let mut sharding = ShardingConfiguration::new();
    sharding.shards = Some(
        [(0, DatabaseTopology::new()), (1, DatabaseTopology::new())]
            .into_iter()
            .collect(),
    );
    sharding.prefixed = Some(vec![PrefixedShardingSetting::new("users/", [1])]);
    let mut record = DatabaseRecord::new("db");
    record.sharding = Some(sharding);
    check(
        "create_sharded_database_prefixed",
        &server(CreateDatabaseOperation::new(record).unwrap()),
    );
}

#[test]
fn every_fixture_has_a_check() {
    database_lifecycle();
    configuration();
    logs_and_traffic_watch();
    certificates();
    migration();
    commands();
    sharding();
    let checked = CHECKED.lock().unwrap();
    let missing: Vec<_> = FIXTURES
        .keys()
        .filter(|case| !checked.contains(*case))
        .collect();
    assert!(missing.is_empty(), "fixtures without a check: {missing:?}");
}

// ---------------------------------------------------------------- DTOs

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/tests/fixtures/server_wide/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn sharded_record_round_trips_byte_for_byte() {
    let json = fixture("database_record_sharded.json");
    let record: DatabaseRecord = serde_json::from_str(&json).unwrap();
    assert!(record.is_sharded());
    let sharding = record.sharding.as_ref().unwrap();
    assert_eq!(sharding.bucket_ranges[1], ShardBucketRange::new(524_288, 1));
    assert_eq!(sharding.migration_cut_off_index, 3);
    let migration = &sharding.bucket_migrations.as_ref().unwrap()[&5];
    assert_eq!(migration.status, MigrationStatus::Moving);
    assert!(migration.is_active());
    assert_eq!(
        record
            .conflict_solver_config
            .as_ref()
            .unwrap()
            .resolve_by_collection
            .as_ref()
            .unwrap()["Users"],
        resolver("return docs[0];")
    );
    let users = &record
        .integrations
        .as_ref()
        .unwrap()
        .postgre_sql
        .as_ref()
        .unwrap()
        .authentication
        .as_ref()
        .unwrap()
        .users;
    assert_eq!(users[0].username.as_deref(), Some("user"));
    assert_eq!(serde_json::to_string(&record).unwrap(), json);

    // GetDatabaseRecord answers with the record and its etag (a flattened struct).
    let with_etag: DatabaseRecordWithEtag =
        serde_json::from_str(&json.replacen('{', r#"{"Etag":5,"#, 1)).unwrap();
    assert_eq!(with_etag.etag, 5);
    assert_eq!(with_etag.sharding, record.sharding);

    // The same record built in Rust.
    let mut orchestrator = OrchestratorTopology::new();
    orchestrator.members = vec!["A".into()];
    let mut shard = DatabaseTopology::new();
    shard.members = vec!["A".into()];
    let mut built = ShardingConfiguration::new();
    built.orchestrator = Some(OrchestratorConfiguration::new(orchestrator));
    built.shards = Some([(0, shard.clone()), (1, shard)].into_iter().collect());
    built.bucket_ranges = vec![
        ShardBucketRange::new(0, 0),
        ShardBucketRange::new(524_288, 1),
    ];
    built.prefixed = Some(vec![PrefixedShardingSetting::new("users/", [1])]);
    let migration = ShardBucketMigration {
        bucket: 5,
        destination_shard: 1,
        migration_index: 9,
        status: MigrationStatus::Moving,
        mentor_node: Some("A".into()),
        ..Default::default()
    };
    built.bucket_migrations = Some([(5, migration)].into_iter().collect());
    built.migration_cut_off_index = 3;
    built.database_id = Some("dbid".into());
    assert_eq!(&built, sharding);
    let mut solver = ConflictSolver::new();
    solver.resolve_to_latest = true;
    solver.resolve_by_collection = Some(HashMap::from([(
        "Users".to_owned(),
        resolver("return docs[0];"),
    )]));
    assert_eq!(record.conflict_solver_config, Some(solver));
}

#[test]
fn dtos_round_trip_byte_for_byte() {
    let json = fixture("certificate_definition.json");
    let definition: CertificateDefinition = serde_json::from_str(&json).unwrap();
    assert_eq!(definition.not_after, Some(fixed_time()));
    assert_eq!(serde_json::to_string(&definition).unwrap(), json);

    let json = fixture("server_wide_external_replication.json");
    let replication: ServerWideExternalReplication = serde_json::from_str(&json).unwrap();
    assert_eq!(replication.delay_replication_for, Duration::from_secs(90));
    assert_eq!(serde_json::to_string(&replication).unwrap(), json);

    let json = fixture("offline_migration_configuration.json");
    let configuration: OfflineMigrationConfiguration = serde_json::from_str(&json).unwrap();
    assert_eq!(configuration.encryption_key_bits_size, Some(256));
    assert_eq!(serde_json::to_string(&configuration).unwrap(), json);
}
