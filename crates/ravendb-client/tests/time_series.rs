//! Time-series operations and configuration against a live server.
//!
//! Ported from the MIT clients' tests: the Node.js client's
//! `test/Ported/TimeSeries/TimeSeriesOperations.ts`, `TimeSeriesConfiguration.ts` and
//! `IncrementalTimeSeriesTest.ts`; the Python client's
//! `ravendb/tests/jvm_migrated_tests/client_tests/time_series_tests/test_time_series_operations.py`,
//! `test_time_series_configuration.py` and `ravendb/tests/operations_tests/test_time_series_operation.py`
//! (the Java client's `TimeSeriesOperationsTest.java` and `TimeSeriesConfigurationTest.java`
//! have the same tests). Each test names its source. Until the session exists, documents are
//! written with raw commands and entries with `TimeSeriesBatchOperation` where the sources use
//! a session.

use chrono::{DateTime, Duration, TimeZone, Utc};
use ravendb_client::documents::commands::PutDocumentCommand;
use ravendb_client::documents::operations::time_series::{
    AppendOperation, ConfigureRawTimeSeriesPolicyOperation, ConfigureTimeSeriesOperation,
    ConfigureTimeSeriesPolicyOperation, ConfigureTimeSeriesValueNamesOperation,
    ConfigureTimeSeriesValueNamesParameters, DeleteOperation, GetMultipleTimeSeriesOperation,
    GetMultipleTimeSeriesRangesCommand, GetTimeSeriesOperation, GetTimeSeriesStatisticsOperation,
    IncrementOperation, RawTimeSeriesPolicy, TimeSeriesBatchOperation,
    TimeSeriesCollectionConfiguration, TimeSeriesConfiguration, TimeSeriesOperation,
    TimeSeriesPolicy, TimeSeriesRange,
};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::GetDatabaseRecordOperation;
use ravendb_client::util::TimeValue;
use serde_json::json;
use std::collections::BTreeMap;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// The entity type of the `…_for` helpers (collection `Users`).
struct User;

/// 2023-08-20 21:30 UTC, the baseline of the Python tests.
fn base_line() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2023, 8, 20, 21, 30, 0).unwrap()
}

/// The first day of the current month (the tests' `utcThisMonth`).
fn this_month() -> DateTime<Utc> {
    let now = Utc::now();
    Utc.with_ymd_and_hms(
        now.format("%Y").to_string().parse().unwrap(),
        now.format("%m").to_string().parse().unwrap(),
        1,
        0,
        0,
        0,
    )
    .unwrap()
}

async fn put_user(store: &DocumentStore, id: &str) -> ravendb_client::Result<()> {
    let mut command = PutDocumentCommand::new(
        id,
        None,
        &json!({"Name": "Oren", "@metadata": {"@collection": "Users"}}),
    )?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(())
}

async fn send_batch(
    store: &DocumentStore,
    document_id: &str,
    operation: TimeSeriesOperation,
) -> ravendb_client::Result<()> {
    store
        .operations()
        .send(TimeSeriesBatchOperation::new(document_id, operation))
        .await
}

fn append(at: DateTime<Utc>, value: f64, tag: Option<&str>) -> AppendOperation {
    let append = AppendOperation::new(at, [value]);
    match tag {
        Some(tag) => append.with_tag(tag),
        None => append,
    }
}

async fn get_all(
    store: &DocumentStore,
    document_id: &str,
    name: &str,
) -> ravendb_client::Result<
    Option<ravendb_client::documents::operations::time_series::TimeSeriesRangeResult>,
> {
    store
        .operations()
        .send(GetTimeSeriesOperation::new(document_id, name)?)
        .await
}

/// The time-series configuration of the test database, read from its record.
async fn read_configuration(
    store: &DocumentStore,
    database: &str,
) -> std::result::Result<TimeSeriesConfiguration, Box<dyn std::error::Error>> {
    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(database))
        .await?
        .ok_or("no database record")?;
    Ok(record
        .time_series
        .clone()
        .ok_or("no time-series configuration")?)
}

