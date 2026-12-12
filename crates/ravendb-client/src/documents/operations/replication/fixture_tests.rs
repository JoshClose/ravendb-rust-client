//! Checks the replication commands and DTOs against
//! `tests/fixtures/ongoing_tasks/replication.json`, captured from `RavenDB.Client` 7.2.11; the
//! inputs of each case are repeated here.

use super::*;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::task_fixtures::{Fixtures, maintenance};
use std::time::Duration;

const FIXTURES: &str = include_str!("../../../../tests/fixtures/ongoing_tasks/replication.json");

fn strings(values: &[&str]) -> Option<Vec<String>> {
    Some(values.iter().map(|v| (*v).to_owned()).collect())
}

fn external() -> ExternalReplication {
    let mut external = ExternalReplication::new("target", "cs").unwrap();
    external.name = Some("to-target".into());
    external.url = Some("http://b:8080//".into());
    external.task_id = 7;
    external.mentor_node = Some("B".into());
    external.pin_to_mentor_node = true;
    external.delay_replication_for = Duration::from_secs(90 * 60);
    external
}

fn definition() -> PullReplicationDefinition {
    let mut definition =
        PullReplicationDefinition::with_delay("hub", Duration::from_secs(30), Some("A".into()));
    definition.task_id = 3;
    definition.disabled = true;
    definition.pin_to_mentor_node = true;
    definition.mode = PullReplicationMode::SINK_TO_HUB;
    definition.with_filtering = true;
    definition.prevent_deletions_mode = PreventDeletionsMode::PREVENT_SINK_TO_HUB_DELETIONS;
    definition
}

fn error_of<T: std::fmt::Debug>(result: crate::Result<T>) -> String {
    result.unwrap_err().to_string()
}

/// The message C# recorded, without the exception type.
fn csharp_message(fixtures: &Fixtures, case: &str) -> String {
    let error = fixtures.error(case);
    error.split_once(": ").map_or(error, |(_, m)| m).to_owned()
}

fn check_dtos(fixtures: &Fixtures) {
    fixtures.assert_json("external_replication", &external());
    fixtures.assert_json(
        "external_replication_default",
        &ExternalReplication::default(),
    );

    let mut sink = PullReplicationAsSink::new("hub-db", "hub-cs", "hub").unwrap();
    sink.name = Some("sink".into());
    sink.url = Some("http://c:8080/".into());
    sink.mode = PullReplicationMode::HUB_TO_SINK | PullReplicationMode::SINK_TO_HUB;
    sink.allowed_hub_to_sink_paths = strings(&["users/*"]);
    sink.allowed_sink_to_hub_paths = strings(&["orders/*", "x"]);
    sink.certificate_with_private_key = Some("Y2VydA==".into());
    sink.certificate_password = Some("secret".into());
    sink.access_name = Some("access".into());
    fixtures.assert_json("pull_replication_as_sink", &sink);
    let read: PullReplicationAsSink =
        serde_json::from_str(fixtures.json("pull_replication_as_sink")).unwrap();
    sink.url = Some("http://c:8080".into());
    assert_eq!(read, sink);

    let mut none = PullReplicationAsSink::default();
    none.hub_name = Some("hub".into());
    none.mode = PullReplicationMode::NONE;
    fixtures.assert_json("pull_replication_as_sink_none_mode", &none);

    fixtures.assert_json("pull_replication_definition", &definition());
    fixtures.assert_json(
        "pull_replication_definition_default",
        &PullReplicationDefinition::new("hub"),
    );
    let read: PullReplicationDefinition =
        serde_json::from_str(fixtures.json("pull_replication_definition")).unwrap();
    assert_eq!(read, definition());

    let mut internal = InternalReplication::default();
    internal.node_tag = Some("B".into());
    internal.url = Some("http://b:8080/".into());
    internal.database = Some("db".into());
    fixtures.assert_json("internal_replication", &internal);

    let mut access = ReplicationHubAccess::new("access", "Y2VydA==");
    access.allowed_hub_to_sink_paths = strings(&["users/*"]);
    fixtures.assert_json("replication_hub_access", &access);
}

