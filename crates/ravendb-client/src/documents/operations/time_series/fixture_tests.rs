//! Checks the time-series commands against the requests the C# client builds
//! (`tests/fixtures/commands/requests_time_series.json`) and their result parsing against
//! responses captured from a server (`tests/fixtures/commands/responses/time_series_*.json`).

use super::*;
use crate::documents::operations::fixture_support::{Fixtures, maintenance, node, operation};
use crate::exceptions::Error;
use crate::http::RavenCommand;
use crate::util::TimeValue;
use chrono::{DateTime, Utc};
use std::collections::BTreeMap;
use std::sync::LazyLock;

static FIXTURES: LazyLock<Fixtures> = LazyLock::new(|| {
    Fixtures::new(include_str!(
        "../../../../tests/fixtures/commands/requests_time_series.json"
    ))
});

fn ts_from() -> DateTime<Utc> {
    crate::serde::parse_date_time("2024-01-02T03:04:05.1234567Z").unwrap()
}

fn ts_to() -> DateTime<Utc> {
    crate::serde::parse_date_time("2024-02-03T04:05:06Z").unwrap()
}

fn get(document_id: &str, name: &str) -> GetTimeSeriesOperation {
    GetTimeSeriesOperation::new(document_id, name).unwrap()
}

#[test]
fn get_time_series() {
    FIXTURES.check(
        "get_time_series",
        &operation(get("users/1 é", "Heart Rate")),
        &node(),
    );
    FIXTURES.check(
        "get_time_series_all_options",
        &operation(
            get("users/1", "HeartRate")
                .from(ts_from())
                .to(ts_to())
                .start(5)
                .page_size(10)
                .return_full_results(true),
        ),
        &node(),
    );
    FIXTURES.check(
        "get_time_series_from_only",
        &operation(get("users/1", "HeartRate").from(ts_from())),
        &node(),
    );
    FIXTURES.check(
        "get_time_series_to_only_page_size_zero",
        &operation(get("users/1", "HeartRate").to(ts_to()).page_size(0)),
        &node(),
    );
    FIXTURES.check(
        "get_time_series_includes",
        &operation(
            get("users/1", "HeartRate")
                .include_tags()
                .include_document(),
        ),
        &node(),
    );
    FIXTURES.check(
        "get_time_series_include_tags",
        &operation(get("users/1", "HeartRate").include_tags()),
        &node(),
    );

    FIXTURES.mark_checked("get_time_series_missing_name");
    let error = GetTimeSeriesOperation::new("users/1", "").unwrap_err();
    assert!(matches!(error, Error::InvalidArgument { .. }));
    assert!(error.to_string().contains("(Parameter 'timeseries')"));
    assert!(GetTimeSeriesOperation::new("", "HeartRate").is_err());
}

#[test]
fn get_multiple_time_series() {
    FIXTURES.check(
        "get_multiple_time_series",
        &operation(
            GetMultipleTimeSeriesOperation::new(
                "users/1 é",
                [
                    TimeSeriesRange::new("Heart Rate")
                        .from(ts_from())
                        .to(ts_to()),
                    TimeSeriesRange::new("BloodPressure"),
                    TimeSeriesRange::new("HeartRate").from(ts_from()),
                ],
            )
            .unwrap(),
        ),
        &node(),
    );
    FIXTURES.check(
        "get_multiple_time_series_all_options",
        &operation(
            GetMultipleTimeSeriesOperation::new(
                "users/1",
                [TimeSeriesRange::new("HeartRate").to(ts_to())],
            )
            .unwrap()
            .start(3)
            .page_size(7)
            .return_full_results(true),
        ),
        &node(),
    );
    FIXTURES.check(
        "get_multiple_time_series_includes",
        &operation(
            GetMultipleTimeSeriesOperation::new("users/1", [TimeSeriesRange::new("HeartRate")])
                .unwrap()
                .include_document()
                .include_tags()
                .return_full_results(true),
        ),
        &node(),
    );

    // C# fails while building the request; so does the port.
    for (case, ranges, message) in [
        (
            "get_multiple_time_series_missing_name",
            vec![
                TimeSeriesRange::new("HeartRate"),
                TimeSeriesRange::new("").from(ts_from()),
            ],
            "Missing 'Name' argument in 'TimeSeriesRange'. 'Name' cannot be null or empty",
        ),
        (
            "get_multiple_time_series_no_ranges",
            vec![],
            "Argument 'ranges' cannot be null or empty",
        ),
    ] {
        let expected = FIXTURES.case(case)["error"].as_str().unwrap();
        assert_eq!(expected, format!("InvalidOperationException: {message}"));
        FIXTURES.mark_checked(case);
        let command = operation(GetMultipleTimeSeriesOperation::new("users/1", ranges).unwrap());
        let error = command.create_request(&node()).unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }), "{case}");
        assert!(error.to_string().contains(message), "{case}: {error}");
    }
    assert!(GetMultipleTimeSeriesOperation::new("", [TimeSeriesRange::new("x")]).is_err());
}