/// `Ok(false)` after a note when the server's license doesn't cover the feature (the
/// sources skip these tests without a license).
fn licensed<T>(result: ravendb_client::Result<T>) -> ravendb_client::Result<bool> {
    match result {
        Ok(_) => Ok(true),
        Err(Error::LicenseLimit { .. }) => {
            eprintln!(
                "skipping a time-series configuration test: the server's license has no rollups"
            );
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

fn policy(name: &str, aggregation: TimeValue, retention: TimeValue) -> TimeSeriesPolicy {
    TimeSeriesPolicy::new(name, aggregation, retention).unwrap()
}

/// The six policies of the configuration tests, in the order the server sorts them.
fn six_policies(first_aggregation: TimeValue) -> Vec<TimeSeriesPolicy> {
    vec![
        policy(
            "BySecondFor1Minute",
            first_aggregation,
            TimeValue::from_seconds(60),
        ),
        policy(
            "ByMinuteFor3Hours",
            TimeValue::from_minutes(1),
            TimeValue::from_minutes(180),
        ),
        policy(
            "ByHourFor12Hours",
            TimeValue::from_hours(1),
            TimeValue::from_hours(48),
        ),
        policy(
            "ByDayFor1Month",
            TimeValue::from_days(1),
            TimeValue::from_months(1),
        ),
        policy(
            "ByMonthFor1Year",
            TimeValue::from_months(1),
            TimeValue::from_years(1),
        ),
        policy(
            "ByYearFor3Years",
            TimeValue::from_years(1),
            TimeValue::from_years(3),
        ),
    ]
}

/// The checks the sources run on the six policies read back from the record.
fn assert_six_policies(policies: &[TimeSeriesPolicy], first_aggregation: TimeValue) {
    assert_eq!(policies.len(), 6);
    let expected = [
        (TimeValue::from_seconds(60), first_aggregation),
        (TimeValue::from_minutes(180), TimeValue::from_minutes(1)),
        (TimeValue::from_hours(48), TimeValue::from_hours(1)),
        (TimeValue::from_months(1), TimeValue::from_days(1)),
        (TimeValue::from_years(1), TimeValue::from_months(1)),
        (TimeValue::from_years(3), TimeValue::from_years(1)),
    ];
    for (policy, (retention, aggregation)) in policies.iter().zip(expected) {
        assert_eq!(policy.retention_time(), &retention, "{}", policy.name());
        assert_eq!(policy.aggregation_time(), &aggregation, "{}", policy.name());
    }
}

// ---------------------------------------------------------------- operations

/// TimeSeriesOperations.ts "canCreateAndGetSimpleTimeSeriesUsingStoreOperations";
/// test_time_series_operations.py `test_can_create_and_get_simple_time_series_using_store_operations`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_and_get_simple_time_series_using_store_operations() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/ayende").await?;
    let base_line = this_month();

    let mut operation = TimeSeriesOperation::new("Heartrate");
    operation.append(append(
        base_line + Duration::seconds(1),
        59.0,
        Some("watches/fitbit"),
    ));
    send_batch(&store, "users/ayende", operation).await?;

    let range = get_all(&store, "users/ayende", "Heartrate").await?.unwrap();
    assert_eq!(range.entries.len(), 1);
    let value = &range.entries[0];
    assert_eq!(value.values[0], 59.0);
    assert_eq!(value.tag.as_deref(), Some("watches/fitbit"));
    assert_eq!(value.timestamp, base_line + Duration::seconds(1));
    Ok(())
}

/// TimeSeriesOperations.ts "canGetNonExistedRange"; test_time_series_operations.py
/// `test_can_get_non_existing_range`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_non_existing_range() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/ayende").await?;
    let base_line = this_month();

    let mut operation = TimeSeriesOperation::new("Heartrate");
    operation.append(append(
        base_line + Duration::seconds(1),
        59.0,
        Some("watches/fitbit"),
    ));
    send_batch(&store, "users/ayende", operation).await?;

    let range = store
        .operations()
        .send(
            GetTimeSeriesOperation::new("users/ayende", "Heartrate")?
                .from(base_line - Duration::days(62))
                .to(base_line - Duration::days(31)),
        )
        .await?
        .unwrap();
    assert!(range.entries.is_empty());
    Ok(())
}

/// TimeSeriesOperations.ts "canStoreAndReadMultipleTimestampsUsingStoreOperations";
/// test_time_series_operations.py `test_can_store_and_read_multiple_timestamp_using_store_operations`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_store_and_read_multiple_timestamps_using_store_operations() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/ayende").await?;
    let base_line = this_month();

    let mut operation = TimeSeriesOperation::new("Heartrate");
    operation.append(append(
        base_line + Duration::seconds(1),
        59.0,
        Some("watches/fitbit"),
    ));
    operation.append(append(
        base_line + Duration::seconds(2),
        61.0,
        Some("watches/fitbit"),
    ));
    operation.append(append(
        base_line + Duration::seconds(5),
        60.0,
        Some("watches/apple-watch"),
    ));
    send_batch(&store, "users/ayende", operation).await?;

    let range = get_all(&store, "users/ayende", "Heartrate").await?.unwrap();
    let entries: Vec<_> = range
        .entries
        .iter()
        .map(|e| (e.values[0], e.tag.as_deref().unwrap(), e.timestamp))
        .collect();
    assert_eq!(
        entries,
        [
            (59.0, "watches/fitbit", base_line + Duration::seconds(1)),
            (61.0, "watches/fitbit", base_line + Duration::seconds(2)),
            (
                60.0,
                "watches/apple-watch",
                base_line + Duration::seconds(5)
            ),
        ]
    );
    Ok(())
}

/// TimeSeriesOperations.ts "canDeleteTimestampUsingStoreOperations";
/// test_time_series_operations.py `test_can_delete_timestamps_using_store_operations` (the
/// store-operations half; the session half waits for the session).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_timestamps_using_store_operations() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/ayende").await?;
    let base_line = base_line();

    let mut operation = TimeSeriesOperation::new("Heartrate");
    for (second, value) in [(1, 59.0), (2, 61.0), (3, 60.0), (4, 62.5), (5, 62.0)] {
        operation.append(append(
            base_line + Duration::seconds(second),
            value,
            Some("watches/fitbit"),
        ));
    }
    send_batch(&store, "users/ayende", operation).await?;
    let range = get_all(&store, "users/ayende", "Heartrate").await?.unwrap();
    assert_eq!(range.entries.len(), 5);

    let mut operation = TimeSeriesOperation::new("Heartrate");
    operation.delete(DeleteOperation::new(
        Some(base_line + Duration::seconds(2)),
        Some(base_line + Duration::seconds(3)),
    ));
    send_batch(&store, "users/ayende", operation).await?;

    let range = get_all(&store, "users/ayende", "Heartrate").await?.unwrap();
    let entries: Vec<_> = range
        .entries
        .iter()
        .map(|e| (e.values[0], e.timestamp))
        .collect();
    assert_eq!(
        entries,
        [
            (59.0, base_line + Duration::seconds(1)),
            (62.5, base_line + Duration::seconds(4)),
            (62.0, base_line + Duration::seconds(5)),
        ]
    );
    Ok(())
}

