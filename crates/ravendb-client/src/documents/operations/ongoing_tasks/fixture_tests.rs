//! Checks the ongoing-task commands against `tests/fixtures/ongoing_tasks/ongoing_tasks.json`,
//! captured from `RavenDB.Client` 6.2.24; the inputs of each case are repeated here.

use super::*;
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
    fixtures.assert_all_checked();
}
