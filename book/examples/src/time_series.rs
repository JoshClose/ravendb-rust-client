//! Samples for the page `book/src/document-extensions/time-series.md`.
//!
//! Timestamps are `chrono::DateTime<Utc>`. The samples parse them from text with
//! `ravendb_client::serde::parse_date_time` so they don't need chrono themselves.

// ANCHOR: append
use ravendb_client::documents::operations::time_series::{
    AppendOperation, DeleteOperation, TimeSeriesBatchOperation, TimeSeriesOperation,
};
use ravendb_client::prelude::*;
use ravendb_client::serde::parse_date_time;
use std::time::Duration;

/// Records five heart-rate measurements of `users/1`, one a minute, then removes the
/// second one.
pub async fn record_heart_rates(store: &DocumentStore) -> Result<()> {
    let start = parse_date_time("2024-05-01T08:00:00Z")?;

    let mut heart_rate = TimeSeriesOperation::new("HeartRate");
    for (minute, bpm) in [72.0, 75.0, 78.0, 74.0, 71.0].into_iter().enumerate() {
        let at = start + Duration::from_secs(60 * minute as u64);
        heart_rate.append(AppendOperation::new(at, [bpm]).with_tag("watches/fitbit"));
    }
    // The document must exist; the batch fails otherwise.
    store
        .operations()
        .send(TimeSeriesBatchOperation::new("users/1", heart_rate))
        .await?;

    let second = start + Duration::from_secs(60);
    let mut cleanup = TimeSeriesOperation::new("HeartRate");
    cleanup.delete(DeleteOperation::new(Some(second), Some(second)));
    store
        .operations()
        .send(TimeSeriesBatchOperation::new("users/1", cleanup))
        .await?;
    Ok(())
}
// ANCHOR_END: append

// ANCHOR: read
use ravendb_client::documents::operations::time_series::GetTimeSeriesOperation;

/// The average heart rate of `users/1` in the first three minutes, if it has one.
pub async fn average_heart_rate(store: &DocumentStore) -> Result<Option<f64>> {
    let from = parse_date_time("2024-05-01T08:00:00Z")?;
    let operation = GetTimeSeriesOperation::new("users/1", "HeartRate")?
        .from(from)
        .to(from + Duration::from_secs(180));
    let Some(range) = store.operations().send(operation).await? else {
        return Ok(None); // no such document or time series
    };
    if range.entries.is_empty() {
        return Ok(None);
    }
    let mut sum = 0.0;
    for entry in &range.entries {
        sum += entry.value()?; // fails for entries with several values
    }
    Ok(Some(sum / range.entries.len() as f64))
}
// ANCHOR_END: read

// ANCHOR: read_many
use ravendb_client::documents::operations::time_series::{
    GetMultipleTimeSeriesOperation, TimeSeriesRange,
};

/// How many entries each time series of `users/1` has after 08:02.
pub async fn entries_after_two_minutes(store: &DocumentStore) -> Result<Vec<(String, usize)>> {
    let from = parse_date_time("2024-05-01T08:02:00Z")?;
    let operation = GetMultipleTimeSeriesOperation::new(
        "users/1",
        [
            TimeSeriesRange::new("HeartRate").from(from),
            TimeSeriesRange::new("BloodPressure").from(from),
        ],
    )?;
    let Some(details) = store.operations().send(operation).await? else {
        return Ok(Vec::new());
    };
    let mut counts: Vec<_> = details
        .values
        .iter()
        .map(|(name, ranges)| (name.clone(), ranges[0].entries.len()))
        .collect();
    counts.sort();
    Ok(counts)
}
// ANCHOR_END: read_many

// ANCHOR: statistics
use ravendb_client::documents::operations::time_series::GetTimeSeriesStatisticsOperation;