/// TimeSeriesOperations.ts "canAppendAndRemoveTimestampsInSingleBatch";
/// test_time_series_operations.py `test_can_append_and_remove_timestamp_in_single_batch`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_append_and_remove_timestamps_in_single_batch() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/ayende").await?;
    let base_line = this_month();

    let mut operation = TimeSeriesOperation::new("Heartrate");
    operation.append(append(
        base_line + Duration::seconds(1),
        59.0,
        Some("watches/fitbit"),
    ));
    operation.append(append(
        base_line + Duration::seconds(2),
        61.0,
        Some("watches/fitbit"),
    ));
    operation.append(append(
        base_line + Duration::seconds(3),
        61.5,
        Some("watches/fitbit"),
    ));
    send_batch(&store, "users/ayende", operation).await?;
    let range = get_all(&store, "users/ayende", "Heartrate").await?.unwrap();
    assert_eq!(range.entries.len(), 3);

    let mut operation = TimeSeriesOperation::new("Heartrate");
    operation.append(append(
        base_line + Duration::seconds(4),
        60.0,
        Some("watches/fitbit"),
    ));
    operation.append(append(
        base_line + Duration::seconds(5),
        62.5,
        Some("watches/fitbit"),
    ));
    operation.append(append(
        base_line + Duration::seconds(6),
        62.0,
        Some("watches/fitbit"),
    ));
    operation.delete(DeleteOperation::new(
        Some(base_line + Duration::seconds(2)),
        Some(base_line + Duration::seconds(3)),
    ));
    send_batch(&store, "users/ayende", operation).await?;

    let range = get_all(&store, "users/ayende", "Heartrate").await?.unwrap();
    let values: Vec<_> = range.entries.iter().map(|e| e.values[0]).collect();
    assert_eq!(values, [59.0, 60.0, 62.5, 62.0]);
    Ok(())
}

/// TimeSeriesOperations.ts "shouldThrowOnAttemptToCreateTimeSeriesOnMissingDocument";
/// test_time_series_operations.py
/// `test_should_throw_on_attempt_to_create_time_series_on_missing_document`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn should_throw_on_attempt_to_create_time_series_on_missing_document() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let mut operation = TimeSeriesOperation::new("Heartrate");
    operation.append(append(
        base_line() + Duration::seconds(1),
        59.0,
        Some("watches/fitbit"),
    ));
    let error = send_batch(&store, "users/ayende", operation)
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains(
            "Document 'users/ayende' does not exist. Cannot operate on time series of a missing document"
        ),
        "{error}"
    );
    Ok(())
}

/// TimeSeriesOperations.ts "canGetMultipleRangesInSingleRequest";
/// test_time_series_operations.py `test_can_get_multiple_ranges_in_single_request`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_multiple_ranges_in_single_request() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/ayende").await?;
    let base_line = base_line();

    let mut operation = TimeSeriesOperation::new("Heartrate");
    for i in 0..=360 {
        operation.append(append(
            base_line + Duration::seconds(i * 10),
            59.0,
            Some("watches/fitbit"),
        ));
    }
    send_batch(&store, "users/ayende", operation).await?;

    let minutes = |m: i64| base_line + Duration::minutes(m);
    let details = store
        .operations()
        .send(GetMultipleTimeSeriesOperation::new(
            "users/ayende",
            [
                TimeSeriesRange::new("Heartrate")
                    .from(minutes(5))
                    .to(minutes(10)),
                TimeSeriesRange::new("Heartrate")
                    .from(minutes(15))
                    .to(minutes(30)),
                TimeSeriesRange::new("Heartrate")
                    .from(minutes(40))
                    .to(minutes(60)),
            ],
        )?)
        .await?
        .unwrap();

    assert_eq!(details.id, "users/ayende");
    assert_eq!(details.values.len(), 1);
    let ranges = &details.values["Heartrate"];
    assert_eq!(ranges.len(), 3);
    for (range, (from, to, count)) in ranges
        .iter()
        .zip([(5, 10, 31), (15, 30, 91), (40, 60, 121)])
    {
        assert_eq!(range.from, minutes(from));
        assert_eq!(range.to, minutes(to));
        assert_eq!(range.entries.len(), count);
        assert_eq!(range.entries[0].timestamp, minutes(from));
        assert_eq!(range.entries[count - 1].timestamp, minutes(to));
    }
    Ok(())
}

