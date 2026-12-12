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
}