/// Prints the size and time span of each time series of a document.
pub async fn describe_time_series(store: &DocumentStore, document_id: &str) -> Result<usize> {
    let Some(statistics) = store
        .operations()
        .send(GetTimeSeriesStatisticsOperation::new(document_id))
        .await?
    else {
        return Ok(0);
    };
    for series in &statistics.time_series {
        println!(
            "{}: {} entries from {} to {}",
            series.name, series.number_of_entries, series.start_date, series.end_date
        );
    }
    Ok(statistics.time_series.len())
}
// ANCHOR_END: statistics

// ANCHOR: policies
use ravendb_client::util::TimeValue;

/// Keeps a week of raw heart rates, hourly averages for a year and daily ones forever.
pub async fn set_retention(store: &DocumentStore) -> Result<()> {
    let time_series = store.time_series();
    time_series
        .set_raw_policy("Users", TimeValue::from_days(7))
        .await?;
    time_series
        .set_policy(
            "Users",
            "ByHour",
            TimeValue::from_hours(1),
            TimeValue::from_years(1),
        )
        .await?;
    time_series
        .set_policy(
            "Users",
            "ByDay",
            TimeValue::from_days(1),
            TimeValue::MAX_VALUE,
        )
        .await?;
    Ok(())
}
// ANCHOR_END: policies

// ANCHOR: configuration
use ravendb_client::documents::operations::time_series::{
    ConfigureTimeSeriesOperation, RawTimeSeriesPolicy, TimeSeriesCollectionConfiguration,
    TimeSeriesConfiguration, TimeSeriesPolicy,
};

/// Replaces the whole time-series configuration of the database in one request.
pub async fn configure_time_series(store: &DocumentStore) -> Result<()> {
    let users = TimeSeriesCollectionConfiguration::new()
        .with_raw_policy(RawTimeSeriesPolicy::new(TimeValue::from_days(7))?)
        .with_policies([
            TimeSeriesPolicy::new("ByHour", TimeValue::from_hours(1), TimeValue::from_years(1))?,
            TimeSeriesPolicy::new("ByDay", TimeValue::from_days(1), TimeValue::MAX_VALUE)?,
        ]);
    let mut configuration = TimeSeriesConfiguration::new()
        .with_collection("Users", users)
        .with_policy_check_frequency(Duration::from_secs(300));
    configuration.add_value_name("Users", "BloodPressure", ["Systolic", "Diastolic"]);

    // Optional: the checks the server runs, before sending.
    configuration.initialize_rollup_and_retention()?;
    store
        .maintenance()
        .send(ConfigureTimeSeriesOperation::new(configuration))
        .await?;
    Ok(())
}
// ANCHOR_END: configuration

// ANCHOR: value_names
/// Names the value of the `HeartRate` time series of users.
pub async fn name_heart_rate_value(store: &DocumentStore) -> Result<()> {
    store
        .time_series()
        .register("Users", "HeartRate", ["BPM"])
        .await
}
// ANCHOR_END: value_names

// ANCHOR: session_append
/// Records heart rates of `users/1` through the session, then deletes the second one: the
/// changes are sent with the next `save_changes`, in one command per time series.
pub async fn record_in_session(store: &DocumentStore) -> Result<()> {
    let start = parse_date_time("2024-05-02T08:00:00Z")?;
    let mut session = store.open_session()?;
    let mut heart_rate = session.time_series_for("users/1", "HeartRate")?;
    for (minute, bpm) in [70.0, 73.0, 76.0].into_iter().enumerate() {
        let at = start + Duration::from_secs(60 * minute as u64);
        heart_rate.append_with_tag(at, [bpm], "watches/fitbit")?;
    }
    session.save_changes().await?;

    // The server applies a time series' deletes before its appends, so this deletion goes
    // in a later save_changes than the append it undoes.
    session
        .time_series_for("users/1", "HeartRate")?
        .delete_at(start + Duration::from_secs(60))?;
    session.save_changes().await?;
    Ok(())
}
// ANCHOR_END: session_append