/// TimeSeriesOperations.ts "canGetMultipleTimeSeriesInSingleRequest";
/// test_time_series_operations.py `test_can_get_multiple_time_series_in_single_request`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_multiple_time_series_in_single_request() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/ayende").await?;
    let base_line = base_line();
    let minutes = |m: i64| base_line + Duration::minutes(m);

    let mut operation = TimeSeriesOperation::new("Heartrate");
    for i in 0..=10 {
        operation.append(append(minutes(i * 10), 72.0, Some("watches/fitbit")));
    }
    send_batch(&store, "users/ayende", operation).await?;
    let mut operation = TimeSeriesOperation::new("BloodPressure");
    for i in 0..=10 {
        operation.append(append(minutes(i * 10), 80.0, None));
    }
    send_batch(&store, "users/ayende", operation).await?;
    let mut operation = TimeSeriesOperation::new("Temperature");
    for i in 0..=10 {
        operation.append(append(minutes(i * 10), 37.0 + i as f64 * 0.15, None));
    }
    send_batch(&store, "users/ayende", operation).await?;

    let details = store
        .operations()
        .send(GetMultipleTimeSeriesOperation::new(
            "users/ayende",
            [
                TimeSeriesRange::new("Heartrate")
                    .from(base_line)
                    .to(minutes(15)),
                TimeSeriesRange::new("Heartrate")
                    .from(minutes(30))
                    .to(minutes(45)),
                TimeSeriesRange::new("BloodPressure")
                    .from(base_line)
                    .to(minutes(30)),
                TimeSeriesRange::new("BloodPressure")
                    .from(minutes(60))
                    .to(minutes(90)),
                TimeSeriesRange::new("Temperature")
                    .from(base_line)
                    .to(base_line + Duration::days(1)),
            ],
        )?)
        .await?
        .unwrap();

    assert_eq!(details.id, "users/ayende");
    assert_eq!(details.values.len(), 3);
    let check = |name: &str, index: usize, from, to, first, last, count: usize| {
        let range = &details.values[name][index];
        assert_eq!(range.from, from, "{name} {index}");
        assert_eq!(range.to, to, "{name} {index}");
        assert_eq!(range.entries.len(), count, "{name} {index}");
        assert_eq!(range.entries[0].timestamp, first, "{name} {index}");
        assert_eq!(range.entries[count - 1].timestamp, last, "{name} {index}");
        range.total_results
    };
    assert_eq!(details.values["Heartrate"].len(), 2);
    assert_eq!(
        check(
            "Heartrate",
            0,
            base_line,
            minutes(15),
            base_line,
            minutes(10),
            2
        ),
        None
    );
    assert_eq!(
        check(
            "Heartrate",
            1,
            minutes(30),
            minutes(45),
            minutes(30),
            minutes(40),
            2
        ),
        None
    );
    assert_eq!(
        check(
            "BloodPressure",
            0,
            base_line,
            minutes(30),
            base_line,
            minutes(30),
            4
        ),
        None
    );
    assert_eq!(
        check(
            "BloodPressure",
            1,
            minutes(60),
            minutes(90),
            minutes(60),
            minutes(90),
            4
        ),
        None
    );
    assert_eq!(details.values["Temperature"].len(), 1);
    // The whole time series: the server counts it.
    assert_eq!(
        check(
            "Temperature",
            0,
            base_line,
            base_line + Duration::days(1),
            base_line,
            minutes(100),
            11
        ),
        Some(11)
    );
    Ok(())
}

/// TimeSeriesOperations.ts "shouldThrowOnNullOrEmptyRanges", "getMultipleTimeSeriesShouldThrowOnMissingNameFromRange"
/// and "getTimeSeriesShouldThrowOnMissingName"; the same tests in
/// test_time_series_operations.py.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn invalid_reads_fail_before_sending() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/ayende").await?;
    let base_line = base_line();
    let mut operation = TimeSeriesOperation::new("Heartrate");
    for i in 0..=10 {
        operation.append(append(
            base_line + Duration::minutes(i * 10),
            72.0,
            Some("watches/fitbit"),
        ));
    }
    send_batch(&store, "users/ayende", operation).await?;

    let error = GetTimeSeriesOperation::new("users/ayende", "").unwrap_err();
    assert!(matches!(error, Error::InvalidArgument { .. }));

    let error = store
        .operations()
        .send(GetMultipleTimeSeriesOperation::new("users/ayende", [])?)
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Argument 'ranges' cannot be null or empty"),
        "{error}"
    );

    let error = store
        .operations()
        .send(GetMultipleTimeSeriesOperation::new(
            "users/ayende",
            [TimeSeriesRange::new("").from(base_line)],
        )?)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }));
    assert!(
        error.to_string().contains(
            "Missing 'Name' argument in 'TimeSeriesRange'. 'Name' cannot be null or empty"
        ),
        "{error}"
    );
    Ok(())
}