#[test]
fn get_multiple_time_series_ranges() {
    let ranges = BTreeMap::from([
        (
            "users/1".to_owned(),
            vec![
                TimeSeriesRange::new("Heart Rate")
                    .from(ts_from())
                    .to(ts_to()),
                TimeSeriesRange::new("BloodPressure"),
            ],
        ),
        (
            "users/2 é".to_owned(),
            vec![TimeSeriesRange::new("HeartRate").to(ts_to())],
        ),
    ]);
    FIXTURES.check(
        "get_multiple_time_series_ranges",
        &GetMultipleTimeSeriesRangesCommand::new(&ranges).unwrap(),
        &node(),
    );
    FIXTURES.check(
        "get_multiple_time_series_ranges_all_options",
        &GetMultipleTimeSeriesRangesCommand::new(&ranges)
            .unwrap()
            .start(2)
            .page_size(50)
            .return_full_results(true),
        &node(),
    );
}

#[test]
fn statistics_and_batches() {
    FIXTURES.check(
        "get_time_series_statistics",
        &operation(GetTimeSeriesStatisticsOperation::new("users/1 é")),
        &node(),
    );

    let mut batch = TimeSeriesOperation::new("Heart Rate");
    batch.append(AppendOperation::new(ts_to(), [59.0, 60.5]).with_tag("watches/fitbit"));
    batch.append(AppendOperation::new(ts_from(), [61.0]));
    batch.delete(DeleteOperation::new(Some(ts_from()), Some(ts_to())));
    batch.delete(DeleteOperation::default());
    FIXTURES.check(
        "time_series_batch",
        &operation(TimeSeriesBatchOperation::new("users/1 é", batch)),
        &node(),
    );

    let mut increments = TimeSeriesOperation::new("INC:Downloads");
    increments
        .increment(IncrementOperation::new(ts_to(), [1.0, -2.0]))
        .unwrap();
    increments
        .increment(IncrementOperation::new(ts_to(), [3.0, 4.0]))
        .unwrap();
    FIXTURES.check(
        "time_series_batch_increments",
        &operation(TimeSeriesBatchOperation::new("users/1", increments)),
        &node(),
    );
}

fn policy(name: &str, aggregation: TimeValue, retention: TimeValue) -> TimeSeriesPolicy {
    TimeSeriesPolicy::new(name, aggregation, retention).unwrap()
}

#[test]
fn configuration() {
    let mut configuration = TimeSeriesConfiguration::new()
        .with_collection(
            "Orders",
            TimeSeriesCollectionConfiguration::new().with_disabled(true),
        )
        .with_collection(
            "Users",
            TimeSeriesCollectionConfiguration::new()
                .with_raw_policy(RawTimeSeriesPolicy::new(TimeValue::from_hours(96)).unwrap())
                .with_policies([
                    policy(
                        "ByMinuteFor3Hours",
                        TimeValue::from_minutes(1),
                        TimeValue::from_minutes(180),
                    ),
                    policy(
                        "ByMonthForever",
                        TimeValue::from_months(1),
                        TimeValue::MAX_VALUE,
                    ),
                    policy(
                        "ByYearFor3Years",
                        TimeValue::from_years(1),
                        TimeValue::from_years(3),
                    ),
                ]),
        )
        .with_policy_check_frequency(std::time::Duration::from_secs(90));
    configuration.add_value_name("Users", "HeartRate", ["BPM"]);
    configuration.add_value_name("Users", "Location", ["Latitude", "Longitude"]);
    FIXTURES.check(
        "configure_time_series",
        &maintenance(ConfigureTimeSeriesOperation::new(configuration)),
        &node(),
    );
    FIXTURES.check(
        "configure_time_series_empty",
        &maintenance(ConfigureTimeSeriesOperation::new(
            TimeSeriesConfiguration::new(),
        )),
        &node(),
    );
}