// ANCHOR: session_read
/// Reads the heart rates of `users/1` on 2 May, then the first two of them again: the
/// second read is served from the session's cache.
pub async fn read_in_session(store: &DocumentStore) -> Result<(usize, usize, i32)> {
    let from = parse_date_time("2024-05-02T00:00:00Z")?;
    let to = parse_date_time("2024-05-03T00:00:00Z")?;
    let mut session = store.open_session()?;
    let mut heart_rate = session.time_series_for("users/1", "HeartRate")?;
    let day = heart_rate
        .get()
        .from(from)
        .to(to)
        .await?
        .unwrap_or_default();
    let first_two = heart_rate
        .get()
        .from(from)
        .to(to)
        .page_size(2)
        .await?
        .unwrap_or_default();
    Ok((
        day.len(),
        first_two.len(),
        session.advanced().number_of_requests(),
    ))
}
// ANCHOR_END: session_read

// ANCHOR: session_stream
use futures_util::TryStreamExt;

/// The highest heart rate of `users/1` since 2 May, read from the server one entry at a
/// time.
pub async fn highest_heart_rate(store: &DocumentStore) -> Result<Option<f64>> {
    let from = parse_date_time("2024-05-02T00:00:00Z")?;
    let mut session = store.open_session()?;
    let mut entries = session
        .time_series_for("users/1", "HeartRate")?
        .stream()
        .from(from)
        .await?;

    let mut highest: Option<f64> = None;
    while let Some(entry) = entries.try_next().await? {
        let bpm = entry.value()?;
        highest = Some(highest.map_or(bpm, |highest| highest.max(bpm)));
    }
    Ok(highest)
}
// ANCHOR_END: session_stream

// ANCHOR: session_include
/// Loads `users/1` with its heart rates of 2 May: reading them afterwards needs no request.
pub async fn load_with_heart_rates(store: &DocumentStore) -> Result<usize> {
    let from = parse_date_time("2024-05-02T00:00:00Z")?;
    let to = parse_date_time("2024-05-03T00:00:00Z")?;
    let mut session = store.open_session()?;
    let user = session
        .load::<serde_json::Value>("users/1")
        .include_time_series_range("HeartRate", Some(from), Some(to))
        .await?;
    assert!(user.is_some());
    let entries = session
        .time_series_for("users/1", "HeartRate")?
        .get()
        .from(from)
        .to(to)
        .await?
        .unwrap_or_default();
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(entries.len())
}
// ANCHOR_END: session_include

// ANCHOR: typed
use ravendb_client::TimeSeriesValues;

/// The values of a blood-pressure entry: value 0 is the systolic pressure, value 1 the
/// diastolic one.
#[derive(Debug, Default, Clone, PartialEq, TimeSeriesValues)]
pub struct BloodPressure {
    #[time_series_value(0)]
    pub systolic: f64,
    #[time_series_value(1)]
    pub diastolic: f64,
}

/// Names the values of the `BloodPressures` time series of users after the fields, then
/// writes and reads an entry as a `BloodPressure`.
pub async fn typed_blood_pressure(store: &DocumentStore) -> Result<Option<BloodPressure>> {
    // Users/BloodPressures: ["Systolic", "Diastolic"]
    store
        .time_series()
        .register_type::<User, BloodPressure>(None)
        .await?;

    let at = parse_date_time("2024-05-02T09:00:00Z")?;
    let mut session = store.open_session()?;
    // The name defaults to the collection name of the type: "BloodPressures".
    session
        .typed_time_series_for::<BloodPressure>("users/1", None)?
        .append(
            at,
            &BloodPressure {
                systolic: 120.0,
                diastolic: 80.0,
            },
        )?;
    session.save_changes().await?;

    let mut session = store.open_session()?;
    let mut blood_pressure = session.typed_time_series_for::<BloodPressure>("users/1", None)?;
    let entries = blood_pressure
        .get()
        .from(at)
        .to(at)
        .await?
        .unwrap_or_default();
    Ok(entries.into_iter().next().map(|entry| entry.value))
}