/// TimeSeriesOperations.ts "getTimeSeriesStatistics"; test_time_series_operations.py
/// `test_get_time_series_statistics`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn get_time_series_statistics() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/ayende").await?;
    let base_line = base_line();
    let minutes = |m: i64| base_line + Duration::minutes(m);

    let mut operation = TimeSeriesOperation::new("heartrate");
    for i in 0..=10 {
        operation.append(append(minutes(i * 10), 72.0, Some("watches/fitbit")));
    }
    send_batch(&store, "users/ayende", operation).await?;
    let mut operation = TimeSeriesOperation::new("pressure");
    for i in 10..=20 {
        operation.append(append(minutes(i * 10), 72.0, Some("watches/fitbit")));
    }
    send_batch(&store, "users/ayende", operation).await?;

    let statistics = store
        .operations()
        .send(GetTimeSeriesStatisticsOperation::new("users/ayende"))
        .await?
        .unwrap();
    assert_eq!(statistics.document_id, "users/ayende");
    assert_eq!(statistics.time_series.len(), 2);
    let (ts1, ts2) = (&statistics.time_series[0], &statistics.time_series[1]);
    assert_eq!(ts1.name, "heartrate");
    assert_eq!(ts2.name, "pressure");
    assert_eq!(ts1.number_of_entries, 11);
    assert_eq!(ts2.number_of_entries, 11);
    assert_eq!(ts1.start_date, base_line);
    assert_eq!(ts1.end_date, minutes(100));
    assert_eq!(ts2.start_date, minutes(100));
    assert_eq!(ts2.end_date, minutes(200));

    // A missing document has no statistics.
    assert!(
        store
            .operations()
            .send(GetTimeSeriesStatisticsOperation::new("users/missing"))
            .await?
            .is_none()
    );
    Ok(())
}

/// TimeSeriesOperations.ts "canDeleteWithoutProvidingFromAndToDates";
/// test_time_series_operations.py `test_can_delete_without_providing_from_and_to_dates`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_without_providing_from_and_to_dates() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/ayende").await?;
    let base_line = base_line();

    for name in ["HeartRate", "BloodPressure", "BodyTemperature"] {
        let mut operation = TimeSeriesOperation::new(name);
        for j in 0..100 {
            operation.append(append(base_line + Duration::minutes(j), j as f64, None));
        }
        send_batch(&store, "users/ayende", operation).await?;
    }
    assert_eq!(
        get_all(&store, "users/ayende", "HeartRate")
            .await?
            .unwrap()
            .entries
            .len(),
        100
    );

    // No From and no To (the name matches ignoring case).
    let mut operation = TimeSeriesOperation::new("Heartrate");
    operation.delete(DeleteOperation::default());
    send_batch(&store, "users/ayende", operation).await?;
    assert!(
        get_all(&store, "users/ayende", "HeartRate")
            .await?
            .is_none()
    );

    // No To.
    let mut operation = TimeSeriesOperation::new("BloodPressure");
    operation.delete(DeleteOperation::new(
        Some(base_line + Duration::minutes(50)),
        None,
    ));
    send_batch(&store, "users/ayende", operation).await?;
    let range = get_all(&store, "users/ayende", "BloodPressure")
        .await?
        .unwrap();
    assert_eq!(range.entries.len(), 50);
    assert_eq!(
        range.entries[49].timestamp,
        base_line + Duration::minutes(49)
    );

    // No From.
    let mut operation = TimeSeriesOperation::new("BodyTemperature");
    operation.delete(DeleteOperation::new(
        None,
        Some(base_line + Duration::minutes(19)),
    ));
    send_batch(&store, "users/ayende", operation).await?;
    let range = get_all(&store, "users/ayende", "BodyTemperature")
        .await?
        .unwrap();
    assert_eq!(range.entries.len(), 80);
    assert_eq!(
        range.entries[0].timestamp,
        base_line + Duration::minutes(20)
    );
    Ok(())
}

/// test_time_series_operation.py (`ravendb/tests/operations_tests`): append, get with and
/// without a range, remove with and without a range.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn append_get_and_remove_with_and_without_range() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1-A").await?;
    let base = Utc::now();
    let base_24 = Utc.with_ymd_and_hms(2022, 11, 14, 0, 0, 0).unwrap();

    let mut operation = TimeSeriesOperation::new("Heartrate");
    operation.append(append(base, 73.0, Some("heart/rates")));
    operation.append(append(
        base + Duration::minutes(5),
        78.0,
        Some("heart/rates"),
    ));
    operation.append(append(
        base_24 + Duration::minutes(5),
        789.0,
        Some("heart/rates"),
    ));
    send_batch(&store, "users/1-A", operation).await?;

    assert_eq!(
        get_all(&store, "users/1-A", "Heartrate")
            .await?
            .unwrap()
            .entries
            .len(),
        3
    );
    let in_range = store
        .operations()
        .send(
            GetTimeSeriesOperation::new("users/1-A", "Heartrate")?
                .from(base - Duration::days(2))
                .to(base + Duration::days(2)),
        )
        .await?
        .unwrap();
    assert_eq!(in_range.entries.len(), 2);

    let mut operation = TimeSeriesOperation::new("Heartrate");
    operation.delete(DeleteOperation::new(
        Some(base - Duration::days(2)),
        Some(base + Duration::days(2)),
    ));
    send_batch(&store, "users/1-A", operation).await?;
    assert_eq!(
        get_all(&store, "users/1-A", "Heartrate")
            .await?
            .unwrap()
            .entries
            .len(),
        1
    );

    let mut operation = TimeSeriesOperation::new("Heartrate");
    operation.delete(DeleteOperation::default());
    send_batch(&store, "users/1-A", operation).await?;
    assert!(get_all(&store, "users/1-A", "Heartrate").await?.is_none());
    Ok(())
}