#[test]
fn policies() {
    FIXTURES.check(
        "configure_time_series_policy",
        &maintenance(ConfigureTimeSeriesPolicyOperation::new(
            "Users é",
            policy("By Hour", TimeValue::from_hours(1), TimeValue::from_days(2)),
        )),
        &node(),
    );
    FIXTURES.check(
        "configure_time_series_policy_forever",
        &maintenance(ConfigureTimeSeriesPolicyOperation::new(
            "Users",
            policy("ByDay", TimeValue::from_days(1), TimeValue::MAX_VALUE),
        )),
        &node(),
    );
    FIXTURES.check(
        "configure_raw_time_series_policy",
        &maintenance(ConfigureRawTimeSeriesPolicyOperation::new(
            "Users",
            RawTimeSeriesPolicy::new(TimeValue::from_months(3)).unwrap(),
        )),
        &node(),
    );
    FIXTURES.check(
        "remove_time_series_policy",
        &maintenance(RemoveTimeSeriesPolicyOperation::new("Users é", "By Hour")),
        &node(),
    );
}

#[test]
fn value_names() {
    FIXTURES.check(
        "configure_time_series_value_names",
        &maintenance(
            ConfigureTimeSeriesValueNamesOperation::new(
                ConfigureTimeSeriesValueNamesParameters::new(
                    "Users",
                    "Heart Rate",
                    ["BPM", "Systolic é"],
                )
                .with_update(true),
            )
            .unwrap(),
        ),
        &node(),
    );
    FIXTURES.check(
        "configure_time_series_value_names_no_update",
        &maintenance(
            ConfigureTimeSeriesValueNamesOperation::new(
                ConfigureTimeSeriesValueNamesParameters::new(
                    "Users",
                    "Location",
                    ["Latitude", "Longitude"],
                ),
            )
            .unwrap(),
        ),
        &node(),
    );

    FIXTURES.mark_checked("configure_time_series_value_names_empty");
    let error = ConfigureTimeSeriesValueNamesOperation::new(
        ConfigureTimeSeriesValueNamesParameters::new("Users", "Location", Vec::<String>::new()),
    )
    .unwrap_err();
    assert!(matches!(error, Error::InvalidArgument { .. }));
    assert!(error.to_string().contains("ValueNames can't be empty."));
    assert!(
        ConfigureTimeSeriesValueNamesOperation::new(ConfigureTimeSeriesValueNamesParameters::new(
            "",
            "Location",
            ["x"]
        ))
        .is_err()
    );
    assert!(
        ConfigureTimeSeriesValueNamesOperation::new(ConfigureTimeSeriesValueNamesParameters::new(
            "Users",
            "",
            ["x"]
        ))
        .is_err()
    );
}

/// Every fixture is checked by one of the tests above (run again here, since tests run in
/// any order).
#[test]
fn all_cases_are_checked() {
    get_time_series();
    get_multiple_time_series();
    get_multiple_time_series_ranges();
    statistics_and_batches();
    configuration();
    policies();
    value_names();
    FIXTURES.assert_all_checked();
}

// ---------------------------------------------------------------- responses

macro_rules! response {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../tests/fixtures/commands/responses/",
            $name
        ))
        .as_slice()
    };
}

fn at(text: &str) -> DateTime<Utc> {
    crate::serde::parse_date_time(text).unwrap()
}

#[test]
fn reads_a_range() {
    let mut command = operation(get("users/1", "Heartrate"));
    command
        .set_response(Some(response!("time_series_range.json")), false)
        .unwrap();
    let range = command.into_result().unwrap();
    assert_eq!(range.entries.len(), 3);
    assert_eq!(range.entries[0].timestamp, at("2024-01-02T03:04:01Z"));
    assert_eq!(range.entries[0].values, [59.0]);
    assert_eq!(range.entries[0].tag.as_deref(), Some("watches/fitbit"));
    assert_eq!(range.entries[1].values, [61.5, 62.0]);
    assert_eq!(range.entries[2].tag, None);
    assert_eq!(range.total_results, Some(3));
    assert!(range.includes.is_none());

    let mut command = operation(get("users/1", "Heartrate"));
    command.set_response(None, false).unwrap();
    assert!(command.into_result().is_none());
}

#[test]
fn reads_a_range_with_includes_and_node_values() {
    let mut command = operation(
        get("users/1", "INC:Downloads")
            .return_full_results(true)
            .include_document(),
    );
    command
        .set_response(Some(response!("time_series_range_full.json")), false)
        .unwrap();
    let range = command.into_result().unwrap();
    let entry = &range.entries[0];
    assert_eq!(entry.value().unwrap(), 0.0);
    let node_values = entry.node_values.as_ref().unwrap();
    assert_eq!(node_values.len(), 1);
    assert_eq!(
        range.includes.as_ref().unwrap()["users/1"]["@metadata"]["@id"],
        "users/1"
    );
}