#[test]
fn matches_csharp() {
    let fixtures = Fixtures::new(FIXTURES);
    check_dtos(&fixtures);

    fixtures.check(
        "update_external_replication",
        &maintenance(UpdateExternalReplicationOperation::new(external())),
    );
    fixtures.check(
        "update_external_replication_default",
        &maintenance(UpdateExternalReplicationOperation::new(
            ExternalReplication::new("target", "cs").unwrap(),
        )),
    );
    assert_eq!(
        error_of(ExternalReplication::new("target", "")),
        csharp_message(&fixtures, "external_replication_null_connection_string")
    );
    assert_eq!(
        error_of(ExternalReplication::new("", "cs")),
        csharp_message(&fixtures, "external_replication_null_database")
    );

    fixtures.check(
        "put_pull_replication_as_hub_name",
        &maintenance(PutPullReplicationAsHubOperation::new("hub").unwrap()),
    );
    fixtures.check(
        "put_pull_replication_as_hub_definition",
        &maintenance(PutPullReplicationAsHubOperation::with_definition(definition()).unwrap()),
    );
    assert_eq!(
        error_of(PutPullReplicationAsHubOperation::new("")),
        csharp_message(&fixtures, "put_pull_replication_as_hub_empty_name")
    );
    assert_eq!(
        error_of(PutPullReplicationAsHubOperation::with_definition(
            PullReplicationDefinition::default()
        )),
        csharp_message(
            &fixtures,
            "put_pull_replication_as_hub_empty_definition_name"
        )
    );

    let mut sink = PullReplicationAsSink::new("hub-db", "hub-cs", "hub").unwrap();
    sink.name = Some("sink".into());
    sink.allowed_hub_to_sink_paths = strings(&[" users/* ", "", "  "]);
    sink.allowed_sink_to_hub_paths = strings(&[" "]);
    fixtures.check(
        "update_pull_replication_as_sink",
        &maintenance(UpdatePullReplicationAsSinkOperation::new(sink).unwrap()),
    );
    let mut sink = PullReplicationAsSink::new("hub-db", "hub-cs", "hub").unwrap();
    sink.mode = PullReplicationMode::SINK_TO_HUB;
    sink.access_name = Some("access".into());
    fixtures.check(
        "update_pull_replication_as_sink_server_certificate",
        &maintenance(UpdatePullReplicationAsSinkOperation::with_server_certificate(sink).unwrap()),
    );
    let mut sink = PullReplicationAsSink::new("hub-db", "hub-cs", "hub").unwrap();
    sink.certificate_with_private_key = Some("Y2VydA==".into());
    assert_eq!(
        error_of(UpdatePullReplicationAsSinkOperation::with_server_certificate(sink)),
        csharp_message(
            &fixtures,
            "update_pull_replication_as_sink_certificate_and_server_certificate"
        )
    );
    let mut sink = PullReplicationAsSink::new("hub-db", "hub-cs", "hub").unwrap();
    sink.certificate_with_private_key = Some("fake-certificate-data".into());
    assert_eq!(
        error_of(UpdatePullReplicationAsSinkOperation::new(sink)),
        csharp_message(&fixtures, "update_pull_replication_as_sink_invalid_base64")
    );
    let mut sink = PullReplicationAsSink::default();
    sink.connection_string_name = Some("cs".into());
    assert_eq!(
        error_of(
            UpdatePullReplicationAsSinkOperation::new(sink)
                .unwrap()
                .get_command(&DocumentConventions::default())
        ),
        csharp_message(&fixtures, "update_pull_replication_as_sink_no_hub_name")
    );
    let mut sink = PullReplicationAsSink::new("hub-db", "hub-cs", "hub").unwrap();
    sink.allowed_hub_to_sink_paths = strings(&["users*"]);
    assert_eq!(
        error_of(
            UpdatePullReplicationAsSinkOperation::new(sink)
                .unwrap()
                .get_command(&DocumentConventions::default())
        ),
        csharp_message(&fixtures, "update_pull_replication_as_sink_invalid_path")
    );

    let mut access = ReplicationHubAccess::new("access", "Y2VydA==");
    access.allowed_hub_to_sink_paths = strings(&[" users/* ", ""]);
    access.allowed_sink_to_hub_paths = strings(&["  "]);
    fixtures.check(
        "register_replication_hub_access",
        &maintenance(RegisterReplicationHubAccessOperation::new("my hub/ü", access).unwrap()),
    );
    let mut access = ReplicationHubAccess {
        name: Some("access".into()),
        ..ReplicationHubAccess::default()
    };
    assert_eq!(
        error_of(RegisterReplicationHubAccessOperation::new(
            " ",
            access.clone()
        )),
        csharp_message(&fixtures, "register_replication_hub_access_blank_hub")
    );
    access.allowed_sink_to_hub_paths = strings(&["orders*"]);
    assert_eq!(
        error_of(
            RegisterReplicationHubAccessOperation::new("hub", access)
                .unwrap()
                .get_command(&DocumentConventions::default())
        ),
        csharp_message(&fixtures, "register_replication_hub_access_invalid_path")
    );

    fixtures.check(
        "unregister_replication_hub_access",
        &maintenance(UnregisterReplicationHubAccessOperation::new("my hub/ü", "AB CD").unwrap()),
    );
    assert_eq!(
        error_of(UnregisterReplicationHubAccessOperation::new(" ", "AB")),
        csharp_message(&fixtures, "unregister_replication_hub_access_blank_hub")
    );
    assert_eq!(
        error_of(UnregisterReplicationHubAccessOperation::new("hub", "")),
        csharp_message(
            &fixtures,
            "unregister_replication_hub_access_blank_thumbprint"
        )
    );

    fixtures.check(
        "get_replication_hub_access",
        &maintenance(GetReplicationHubAccessOperation::new("my hub/ü")),
    );
    fixtures.check(
        "get_replication_hub_access_paging",
        &maintenance(GetReplicationHubAccessOperation::new("hub").paging(10, 5)),
    );
    assert_eq!(
        error_of(
            GetReplicationHubAccessOperation::new(" ").get_command(&DocumentConventions::default())
        ),
        csharp_message(&fixtures, "get_replication_hub_access_blank_hub")
    );

    fixtures.check(
        "get_replication_performance_statistics",
        &maintenance(GetReplicationPerformanceStatisticsOperation::new()),
    );

    fixtures.assert_all_checked();
}