/// test_time_series_operation.py
/// `test_appending_second_time_series_value_at_the_same_timestamp_will_replace_the_previous_value`
/// (one batch instead of a session: the batch keeps the last append of a timestamp).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn appending_at_the_same_timestamp_replaces_the_previous_value() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/gracjan").await?;
    let base_line = this_month();

    let mut operation = TimeSeriesOperation::new("stonks");
    for value in [1.0, 2.0, 3.0] {
        operation.append(append(base_line, value, None));
    }
    send_batch(&store, "users/gracjan", operation).await?;
    // And again, in a separate request.
    let mut operation = TimeSeriesOperation::new("stonks");
    operation.append(append(base_line, 4.0, None));
    send_batch(&store, "users/gracjan", operation).await?;

    let range = get_all(&store, "users/gracjan", "stonks").await?.unwrap();
    assert_eq!(range.entries.len(), 1);
    assert_eq!(range.entries[0].values, [4.0]);
    Ok(())
}

/// IncrementalTimeSeriesTest.ts "mergeDecAndIncForNodesValues" (increments sent with
/// `TimeSeriesBatchOperation` instead of a session).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn merge_dec_and_inc_for_node_values() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/ayende").await?;
    let time = this_month();

    for delta in [1.0, -1.0] {
        let mut operation = TimeSeriesOperation::new("INC:HeartRate");
        operation.increment(IncrementOperation::new(time, [delta]))?;
        send_batch(&store, "users/ayende", operation).await?;
    }

    let values = store
        .operations()
        .send(
            GetTimeSeriesOperation::new("users/ayende", "INC:HeartRate")?
                .start(0)
                .page_size(10)
                .return_full_results(true),
        )
        .await?
        .unwrap();
    assert_eq!(values.total_results, Some(1));
    let result = &values.entries[0];
    assert_eq!(result.value()?, 0.0);
    assert_eq!(result.node_values.as_ref().unwrap().len(), 1);
    Ok(())
}

/// Includes on reads (in C#, the session's `IncludeDocument` and `IncludeTags`), and the
/// sharding-era `GetMultipleTimeSeriesRangesCommand`, which a single server also answers.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reads_with_includes_and_ranges_of_several_documents() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1").await?;
    put_user(&store, "users/2").await?;
    put_user(&store, "watches/fitbit").await?;
    let base_line = base_line();
    for id in ["users/1", "users/2"] {
        let mut operation = TimeSeriesOperation::new("Heartrate");
        operation.append(append(base_line, 59.0, Some("watches/fitbit")));
        operation.append(append(base_line + Duration::minutes(1), 60.0, None));
        send_batch(&store, id, operation).await?;
    }

    let range = store
        .operations()
        .send(
            GetTimeSeriesOperation::new("users/1", "Heartrate")?
                .include_document()
                .include_tags(),
        )
        .await?
        .unwrap();
    let includes = range.includes.unwrap();
    assert_eq!(includes["users/1"]["Name"], "Oren");
    assert_eq!(
        includes["watches/fitbit"]["@metadata"]["@id"],
        "watches/fitbit"
    );

    let details = store
        .operations()
        .send(
            GetMultipleTimeSeriesOperation::new("users/1", [TimeSeriesRange::new("Heartrate")])?
                .include_document(),
        )
        .await?
        .unwrap();
    assert!(details.values["Heartrate"][0].includes.is_some());

    let ranges = BTreeMap::from([
        (
            "users/1".to_owned(),
            vec![TimeSeriesRange::new("Heartrate")],
        ),
        (
            "users/2".to_owned(),
            vec![TimeSeriesRange::new("Heartrate").from(base_line + Duration::minutes(1))],
        ),
    ]);
    let mut command = GetMultipleTimeSeriesRangesCommand::new(&ranges)?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    let response = command.into_result().unwrap();
    let by_id: BTreeMap<_, _> = response
        .results
        .iter()
        .map(|d| (d.id.as_str(), d.values["Heartrate"][0].entries.len()))
        .collect();
    assert_eq!(by_id, BTreeMap::from([("users/1", 2), ("users/2", 1)]));
    Ok(())
}

// ---------------------------------------------------------------- configuration

/// TimeSeriesConfiguration.ts "canConfigureTimeSeries"; test_time_series_configuration.py
/// `test_can_configure_time_series`.
// Needs a license: an unlicensed server refuses time-series rollups and retention.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_configure_time_series() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let mut configuration = TimeSeriesConfiguration::new();
    if !licensed(
        store
            .maintenance()
            .send(ConfigureTimeSeriesOperation::new(configuration.clone()))
            .await,
    )? {
        return Ok(());
    }
    configuration
        .collections
        .insert("Users".into(), TimeSeriesCollectionConfiguration::new());
    store
        .maintenance()
        .send(ConfigureTimeSeriesOperation::new(configuration.clone()))
        .await?;

    // Out of order: the server sorts them by aggregation time.
    let mut policies = six_policies(TimeValue::from_seconds(1));
    policies.rotate_left(2);
    let users = configuration.collections.get_mut("Users").unwrap();
    users.policies = Some(policies);
    store
        .maintenance()
        .send(ConfigureTimeSeriesOperation::new(configuration.clone()))
        .await?;

    let users = configuration.collections.get_mut("Users").unwrap();
    users.raw_policy = Some(RawTimeSeriesPolicy::new(TimeValue::from_hours(96))?);
    let result = store
        .maintenance()
        .send(ConfigureTimeSeriesOperation::new(configuration))
        .await?;
    assert!(result.raft_command_index.is_some());

    let updated = read_configuration(&store, db.name()).await?;
    let users = updated.collection("Users").unwrap();
    assert_six_policies(
        users.policies.as_deref().unwrap(),
        TimeValue::from_seconds(1),
    );
    assert_eq!(
        users.raw_policy.as_ref().unwrap().retention_time(),
        &TimeValue::from_hours(96)
    );
    Ok(())
}