#[test]
fn reads_multiple_ranges() {
    let mut command = operation(
        GetMultipleTimeSeriesOperation::new("users/1", [TimeSeriesRange::new("Heartrate")])
            .unwrap(),
    );
    command
        .set_response(Some(response!("time_series_details.json")), false)
        .unwrap();
    let details = command.into_result().unwrap();
    assert_eq!(details.id, "users/1");
    let ranges = &details.values["Heartrate"];
    assert_eq!(ranges.len(), 2);
    assert_eq!(ranges[0].from, at("2024-01-02T03:04:01Z"));
    assert_eq!(ranges[0].to, at("2024-01-02T03:04:02Z"));
    assert_eq!(ranges[0].entries.len(), 2);
    assert_eq!(ranges[0].total_results, None);
    assert_eq!(
        crate::serde::format_date_time(&ranges[1].to),
        "9999-12-31T23:59:59.9999999Z"
    );
}

#[test]
fn reads_statistics() {
    let mut command = operation(GetTimeSeriesStatisticsOperation::new("users/1"));
    command
        .set_response(Some(response!("time_series_statistics.json")), false)
        .unwrap();
    let statistics = command.into_result().unwrap();
    assert_eq!(statistics.document_id, "users/1");
    let names: Vec<_> = statistics
        .time_series
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(names, ["Heartrate", "INC:Downloads"]);
    assert_eq!(statistics.time_series[0].number_of_entries, 3);
    assert_eq!(
        statistics.time_series[0].start_date,
        at("2024-01-02T03:04:01Z")
    );
    assert_eq!(
        statistics.time_series[0].end_date,
        at("2024-01-02T03:04:03Z")
    );

    let mut command = operation(GetTimeSeriesStatisticsOperation::new("users/1"));
    command.set_response(None, false).unwrap();
    assert!(command.into_result().is_none());
}

#[test]
fn reads_configuration_results() {
    let mut command = maintenance(RemoveTimeSeriesPolicyOperation::new("Users", "ByHour"));
    command
        .set_response(Some(response!("time_series_configure.json")), false)
        .unwrap();
    assert!(command.into_result().raft_command_index.unwrap() > 0);

    let mut command = maintenance(ConfigureTimeSeriesOperation::new(
        TimeSeriesConfiguration::new(),
    ));
    assert!(matches!(
        command.set_response(None, false),
        Err(Error::InvalidData { .. })
    ));
}

#[test]
fn reads_the_configuration_of_a_database_record() {
    let record: serde_json::Value =
        serde_json::from_slice(response!("time_series_database_record.json")).unwrap();
    let configuration: TimeSeriesConfiguration =
        serde_json::from_value(record["TimeSeries"].clone()).unwrap();
    let users = configuration.collection("Users").unwrap();
    let policies = users.policies.as_deref().unwrap();
    assert_eq!(policies.len(), 2);
    assert_eq!(policies[0].name(), "ByMinute");
    assert_eq!(policies[0].aggregation_time(), &TimeValue::from_minutes(1));
    assert_eq!(policies[0].retention_time(), &TimeValue::from_months(2));
    assert_eq!(policies[1].aggregation_time(), &TimeValue::from_months(1));
    assert_eq!(policies[1].retention_time(), &TimeValue::MAX_VALUE);
    assert_eq!(
        users.raw_policy.as_ref().unwrap().retention_time(),
        &TimeValue::from_days(7)
    );
    assert_eq!(
        configuration.names("Users", "HeartRate"),
        Some(&["BPM".to_owned()][..])
    );
}

#[test]
fn reads_ranges_responses() {
    let ranges = BTreeMap::from([(
        "users/1".to_owned(),
        vec![
            TimeSeriesRange::new("Heartrate").from(at("2024-01-02T03:04:02Z")),
            TimeSeriesRange::new("INC:Downloads"),
        ],
    )]);
    let mut command = GetMultipleTimeSeriesRangesCommand::new(&ranges).unwrap();
    command
        .set_response(Some(response!("time_series_ranges.json")), false)
        .unwrap();
    let response = command.into_result().unwrap();
    assert_eq!(response.results.len(), 1);
    let details = &response.results[0];
    assert_eq!(details.id, "users/1");
    assert_eq!(details.values["Heartrate"][0].entries.len(), 2);
    assert_eq!(
        details.values["Heartrate"][0].from,
        at("2024-01-02T03:04:02Z")
    );
    assert_eq!(details.values["INC:Downloads"][0].entries[0].values, [0.0]);

    let mut command = GetMultipleTimeSeriesRangesCommand::new(&ranges).unwrap();
    command.set_response(None, false).unwrap();
    assert!(command.into_result().is_none());
}
