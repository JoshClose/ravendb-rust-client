//! Checks the ongoing-task commands against `tests/fixtures/ongoing_tasks/ongoing_tasks.json`,
//! captured from `RavenDB.Client` 6.2.24; the inputs of each case are repeated here.

use super::*;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::task_fixtures::{Fixtures, maintenance};

const FIXTURES: &str = include_str!("../../../../tests/fixtures/ongoing_tasks/ongoing_tasks.json");

#[test]
fn requests_match_csharp() {
    let fixtures = Fixtures::new(FIXTURES);
    fixtures.check(
        "delete_ongoing_task",
        &maintenance(DeleteOngoingTaskOperation::new(
            5,
            OngoingTaskType::ElasticSearchEtl,
        )),
    );
    fixtures.check(
        "toggle_ongoing_task_disable",
        &maintenance(ToggleOngoingTaskStateOperation::new(
            5,
            OngoingTaskType::Backup,
            true,
        )),
    );
    fixtures.check(
        "toggle_ongoing_task_enable",
        &maintenance(ToggleOngoingTaskStateOperation::new(
            7,
            OngoingTaskType::QueueSink,
            false,
        )),
    );
    fixtures.check(
        "toggle_ongoing_task_by_name",
        &maintenance(
            ToggleOngoingTaskStateOperation::by_name("my task/ü", OngoingTaskType::RavenEtl, true)
                .unwrap(),
        ),
    );
    assert!(
        fixtures
            .error("toggle_ongoing_task_by_blank_name")
            .contains("whitespace")
    );
    assert!(
        ToggleOngoingTaskStateOperation::by_name("  ", OngoingTaskType::RavenEtl, true).is_err()
    );
    fixtures.check(
        "get_ongoing_task_info_by_id",
        &maintenance(GetOngoingTaskInfoOperation::new(5, OngoingTaskType::Backup).unwrap()),
    );
    fixtures.check(
        "get_ongoing_task_info_by_name",
        &maintenance(GetOngoingTaskInfoOperation::by_name(
            "my task/ü",
            OngoingTaskType::QueueEtl,
        )),
    );
    fixtures.check(
        "get_ongoing_task_info_hub_by_name",
        &maintenance(GetOngoingTaskInfoOperation::by_name(
            "hub",
            OngoingTaskType::PullReplicationAsHub,
        )),
    );
    let error = GetOngoingTaskInfoOperation::new(5, OngoingTaskType::PullReplicationAsHub)
        .unwrap_err()
        .to_string();
    assert!(
        fixtures
            .error("get_ongoing_task_info_hub_by_id")
            .ends_with("PullReplicationAsHub type is not supported. Please use GetPullReplicationTasksInfoOperation instead."),
    );
    assert!(
        error.contains("GetPullReplicationTasksInfoOperation"),
        "{error}"
    );
    assert!(
        fixtures
            .error("get_ongoing_task_info_blank_name")
            .contains("whitespace")
    );
    assert!(
        GetOngoingTaskInfoOperation::by_name(" ", OngoingTaskType::Backup)
            .get_command(&crate::documents::conventions::DocumentConventions::default())
            .is_err()
    );
    fixtures.check(
        "get_pull_replication_tasks_info",
        &maintenance(GetPullReplicationTasksInfoOperation::new(12)),
    );
    fixtures.assert_all_checked();
}