/// TimeSeriesConfiguration.ts "canConfigureTimeSeries2"; test_time_series_configuration.py
/// `test_can_configure_time_series_2`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_configure_time_series_2() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    for policy in six_policies(TimeValue::from_seconds(1)) {
        let sent = store
            .maintenance()
            .send(ConfigureTimeSeriesPolicyOperation::new("Users", policy))
            .await;
        if !licensed(sent)? {
            return Ok(());
        }
    }
    store
        .maintenance()
        .send(ConfigureRawTimeSeriesPolicyOperation::new(
            "Users",
            RawTimeSeriesPolicy::new(TimeValue::from_hours(96))?,
        ))
        .await?;
    store
        .maintenance()
        .send(ConfigureTimeSeriesValueNamesOperation::new(
            ConfigureTimeSeriesValueNamesParameters::new("Users", "HeartRate", ["HeartRate"])
                .with_update(true),
        )?)
        .await?;

    let updated = read_configuration(&store, db.name()).await?;
    let users = updated.collection("Users").unwrap();
    assert_six_policies(
        users.policies.as_deref().unwrap(),
        TimeValue::from_seconds(1),
    );
    assert_eq!(
        updated.names("Users", "HeartRate"),
        Some(&["HeartRate".to_owned()][..])
    );
    Ok(())
}

/// TimeSeriesConfiguration.ts "notValidConfigureShouldThrow";
/// test_time_series_configuration.py `test_not_valid_configure_should_throw`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn not_valid_configure_should_throw() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let cases = [
        (
            TimeValue::from_months(1),
            vec![policy(
                "By30DaysFor5Years",
                TimeValue::from_days(30),
                TimeValue::from_years(5),
            )],
            "Unable to compare 1 month with 30 days, since a month might have different number of days.",
        ),
        (
            TimeValue::from_months(12),
            vec![policy(
                "By365DaysFor5Years",
                TimeValue::from_seconds(365 * 24 * 3600),
                TimeValue::from_years(5),
            )],
            "Unable to compare 1 year with 365 days, since a month might have different number of days.",
        ),
        (
            TimeValue::from_months(1),
            vec![
                policy(
                    "By27DaysFor1Year",
                    TimeValue::from_days(27),
                    TimeValue::from_years(1),
                ),
                policy(
                    "By364daysFor5Years",
                    TimeValue::from_days(364),
                    TimeValue::from_years(5),
                ),
            ],
            "The aggregation time of the policy 'By364daysFor5Years' (364 days) must be divided by the aggregation time of 'By27DaysFor1Year' (27 days) without a remainder.",
        ),
    ];
    for (raw, policies, message) in cases {
        let configuration = TimeSeriesConfiguration::new().with_collection(
            "Users",
            TimeSeriesCollectionConfiguration::new()
                .with_raw_policy(RawTimeSeriesPolicy::new(raw)?)
                .with_policies(policies),
        );
        let error = store
            .maintenance()
            .send(ConfigureTimeSeriesOperation::new(configuration.clone()))
            .await
            .unwrap_err();
        if matches!(error, Error::LicenseLimit { .. }) {
            eprintln!(
                "skipping a time-series configuration test: the server's license has no rollups"
            );
            return Ok(());
        }
        assert!(error.to_string().contains(message), "{error}");
        // The client-side validation agrees.
        let mut configuration = configuration;
        let local = configuration.initialize_rollup_and_retention().unwrap_err();
        assert!(local.to_string().contains(message), "{local}");
    }
    Ok(())
}