/// The entity type whose collection (`Users`) the values are registered for.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize, ravendb_client::Document)]
pub struct User {
    pub id: Option<String>,
}
// ANCHOR_END: typed

// ANCHOR: rollup
/// The highest systolic pressure of each hour of 2 May, from the `ByHour` rollup of the
/// `BloodPressures` time series (`BloodPressures@ByHour`).
pub async fn hourly_maximums(store: &DocumentStore) -> Result<Vec<f64>> {
    let mut session = store.open_session()?;
    let mut by_hour = session.time_series_rollup_for::<BloodPressure>("users/1", "ByHour", None)?;
    let entries = by_hour.get().await?.unwrap_or_default();
    Ok(entries.iter().map(|entry| entry.max().systolic).collect())
}
// ANCHOR_END: rollup

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::documents::commands::PutDocumentCommand;
    use serde_json::json;

    #[test]
    fn invalid_arguments_fail_before_sending() {
        assert!(GetTimeSeriesOperation::new("users/1", "").is_err());
        assert!(TimeSeriesPolicy::new("ByHour", TimeValue::ZERO, TimeValue::MAX_VALUE).is_err());
        assert!(RawTimeSeriesPolicy::new(TimeValue::from_hours(-1)).is_err());
        // One month can't be compared with 30 days.
        assert!(
            TimeValue::from_months(1)
                .try_compare(&TimeValue::from_days(30))
                .is_err()
        );
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        let mut put = PutDocumentCommand::new(
            "users/1",
            None,
            &json!({"Name": "Ann", "@metadata": {"@collection": "Users"}}),
        )?;
        store
            .request_executor(None)?
            .execute(&mut put, None)
            .await?;

        record_heart_rates(&store).await?;
        let average = average_heart_rate(&store).await?.unwrap();
        assert!((average - (72.0 + 78.0 + 74.0) / 3.0).abs() < 1e-9);

        let mut blood_pressure = TimeSeriesOperation::new("BloodPressure");
        let at = parse_date_time("2024-05-01T08:03:00Z")?;
        blood_pressure.append(AppendOperation::new(at, [120.0, 80.0]));
        store
            .operations()
            .send(TimeSeriesBatchOperation::new("users/1", blood_pressure))
            .await?;
        assert_eq!(
            entries_after_two_minutes(&store).await?,
            [("BloodPressure".to_owned(), 1), ("HeartRate".to_owned(), 3)]
        );
        assert_eq!(describe_time_series(&store, "users/1").await?, 2);
        assert_eq!(describe_time_series(&store, "users/missing").await?, 0);

        match set_retention(&store).await {
            Err(Error::LicenseLimit { .. }) => {
                eprintln!("skipping the policy samples: the server's license has no rollups");
                return Ok(());
            }
            other => other?,
        }
        configure_time_series(&store).await?;
        name_heart_rate_value(&store).await?;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_session_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        let mut put = PutDocumentCommand::new(
            "users/1",
            None,
            &json!({"Name": "Ann", "@metadata": {"@collection": "Users"}}),
        )?;
        store
            .request_executor(None)?
            .execute(&mut put, None)
            .await?;

        record_in_session(&store).await?;
        // two entries, the second read from the cache: one request
        assert_eq!(read_in_session(&store).await?, (2, 2, 1));
        assert_eq!(highest_heart_rate(&store).await?, Some(76.0));
        assert_eq!(load_with_heart_rates(&store).await?, 2);
        assert_eq!(
            typed_blood_pressure(&store).await?,
            Some(BloodPressure {
                systolic: 120.0,
                diastolic: 80.0
            })
        );
        // no rollup policy: no rollup entries
        assert!(hourly_maximums(&store).await?.is_empty());
        Ok(())
    }
}
