//! Checks the queue sink commands and DTOs against
//! `tests/fixtures/ongoing_tasks/queue_sink.json`, captured from `RavenDB.Client` 7.2.11; the
//! inputs of each case are repeated here.

use super::*;
use crate::documents::operations::etl::queue::QueueBrokerType;
use crate::documents::operations::task_fixtures::{Fixtures, maintenance};

const FIXTURES: &str = include_str!("../../../../tests/fixtures/ongoing_tasks/queue_sink.json");

fn configuration() -> QueueSinkConfiguration {
    let mut configuration = QueueSinkConfiguration::new("sink", "kafka", QueueBrokerType::Kafka);
    configuration.mentor_node = Some("A".into());
    configuration.pin_to_mentor_node = true;
    configuration.task_id = 4;
    configuration.scripts = vec![
        QueueSinkScript::new("users", ["users", "people"], "put(this.Id, this)"),
        QueueSinkScript {
            disabled: true,
            ..QueueSinkScript::new("orders", ["orders"], "put(this.Id, this)")
        },
    ];
    configuration
}

fn check_dtos(fixtures: &Fixtures) {
    fixtures.assert_json("queue_sink_configuration", &configuration());
    fixtures.assert_json(
        "queue_sink_configuration_default",
        &QueueSinkConfiguration::default(),
    );
    let read: QueueSinkConfiguration =
        serde_json::from_str(fixtures.json("queue_sink_configuration")).unwrap();
    assert_eq!(read, configuration());

    // What the database record holds (C#'s ToJson): no TestMode, scripts without Disabled.
    let read: QueueSinkConfiguration =
        serde_json::from_str(fixtures.json("queue_sink_configuration_to_json")).unwrap();
    let mut expected = configuration();
    expected.scripts[1].disabled = false;
    assert_eq!(read, expected);

    let state = QueueSinkProcessState {
        configuration_name: Some("sink".into()),
        script_name: Some("users".into()),
        node_tag: Some("A".into()),
    };
    fixtures.assert_json("queue_sink_process_state", &state);
}

#[test]
fn matches_csharp() {
    let fixtures = Fixtures::new(FIXTURES);
    check_dtos(&fixtures);
    fixtures.check(
        "add_queue_sink",
        &maintenance(AddQueueSinkOperation::new(configuration())),
    );
    fixtures.check(
        "update_queue_sink",
        &maintenance(UpdateQueueSinkOperation::new(4, configuration())),
    );
    fixtures.assert_all_checked();
}