/// TimeSeriesConfiguration.ts "canConfigureTimeSeries3"; test_time_series_configuration.py
/// `test_configure_time_series_3` (`store.TimeSeries`).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_configure_time_series_3() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let time_series = store.time_series();

    for policy in six_policies(TimeValue::from_seconds(15)) {
        let sent = time_series
            .set_policy_for::<User>(
                policy.name(),
                policy.aggregation_time().clone(),
                policy.retention_time().clone(),
            )
            .await;
        if !licensed(sent)? {
            return Ok(());
        }
    }
    let updated = read_configuration(&store, db.name()).await?;
    let users = updated.collection("Users").unwrap();
    assert_six_policies(
        users.policies.as_deref().unwrap(),
        TimeValue::from_seconds(15),
    );

    let error = time_series
        .remove_policy_for::<User>("ByMinuteFor3Hours")
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains(
            "The policy 'BySecondFor1Minute' has a retention time of '60 seconds' but should be aggregated by policy 'ByHourFor12Hours' with the aggregation time frame of 60 minutes"
        ),
        "{error}"
    );
    let error = time_series
        .set_raw_policy_for::<User>(TimeValue::from_seconds(10))
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains(
            "The policy 'rawpolicy' has a retention time of '10 seconds' but should be aggregated by policy 'BySecondFor1Minute' with the aggregation time frame of 15 seconds"
        ),
        "{error}"
    );

    time_series
        .set_raw_policy_for::<User>(TimeValue::from_minutes(120))
        .await?;
    time_series
        .set_policy_for::<User>(
            "BySecondFor1Minute",
            TimeValue::from_seconds(30),
            TimeValue::from_seconds(120),
        )
        .await?;
    let updated = read_configuration(&store, db.name()).await?;
    let policies = updated
        .collection("Users")
        .unwrap()
        .policies
        .clone()
        .unwrap();
    assert_eq!(policies.len(), 6);
    assert_eq!(policies[0].retention_time(), &TimeValue::from_seconds(120));
    assert_eq!(policies[0].aggregation_time(), &TimeValue::from_seconds(30));

    time_series
        .remove_policy_for::<User>("BySecondFor1Minute")
        .await?;
    let updated = read_configuration(&store, db.name()).await?;
    assert_eq!(
        updated
            .collection("Users")
            .unwrap()
            .policies
            .as_ref()
            .unwrap()
            .len(),
        5
    );

    time_series
        .remove_policy("Users", RawTimeSeriesPolicy::POLICY_STRING)
        .await?;
    time_series.register("Users", "HeartRate", ["BPM"]).await?;
    time_series
        .register_for::<User>("Location", ["Latitude", "Longitude"])
        .await?;
    let updated = read_configuration(&store, db.name()).await?;
    assert_eq!(
        updated.names("users", "heartrate"),
        Some(&["BPM".to_owned()][..])
    );
    assert_eq!(
        updated.names("Users", "Location").map(<[String]>::len),
        Some(2)
    );

    // ForDatabase reaches the same database.
    let same = time_series.for_database(db.name());
    same.register("Users", "HeartRate", ["Beats"]).await?;
    let updated = read_configuration(&store, db.name()).await?;
    assert_eq!(
        updated.names("Users", "HeartRate"),
        Some(&["Beats".to_owned()][..])
    );
    Ok(())
}

/// TimeSeriesConfiguration.ts "canExecuteSimpleRollup" (entries written with a batch, and
/// polled until the server has rolled them up instead of a fixed delay).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_execute_simple_rollup() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let p1 = policy("BySecond", TimeValue::from_seconds(1), TimeValue::MAX_VALUE);
    let p2 = policy(
        "By2Seconds",
        TimeValue::from_seconds(2),
        TimeValue::MAX_VALUE,
    );
    let p3 = policy(
        "By4Seconds",
        TimeValue::from_seconds(4),
        TimeValue::MAX_VALUE,
    );
    let configuration = TimeSeriesConfiguration::new()
        .with_collection(
            "Users",
            TimeSeriesCollectionConfiguration::new().with_policies([
                p1.clone(),
                p2.clone(),
                p3.clone(),
            ]),
        )
        .with_policy_check_frequency(std::time::Duration::from_secs(1));
    if !licensed(
        store
            .maintenance()
            .send(ConfigureTimeSeriesOperation::new(configuration))
            .await,
    )? {
        return Ok(());
    }

    put_user(&store, "users/karmel").await?;
    let base_line = this_month() - Duration::days(1);
    let mut operation = TimeSeriesOperation::new("Heartrate");
    for i in 0..100 {
        operation.append(append(
            base_line + Duration::milliseconds(400 * i),
            29.0 * i as f64,
            Some("watches/fitbit"),
        ));
    }
    send_batch(&store, "users/karmel", operation).await?;

    let raw = get_all(&store, "users/karmel", "Heartrate").await?.unwrap();
    let span =
        |entries: &[ravendb_client::documents::operations::time_series::TimeSeriesEntry]| {
            (entries[entries.len() - 1].timestamp - entries[0].timestamp).num_milliseconds()
        };
    let raw_span = span(&raw.entries);

    // Wait for the rollups (the policy check runs every second).
    let mut rollups = None;
    for _ in 0..60 {
        let ts3 = get_all(&store, "users/karmel", &p3.time_series_name("Heartrate")).await?;
        if ts3.is_some() {
            let ts1 = get_all(&store, "users/karmel", &p1.time_series_name("Heartrate")).await?;
            let ts2 = get_all(&store, "users/karmel", &p2.time_series_name("Heartrate")).await?;
            rollups = Some((ts1.unwrap(), ts2.unwrap()));
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    let (ts1, ts2) = rollups.ok_or("the server did not roll up the time series")?;
    assert!(ts1.entries.iter().all(|e| e.is_rollup));
    // Six values per raw value: first, last, min, max, sum, count.
    assert_eq!(ts1.entries[0].values.len(), 6);
    assert_eq!(span(&ts1.entries), raw_span - 600);
    assert_eq!(ts2.entries.len(), ts1.entries.len() / 2);
    Ok(())
}

/// Registering value names a time series already has: the server answers without a body,
/// which C#'s command reports as an invalid response (`ThrowInvalidResponse`); so does the
/// port.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn registering_unchanged_value_names_fails_like_csharp() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let time_series = store.time_series();
    time_series
        .register("Users", "BloodPressure", ["Systolic", "Diastolic"])
        .await?;
    let error = time_series
        .register("Users", "BloodPressure", ["Systolic", "Diastolic"])
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidData { .. }), "{error:?}");
    time_series
        .register("Users", "BloodPressure", ["High", "Low"])
        .await?;
    Ok(())
}
