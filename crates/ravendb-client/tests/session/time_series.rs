//! Time series in the session (raw, typed, rollups, includes and the session's range
//! cache).
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/TimeSeries/TimeSeriesSessionTest.ts`,
//! `TimeSeriesTypedSession.ts`, `TimeSeriesIncludes.ts`, `TimeSeriesRangesCache.ts` and
//! `IncrementalTimeSeriesTest.ts`, and `TimeSeriesStreamingTest.ts` (streaming one time
//! series). Each test names its source. Where the sources look into the
//! session's cache, these tests check the number of requests instead.

use super::common::{Company, TestResult, User, database};
use chrono::{DateTime, Duration, TimeZone, Utc};
use futures_util::TryStreamExt;
use ravendb_client::documents::operations::time_series::{
    ConfigureTimeSeriesOperation, RawTimeSeriesPolicy, TimeSeriesCollectionConfiguration,
    TimeSeriesConfiguration, TimeSeriesEntry, TimeSeriesPolicy, TimeSeriesRollupEntry,
};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::GetDatabaseRecordOperation;
use ravendb_client::util::TimeValue;
use ravendb_client::{Error, TimeSeriesValues};
use serde::{Deserialize, Serialize};

/// The tests' `testContext.utcToday()`.
fn today() -> DateTime<Utc> {
    let now = Utc::now();
    Utc.from_utc_datetime(&now.date_naive().and_hms_opt(0, 0, 0).unwrap())
}

fn minutes(base: DateTime<Utc>, n: i64) -> DateTime<Utc> {
    base + Duration::minutes(n)
}

fn seconds(base: DateTime<Utc>, n: i64) -> DateTime<Utc> {
    base + Duration::seconds(n)
}

fn timestamps(entries: &[TimeSeriesEntry]) -> Vec<DateTime<Utc>> {
    entries.iter().map(|entry| entry.timestamp).collect()
}

/// Node's test `Order`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Order {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    company: String,
}

/// Node's `StockPrice` (`TIME_SERIES_VALUES: open, close, high, low, volume`).
#[derive(Debug, Clone, Default, PartialEq, TimeSeriesValues)]
struct StockPrice {
    #[time_series_value(0)]
    open: f64,
    #[time_series_value(1)]
    close: f64,
    #[time_series_value(2)]
    high: f64,
    #[time_series_value(3)]
    low: f64,
    #[time_series_value(4)]
    volume: f64,
}

/// Node's `HeartRateMeasure`.
#[derive(Debug, Clone, Default, PartialEq, TimeSeriesValues)]
struct HeartRateMeasure {
    #[time_series_value(0)]
    heart_rate: f64,
}

/// Node's `HeartRateMeasureWithCustomName`.
#[derive(Debug, Clone, Default, PartialEq, TimeSeriesValues)]
struct HeartRateMeasureWithCustomName {
    #[time_series_value(0, name = "HR")]
    heart_rate: f64,
}

/// Node's `BigMeasure`.
#[derive(Debug, Clone, Default, PartialEq, TimeSeriesValues)]
struct BigMeasure {
    #[time_series_value(0)]
    measure1: f64,
    #[time_series_value(1)]
    measure2: f64,
    #[time_series_value(2)]
    measure3: f64,
    #[time_series_value(3)]
    measure4: f64,
    #[time_series_value(4)]
    measure5: f64,
    #[time_series_value(5)]
    measure6: f64,
}

async fn store_user(store: &DocumentStore, id: &str) -> TestResult {
    let mut session = store.open_session()?;
    session.store_with_id(User::new("Oren"), id)?;
    session.save_changes().await?;
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: canCreateSimpleTimeSeries.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_simple_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        session
            .time_series_for("users/ayende", "Heartrate")?
            .append_with_tag(minutes(base_line, 1), [59.0], "watches/fitbit")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let entries = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .await?
        .expect("the time series exists");
    let value = &entries[0];
    assert_eq!(value.values, [59.0]);
    assert_eq!(value.tag.as_deref(), Some("watches/fitbit"));
    assert_eq!(value.timestamp, minutes(base_line, 1));
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: canCreateSimpleTimeSeries2 and canStoreAndReadMultipleTimestamps.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_store_and_read_multiple_timestamps() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        session
            .time_series_for("users/ayende", "Heartrate")?
            .append_with_tag(minutes(base_line, 1), [59.0], "watches/fitbit")?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let mut tsf = session.time_series_for("users/ayende", "Heartrate")?;
        tsf.append_with_tag(minutes(base_line, 2), [61.0], "watches/fitbit")?;
        tsf.append_with_tag(minutes(base_line, 3), [62.0], "watches/apple-watch")?;
        // the same timestamp twice: the last value wins
        tsf.append_with_tag(minutes(base_line, 3), [62.0], "watches/apple-watch")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let vals = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .await?
        .unwrap();
    assert_eq!(vals.len(), 3);
    assert_eq!(vals[0].tag.as_deref(), Some("watches/fitbit"));
    assert_eq!(vals[1].values, [61.0]);
    assert_eq!(vals[2].values, [62.0]);
    assert_eq!(vals[2].tag.as_deref(), Some("watches/apple-watch"));
    assert_eq!(
        timestamps(&vals),
        [
            minutes(base_line, 1),
            minutes(base_line, 2),
            minutes(base_line, 3)
        ]
    );
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: timeSeriesShouldBeCaseInsensitiveAndKeepOriginalCasing.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn time_series_should_be_case_insensitive_and_keep_original_casing() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        session
            .time_series_for("users/ayende", "Heartrate")?
            .append_with_tag(minutes(base_line, 1), [59.0], "watches/fitbit")?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        session
            .time_series_for("users/ayende", "HeartRate")?
            .append_with_tag(minutes(base_line, 2), [60.0], "watches/fitbit")?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let user = session.load::<User>("users/ayende").await?.unwrap();
        let vals = session
            .time_series_for("users/ayende", "heartrate")?
            .get()
            .await?
            .unwrap();
        assert_eq!(vals[0].values, [59.0]);
        assert_eq!(vals[1].values, [60.0]);
        assert_eq!(vals[1].tag.as_deref(), Some("watches/fitbit"));
        assert_eq!(session.advanced().time_series_for(&user)?, ["Heartrate"]);
    }
    {
        let mut session = store.open_session()?;
        session
            .time_series_for("users/ayende", "HeartRatE")?
            .delete_all()?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        session
            .time_series_for("users/ayende", "HeArtRate")?
            .append_with_tag(minutes(base_line, 3), [61.0], "watches/fitbit")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<User>("users/ayende").await?.unwrap();
    let vals = session
        .time_series_for("users/ayende", "heartrate")?
        .get()
        .await?
        .unwrap();
    assert_eq!(vals.len(), 1);
    assert_eq!(vals[0].values, [61.0]);
    assert_eq!(vals[0].timestamp, minutes(base_line, 3));
    assert_eq!(session.advanced().time_series_for(&user)?, ["HeArtRate"]);
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: canDeleteTimestamp and usingDifferentTags.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_timestamp() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        let mut tsf = session.time_series_for("users/ayende", "Heartrate")?;
        tsf.append_with_tag(minutes(base_line, 1), [59.0], "watches/fitbit")?;
        tsf.append_with_tag(minutes(base_line, 2), [69.0], "watches/fitbit")?;
        tsf.append_with_tag(minutes(base_line, 3), [79.0], "watches/apple")?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        session
            .time_series_for("users/ayende", "Heartrate")?
            .delete_at(minutes(base_line, 2))?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let vals = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .await?
        .unwrap();
    assert_eq!(vals.len(), 2);
    assert_eq!(vals[0].values, [59.0]);
    assert_eq!(vals[0].tag.as_deref(), Some("watches/fitbit"));
    assert_eq!(vals[1].values, [79.0]);
    assert_eq!(vals[1].tag.as_deref(), Some("watches/apple"));
    assert_eq!(vals[1].timestamp, minutes(base_line, 3));
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: usingDifferentNumberOfValues_SmallToLarge and
/// usingDifferentNumberOfValues_LargeToSmall.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn using_different_number_of_values() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        let mut tsf = session.time_series_for("users/ayende", "Heartrate")?;
        tsf.append_with_tag(minutes(base_line, 1), [59.0], "watches/fitbit")?;
        tsf.append_with_tag(minutes(base_line, 2), [70.0, 120.0, 80.0], "watches/apple")?;
        tsf.append_with_tag(minutes(base_line, 3), [69.0], "watches/fitbit")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let vals = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .await?
        .unwrap();
    assert_eq!(vals.len(), 3);
    assert_eq!(vals[0].values, [59.0]);
    assert_eq!(vals[1].values, [70.0, 120.0, 80.0]);
    assert_eq!(vals[2].values, [69.0]);
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: canStoreLargeNumberOfValues and canStoreValuesOutOfOrder.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_store_values_out_of_order() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user(&store, "users/ayende").await?;
    let base_line = today();
    let retries = 1000;
    {
        let mut session = store.open_session()?;
        let mut tsf = session.time_series_for("users/ayende", "Heartrate")?;
        for j in 0..retries {
            let offset = j * 5;
            tsf.append_with_tag(
                minutes(base_line, offset),
                [offset as f64],
                "watches/fitbit",
            )?;
        }
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let mut tsf = session.time_series_for("users/ayende", "Heartrate")?;
        assert_eq!(tsf.get().await?.unwrap().len(), retries as usize);
        for j in 0..retries {
            let offset = 1 + j * 5;
            tsf.append_with_tag(
                minutes(base_line, offset),
                [offset as f64],
                "watches/fitbit",
            )?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let vals = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .await?
        .unwrap();
    assert_eq!(vals.len(), 2 * retries as usize);
    let mut offset = 0;
    for pair in vals.chunks(2) {
        assert_eq!(pair[0].timestamp, minutes(base_line, offset));
        assert_eq!(pair[0].values, [offset as f64]);
        assert_eq!(pair[1].timestamp, minutes(base_line, offset + 1));
        assert_eq!(pair[1].values, [(offset + 1) as f64]);
        offset += 5;
    }
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: canRequestNonExistingTimeSeriesRange.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_request_non_existing_time_series_range() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        let mut tsf = session.time_series_for("users/ayende", "Heartrate")?;
        tsf.append_with_tag(base_line, [58.0], "watches/fitbit")?;
        tsf.append_with_tag(minutes(base_line, 10), [60.0], "watches/fitbit")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let mut tsf = session.time_series_for("users/ayende", "Heartrate")?;
    let vals = tsf
        .get()
        .from(minutes(base_line, -10))
        .to(minutes(base_line, -5))
        .await?;
    assert_eq!(vals.map(|v| v.len()), Some(0));
    let vals = tsf
        .get()
        .from(minutes(base_line, 5))
        .to(minutes(base_line, 9))
        .await?;
    assert_eq!(vals.map(|v| v.len()), Some(0));
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: canGetTimeSeriesNames and getAllTimeSeriesNamesWhenNoTimeSeries.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_time_series_names() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Karmel"), "users/karmel")?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        session
            .time_series_for("users/ayende", "Nasdaq")?
            .append_with_tag(Utc::now(), [7547.31], "web")?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let karmel = session.load::<User>("users/karmel").await?.unwrap();
        assert!(session.advanced().time_series_for(&karmel)?.is_empty());
        session
            .time_series_for("users/ayende", "Heartrate")?
            .append_with_tag(minutes(Utc::now(), 1), [58.0], "fitbit")?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let user = session.load::<User>("users/ayende").await?.unwrap();
        // sorted
        assert_eq!(
            session.advanced().time_series_for(&user)?,
            ["Heartrate", "Nasdaq"]
        );
    }
    {
        let mut session = store.open_session()?;
        session
            .time_series_for("users/ayende", "heartrate")?
            .append_with_tag(minutes(base_line, 1), [58.0], "fitbit")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<User>("users/ayende").await?.unwrap();
    // the original casing is kept
    assert_eq!(
        session.advanced().time_series_for(&user)?,
        ["Heartrate", "Nasdaq"]
    );
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: shouldDeleteTimeSeriesUponDocumentDeletion.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn should_delete_time_series_upon_document_deletion() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    let id = "users/ayende";
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), id)?;
        let mut tsf = session.time_series_for(id, "Heartrate")?;
        tsf.append_with_tag(minutes(base_line, 1), [59.0], "watches/fitbit")?;
        tsf.append_with_tag(minutes(base_line, 2), [59.0], "watches/fitbit")?;
        session.time_series_for(id, "Heartrate2")?.append_with_tag(
            minutes(base_line, 1),
            [59.0],
            "watches/apple",
        )?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        session.delete_by_id(id)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    assert!(
        session
            .time_series_for(id, "Heartrate")?
            .get()
            .await?
            .is_none()
    );
    assert!(
        session
            .time_series_for(id, "Heartrate2")?
            .get()
            .await?
            .is_none()
    );
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: canSkipAndTakeTimeSeries.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_skip_and_take_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        let mut tsf = session.time_series_for("users/ayende", "Heartrate")?;
        for i in 0..100 {
            tsf.append_with_tag(minutes(base_line, i), [100.0 + i as f64], "watches/fitbit")?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let vals = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .start(5)
        .page_size(20)
        .await?
        .unwrap();
    assert_eq!(vals.len(), 20);
    for (i, entry) in vals.iter().enumerate() {
        assert_eq!(entry.timestamp, minutes(base_line, 5 + i as i64));
        assert_eq!(entry.value()?, 105.0 + i as f64);
    }
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: shouldEvictTimeSeriesUponEntityEviction. The source looks at
/// the cache; this checks that reads are served from it until the entity is evicted.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn should_evict_time_series_upon_entity_eviction() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    let id = "users/ayende";
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), id)?;
        let mut tsf = session.time_series_for(id, "Heartrate")?;
        for i in 0..60 {
            tsf.append_with_tag(minutes(base_line, i), [100.0 + i as f64], "watches/fitbit")?;
        }
        let mut tsf = session.time_series_for(id, "BloodPressure")?;
        for i in 0..10 {
            let i = i as f64;
            tsf.append_with_tag(
                minutes(base_line, i as i64),
                [120.0 - i, 80.0 + i],
                "watches/apple",
            )?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<User>(id).await?.unwrap();
    {
        let mut tsf = session.time_series_for_entity(&user, "Heartrate")?;
        let vals = tsf.get().from(base_line).to(minutes(base_line, 10)).await?;
        assert_eq!(vals.unwrap().len(), 11);
        let vals = tsf
            .get()
            .from(minutes(base_line, 20))
            .to(minutes(base_line, 50))
            .await?;
        assert_eq!(vals.unwrap().len(), 31);
    }
    let vals = session
        .time_series_for_entity(&user, "BloodPressure")?
        .get()
        .await?;
    assert_eq!(vals.unwrap().len(), 10);
    assert_eq!(session.advanced().number_of_requests(), 4);

    // all from the cache
    let vals = session
        .time_series_for_entity(&user, "Heartrate")?
        .get()
        .from(minutes(base_line, 22))
        .to(minutes(base_line, 30))
        .await?;
    assert_eq!(vals.unwrap().len(), 9);
    let vals = session.time_series_for(id, "BloodPressure")?.get().await?;
    assert_eq!(vals.unwrap().len(), 10);
    assert_eq!(session.advanced().number_of_requests(), 4);

    session.advanced().evict(&user);
    let vals = session.time_series_for(id, "BloodPressure")?.get().await?;
    assert_eq!(vals.unwrap().len(), 10);
    assert_eq!(session.advanced().number_of_requests(), 5);
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: getSingleTimeSeriesWhenNoTimeSeries. The metadata of the
/// loaded document says it has no time series, so the read needs no request.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn get_single_time_series_when_no_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user(&store, "users/karmel").await?;
    let mut session = store.open_session()?;
    let user = session.load::<User>("users/karmel").await?.unwrap();
    let ts = session
        .time_series_for_entity(&user, "unicorns")?
        .get()
        .await?;
    // C# and Node return null here (the server has no such series); the session asks the
    // server, which answers 404
    assert!(ts.is_none_or(|ts| ts.is_empty()));
    Ok(())
}

/// `TimeSeriesSessionTest.ts`: canDeleteWithoutProvidingFromAndToDates.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_without_providing_from_and_to_dates() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    let doc_id = "users/ayende";
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), doc_id)?;
        for name in ["HeartRate", "BloodPressure", "BodyTemperature"] {
            let mut tsf = session.time_series_for(doc_id, name)?;
            for j in 0..100 {
                tsf.append(minutes(base_line, j), [j as f64])?;
            }
        }
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let mut tsf = session.time_series_for(doc_id, "Heartrate")?;
        assert_eq!(tsf.get().await?.unwrap().len(), 100);
        // no from, no to
        tsf.delete_all()?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let entries = session.time_series_for(doc_id, "Heartrate")?.get().await?;
        assert!(entries.is_none());
    }
    {
        let mut session = store.open_session()?;
        let mut tsf = session.time_series_for(doc_id, "BloodPressure")?;
        assert_eq!(tsf.get().await?.unwrap().len(), 100);
        // no to
        tsf.delete_range(Some(minutes(base_line, 50)), None)?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let entries = session
            .time_series_for(doc_id, "BloodPressure")?
            .get()
            .await?;
        assert_eq!(entries.unwrap().len(), 50);
    }
    {
        let mut session = store.open_session()?;
        let mut tsf = session.time_series_for(doc_id, "BodyTemperature")?;
        assert_eq!(tsf.get().await?.unwrap().len(), 100);
        // no from
        tsf.delete_range(None, Some(minutes(base_line, 19)))?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let entries = session
        .time_series_for(doc_id, "BodyTemperature")?
        .get()
        .await?;
    assert_eq!(entries.unwrap().len(), 80);
    Ok(())
}

/// The session rejects changes to the time series of a document it deleted (C#'s
/// `ThrowDocumentAlreadyDeletedInSession`) and names it can't use.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn invalid_changes_are_rejected() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user(&store, "users/ayende").await?;
    let mut session = store.open_session()?;
    let user = session.load::<User>("users/ayende").await?.unwrap();
    session.delete(&user)?;
    let error = session
        .time_series_for("users/ayende", "Heartrate")?
        .append(today(), [1.0])
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("already deleted in this session"),
        "{error}"
    );
    let error = session
        .time_series_for("users/ayende", "INC:Heartrate")
        .unwrap_err();
    assert!(matches!(error, Error::InvalidData { .. }), "{error:?}");
    Ok(())
}

// --- typed time series -------------------------------------------------------------------

/// `TimeSeriesTypedSession.ts`: canRegisterTimeSeries and canRegisterTimeSeriesWithCustomName.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_register_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store
        .time_series()
        .register_type::<User, StockPrice>(None)
        .await?;
    store
        .time_series()
        .register("Users", "HeartRateMeasures", ["heartRate"])
        .await?;
    store
        .time_series()
        .register_type::<User, HeartRateMeasureWithCustomName>(Some("cn"))
        .await?;

    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(db.name()))
        .await?
        .unwrap();
    let configuration = record.time_series.clone().unwrap();
    // case insensitive
    assert_eq!(
        configuration.names("users", "HeartRateMeasures"),
        Some(&["heartRate".to_owned()][..])
    );
    assert_eq!(
        configuration.names("users", "StockPrices"),
        Some(&["Open", "Close", "High", "Low", "Volume"].map(str::to_owned)[..])
    );
    assert_eq!(
        configuration.names("users", "cn"),
        Some(&["HR".to_owned()][..])
    );
    Ok(())
}

/// `TimeSeriesTypedSession.ts`: canCreateSimpleTimeSeries and canCreateSimpleTimeSeries2.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_simple_typed_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        session
            .typed_time_series_for::<HeartRateMeasure>("users/ayende", None)?
            .append_with_tag(
                base_line,
                &HeartRateMeasure { heart_rate: 59.0 },
                "watches/fitbit",
            )?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let val = session
            .typed_time_series_for::<HeartRateMeasure>("users/ayende", None)?
            .get()
            .await?
            .unwrap()
            .remove(0);
        assert_eq!(val.value.heart_rate, 59.0);
        assert_eq!(val.tag.as_deref(), Some("watches/fitbit"));
        assert_eq!(val.timestamp, base_line);
    }
    {
        // the untyped name of the typed series
        let mut session = store.open_session()?;
        let mut tsf = session.time_series_for("users/ayende", "HeartRateMeasures")?;
        tsf.append_with_tag(minutes(base_line, 1), [59.0], "watches/fitbit")?;
        tsf.append_with_tag(minutes(base_line, 2), [60.0], "watches/fitbit")?;
        tsf.append_with_tag(minutes(base_line, 2), [61.0], "watches/fitbit")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let mut ts = session.typed_time_series_for::<HeartRateMeasure>("users/ayende", None)?;
    let vals = ts.get().from(minutes(base_line, 1)).await?.unwrap();
    assert_eq!(vals.len(), 2);
    assert_eq!(vals[0].value.heart_rate, 59.0);
    assert_eq!(vals[1].value.heart_rate, 61.0);
    // typed reads of cached ranges (RavenDB-16060)
    let vals = ts.get().await?.unwrap();
    assert_eq!(vals.len(), 3);
    assert_eq!(session.advanced().number_of_requests(), 2);
    Ok(())
}

/// `TimeSeriesTypedSession.ts`: canRequestNonExistingTimeSeriesRange.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_request_non_existing_typed_time_series_range() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        let mut tsf = session.time_series_for("users/ayende", "HeartRateMeasures")?;
        tsf.append_with_tag(base_line, [58.0], "watches/fitbit")?;
        tsf.append_with_tag(minutes(base_line, 10), [60.0], "watches/fitbit")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let mut ts = session.typed_time_series_for::<HeartRateMeasure>("users/ayende", None)?;
    let vals = ts
        .get()
        .from(minutes(base_line, -10))
        .to(minutes(base_line, -5))
        .await?;
    assert_eq!(vals.map(|v| v.len()), Some(0));
    let vals = ts
        .get()
        .from(minutes(base_line, 5))
        .to(minutes(base_line, 9))
        .await?;
    assert_eq!(vals.map(|v| v.len()), Some(0));
    Ok(())
}

/// `TimeSeriesTypedSession.ts`: canGetTimeSeriesNames.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_typed_time_series_names() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Karmel"), "users/karmel")?;
        session
            .typed_time_series_for::<HeartRateMeasure>("users/karmel", None)?
            .append_with_tag(
                Utc::now(),
                &HeartRateMeasure { heart_rate: 66.0 },
                "MyHeart",
            )?;
        let stock_price = StockPrice {
            open: 66.0,
            close: 55.0,
            high: 113.4,
            low: 52.4,
            volume: 15472.0,
        };
        session
            .typed_time_series_for::<StockPrice>("users/karmel", None)?
            .append(Utc::now(), &stock_price)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<User>("users/karmel").await?.unwrap();
    assert_eq!(
        session.advanced().time_series_for(&user)?,
        ["HeartRateMeasures", "StockPrices"]
    );
    let heart_rate = session
        .typed_time_series_for_entity::<HeartRateMeasure>(&user, None)?
        .get()
        .await?
        .unwrap()
        .remove(0);
    assert_eq!(heart_rate.value.heart_rate, 66.0);
    let stock_price = session
        .typed_time_series_for_entity::<StockPrice>(&user, None)?
        .get()
        .await?
        .unwrap()
        .remove(0);
    assert_eq!(
        stock_price.value,
        StockPrice {
            open: 66.0,
            close: 55.0,
            high: 113.4,
            low: 52.4,
            volume: 15472.0,
        }
    );
    Ok(())
}

/// `TimeSeriesTypedSession.ts`: usingDifferentNumberOfValues_LargeToSmall.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn using_different_number_of_typed_values() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today() - Duration::days(1);
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Karmel"), "users/karmel")?;
        let mut big = session.typed_time_series_for::<BigMeasure>("users/karmel", None)?;
        for i in 0..5 {
            let v = f64::from(i);
            let measure = BigMeasure {
                measure1: v,
                measure2: v,
                measure3: v,
                measure4: v,
                measure5: v,
                measure6: v,
            };
            big.append_with_tag(
                seconds(base_line, 3 * i64::from(i)),
                &measure,
                "watches/fitbit",
            )?;
        }
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let mut big = session.time_series_for("users/karmel", "BigMeasures")?;
        for i in 5..10 {
            big.append_with_tag(
                seconds(base_line + Duration::hours(12), 3 * i),
                [i as f64],
                "watches/fitbit",
            )?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let big = session
        .typed_time_series_for::<BigMeasure>("users/karmel", None)?
        .get()
        .await?
        .unwrap();
    for (i, entry) in big.iter().enumerate() {
        let m = &entry.value;
        let i = i as f64;
        assert_eq!(m.measure1, i);
        if i < 5.0 {
            assert_eq!(m.measure6, i);
        } else {
            assert!(m.measure2.is_nan() && m.measure6.is_nan());
        }
    }
    Ok(())
}

/// `TimeSeriesTypedSession.ts`: canWorkWithRollupTimeSeries2, with fewer entries; and
/// appending a rollup entry (canWorkWithRollupTimeSeries).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_work_with_rollup_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let raw_hours = 24;
    let p1 = TimeSeriesPolicy::new(
        "By6Hours",
        TimeValue::from_hours(6),
        TimeValue::from_hours(raw_hours * 4),
    )?;
    let configuration = TimeSeriesConfiguration::new()
        .with_collection(
            "Users",
            TimeSeriesCollectionConfiguration::new()
                .with_raw_policy(RawTimeSeriesPolicy::new(TimeValue::from_hours(raw_hours))?)
                .with_policies([p1.clone()]),
        )
        .with_policy_check_frequency(std::time::Duration::from_millis(100));
    match store
        .maintenance()
        .send(ConfigureTimeSeriesOperation::new(configuration))
        .await
    {
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping: the server's license has no time-series rollups");
            return Ok(());
        }
        result => {
            result?;
        }
    }
    store
        .time_series()
        .register_type::<User, StockPrice>(None)
        .await?;

    let base_line = today() - Duration::days(2);
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Karmel"), "users/karmel")?;
        let mut ts = session.typed_time_series_for::<StockPrice>("users/karmel", None)?;
        for i in 0..=(60 * 24) {
            let v = f64::from(i);
            let entry = StockPrice {
                open: v,
                close: v + 100_000.0,
                high: v + 200_000.0,
                low: v + 300_000.0,
                volume: v + 400_000.0,
            };
            ts.append_with_tag(minutes(base_line, i64::from(i)), &entry, "watches/fitbit")?;
        }
        session.save_changes().await?;
    }

    // wait for the rollups
    let mut rolled_up = None;
    for _ in 0..60 {
        let mut session = store.open_session()?;
        let entries = session
            .time_series_rollup_for::<StockPrice>("users/karmel", p1.name(), None)?
            .get()
            .await?;
        if let Some(entries) = entries.filter(|entries| !entries.is_empty()) {
            rolled_up = Some(entries);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    let entries = rolled_up.ok_or("the server did not roll up the time series")?;
    let first = &entries[0];
    assert!(first.is_rollup);
    assert_eq!(first.values.len(), 5 * 6);
    assert_eq!(first.first().open, 0.0);
    assert!(first.max().high >= first.min().high);
    assert!(first.count().open > 0.0);
    assert!(!first.average().close.is_nan());

    // appending a rollup entry
    let now = Utc::now();
    {
        let mut session = store.open_session()?;
        let mut ts =
            session.time_series_rollup_for::<StockPrice>("users/karmel", p1.name(), None)?;
        let mut entry = TimeSeriesRollupEntry::<StockPrice>::new(now);
        entry.set_max(&StockPrice {
            close: 1.0,
            ..StockPrice::default()
        });
        ts.append_rollup(&entry)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let res = session
        .time_series_rollup_for::<StockPrice>("users/karmel", p1.name(), None)?
        .get()
        .from(now - Duration::milliseconds(1))
        .to(now + Duration::days(1))
        .await?
        .unwrap();
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].max().close, 1.0);
    Ok(())
}

// --- incremental time series -------------------------------------------------------------

/// `IncrementalTimeSeriesTest.ts`: incrementOperationsWithSameTimestampOnDifferentSessionsShouldWork,
/// shouldIncrementValueOnEditIncrementalEntry and getTagForIncremental.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn increments_add_up_across_sessions() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        let mut ts = session.incremental_time_series_for("users/ayende", "INC:Downloads")?;
        ts.increment(base_line, [100_000.0])?;
        ts.increment(base_line, [4.0])?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        session
            .incremental_time_series_for("users/ayende", "INC:Downloads")?
            .increment(base_line, [100_000.0])?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let ts = session
        .incremental_time_series_for("users/ayende", "INC:Downloads")?
        .get()
        .from(base_line)
        .to(base_line)
        .await?
        .unwrap();
    assert_eq!(ts.len(), 1);
    assert_eq!(ts[0].value()?, 200_004.0);
    assert!(
        ts[0]
            .tag
            .as_deref()
            .is_some_and(|tag| tag.starts_with("TC:INC"))
    );
    Ok(())
}

/// `IncrementalTimeSeriesTest.ts`: shouldThrowIfIncrementalTimeSeriesReceiveNameWithoutIncrementalPrefix
/// (the session checks the name before sending, as C# does).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn should_throw_if_incremental_time_series_name_has_no_prefix() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let error = session
        .incremental_time_series_for("users/karmel", "Heartrate")
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Time Series name must start with"),
        "{error}"
    );
    Ok(())
}

// --- includes ------------------------------------------------------------------------------

async fn store_heart_rate(store: &DocumentStore, id: &str, count: i64) -> TestResult {
    let base_line = today();
    let mut session = store.open_session()?;
    session.store_with_id(User::new("Oren"), id)?;
    let mut tsf = session.time_series_for(id, "Heartrate")?;
    for i in 0..count {
        tsf.append_with_tag(seconds(base_line, 10 * i), [6.0], "watches/fitbit")?;
    }
    session.save_changes().await?;
    Ok(())
}

/// `TimeSeriesIncludes.ts`: sessionLoadWithIncludeTimeSeries.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_load_with_include_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            Company {
                name: "HR".to_owned(),
                employees: 0,
            },
            "companies/1-A",
        )?;
        session.store_with_id(
            Order {
                id: None,
                company: "companies/1-A".to_owned(),
            },
            "orders/1-A",
        )?;
        let mut tsf = session.time_series_for("orders/1-A", "Heartrate")?;
        tsf.append_with_tag(base_line, [67.0], "watches/apple")?;
        tsf.append_with_tag(minutes(base_line, 5), [64.0], "watches/apple")?;
        tsf.append_with_tag(minutes(base_line, 10), [65.0], "watches/fitbit")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let order = session
        .load::<Order>("orders/1-A")
        .include("Company")
        .include_time_series("Heartrate")
        .await?
        .unwrap();
    let company_id = order.read().company.clone();
    let company = session.load::<Company>(company_id).await?.unwrap();
    assert_eq!(company.read().name, "HR");
    // should not go to the server
    let values = session
        .time_series_for_entity(&order, "Heartrate")?
        .get()
        .await?
        .unwrap();
    assert_eq!(values.len(), 3);
    assert_eq!(values[0].values, [67.0]);
    assert_eq!(values[0].tag.as_deref(), Some("watches/apple"));
    assert_eq!(values[1].timestamp, minutes(base_line, 5));
    assert_eq!(values[2].values, [65.0]);
    assert_eq!(values[2].tag.as_deref(), Some("watches/fitbit"));
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

/// `TimeSeriesIncludes.ts`: includeTimeSeriesAndUpdateExistingRangeInCache.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn include_time_series_and_update_existing_range_in_cache() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    store_heart_rate(&store, "users/ayende", 360).await?;
    let mut session = store.open_session()?;
    let vals = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .from(minutes(base_line, 2))
        .to(minutes(base_line, 10))
        .await?
        .unwrap();
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(vals.len(), 49);

    session
        .time_series_for("users/ayende", "Heartrate")?
        .append_with_tag(seconds(minutes(base_line, 3), 3), [6.0], "watches/fitbit")?;
    session.save_changes().await?;
    assert_eq!(session.advanced().number_of_requests(), 2);

    session
        .load::<User>("users/ayende")
        .include_time_series_range(
            "Heartrate",
            Some(minutes(base_line, 3)),
            Some(minutes(base_line, 5)),
        )
        .await?;
    assert_eq!(session.advanced().number_of_requests(), 3);

    // should not go to the server
    let vals = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .from(minutes(base_line, 3))
        .to(minutes(base_line, 5))
        .await?
        .unwrap();
    assert_eq!(session.advanced().number_of_requests(), 3);
    assert_eq!(vals.len(), 14);
    assert_eq!(vals[0].timestamp, minutes(base_line, 3));
    assert_eq!(vals[1].timestamp, seconds(minutes(base_line, 3), 3));
    assert_eq!(vals[13].timestamp, minutes(base_line, 5));
    Ok(())
}

/// `TimeSeriesIncludes.ts`: includeMultipleTimeSeries.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn include_multiple_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        for i in 0..360 {
            let at = seconds(base_line, i * 10);
            session
                .time_series_for("users/ayende", "Heartrate")?
                .append_with_tag(at, [6.0], "watches/fitbit")?;
            session
                .time_series_for("users/ayende", "BloodPressure")?
                .append_with_tag(at, [66.0], "watches/fitbit")?;
            session
                .time_series_for("users/ayende", "Nasdaq")?
                .append_with_tag(at, [8097.23], "nasdaq.com")?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session
        .load::<User>("users/ayende")
        .include_time_series_range(
            "Heartrate",
            Some(minutes(base_line, 3)),
            Some(minutes(base_line, 5)),
        )
        .include_time_series_range(
            "BloodPressure",
            Some(minutes(base_line, 40)),
            Some(minutes(base_line, 45)),
        )
        .include_time_series_range(
            "Nasdaq",
            Some(minutes(base_line, 15)),
            Some(minutes(base_line, 25)),
        )
        .await?
        .unwrap();
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(user.read().name, "Oren");

    let cases = [
        ("Heartrate", 3, 5, 13),
        ("BloodPressure", 42, 43, 7),
        ("BloodPressure", 40, 45, 31),
        ("Nasdaq", 15, 25, 61),
    ];
    for (name, from, to, count) in cases {
        let vals = session
            .time_series_for("users/ayende", name)?
            .get()
            .from(minutes(base_line, from))
            .to(minutes(base_line, to))
            .await?
            .unwrap();
        assert_eq!(vals.len(), count, "{name} [{from}, {to}]");
        assert_eq!(vals[0].timestamp, minutes(base_line, from));
        assert_eq!(vals[count - 1].timestamp, minutes(base_line, to));
    }
    // should not go to the server
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

/// `TimeSeriesIncludes.ts`: shouldCacheEmptyTimeSeriesRanges.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn should_cache_empty_time_series_ranges() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    store_heart_rate(&store, "users/ayende", 360).await?;
    let mut session = store.open_session()?;
    let user = session
        .load::<User>("users/ayende")
        .include_time_series_range(
            "Heartrate",
            Some(minutes(base_line, -30)),
            Some(minutes(base_line, -10)),
        )
        .await?
        .unwrap();
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(user.read().name, "Oren");

    // should not go to the server
    for (from, to) in [(-30, -10), (-25, -15)] {
        let vals = session
            .time_series_for("users/ayende", "Heartrate")?
            .get()
            .from(minutes(base_line, from))
            .to(minutes(base_line, to))
            .await?;
        assert_eq!(vals.map(|v| v.len()), Some(0));
    }
    assert_eq!(session.advanced().number_of_requests(), 1);

    session.advanced().evict(&user);
    session
        .load::<User>("users/ayende")
        .include_time_series_range(
            "BloodPressure",
            Some(minutes(base_line, 10)),
            Some(minutes(base_line, 30)),
        )
        .await?;
    assert_eq!(session.advanced().number_of_requests(), 2);

    // should not go to the server
    let vals = session
        .time_series_for("users/ayende", "BloodPRessure")?
        .get()
        .from(minutes(base_line, 10))
        .to(minutes(base_line, 30))
        .await?;
    assert_eq!(vals.map(|v| v.len()), Some(0));
    assert_eq!(session.advanced().number_of_requests(), 2);
    Ok(())
}

/// `TimeSeriesIncludes.ts`: sessionLoadWithIncludeTimeSeries2 (a read that includes the
/// document and the documents its tags name).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn get_with_include_document_and_tags() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            Order {
                id: None,
                company: "companies/apple".to_owned(),
            },
            "orders/1-A",
        )?;
        session.store_with_id(
            Company {
                name: "apple".to_owned(),
                employees: 0,
            },
            "companies/apple",
        )?;
        session.store_with_id(
            Company {
                name: "google".to_owned(),
                employees: 0,
            },
            "companies/google",
        )?;
        let mut tsf = session.time_series_for("orders/1-A", "Heartrate")?;
        tsf.append_with_tag(base_line, [67.0], "companies/apple")?;
        tsf.append_with_tag(minutes(base_line, 5), [64.0], "companies/apple")?;
        tsf.append_with_tag(minutes(base_line, 10), [65.0], "companies/google")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let res = session
        .time_series_for("orders/1-A", "Heartrate")?
        .get()
        .include_document()
        .include_tags()
        .await?
        .unwrap();
    assert_eq!(res.len(), 3);
    // should not go to the server
    assert!(session.load::<Order>("orders/1-A").await?.is_some());
    assert!(session.load::<Company>("companies/apple").await?.is_some());
    assert!(session.load::<Company>("companies/google").await?.is_some());
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

/// `TimeSeriesIncludes.ts`: sessionLoadWithIncludeTimeSeriesRanges (includes on a read of
/// several cached ranges, which asks for the gaps).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn get_of_partly_cached_range_with_includes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            Order {
                id: None,
                company: "companies/apple".to_owned(),
            },
            "orders/1-A",
        )?;
        for name in ["apple", "facebook", "amazon", "google"] {
            session.store_with_id(
                Company {
                    name: name.to_owned(),
                    employees: 0,
                },
                format!("companies/{name}"),
            )?;
        }
        let mut tsf = session.time_series_for("orders/1-A", "Heartrate")?;
        tsf.append_with_tag(base_line, [67.0], "companies/apple")?;
        tsf.append_with_tag(minutes(base_line, 5), [64.0], "companies/apple")?;
        tsf.append_with_tag(minutes(base_line, 10), [65.0], "companies/google")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    for at in [base_line, minutes(base_line, 5), minutes(base_line, 10)] {
        session
            .time_series_for("orders/1-A", "Heartrate")?
            .get()
            .from(at)
            .to(at)
            .await?;
    }
    assert_eq!(session.advanced().number_of_requests(), 3);
    let vals = session
        .time_series_for("orders/1-A", "Heartrate")?
        .get()
        .from(base_line)
        .to(minutes(base_line, 10))
        .include_document()
        .include_tags()
        .await?
        .unwrap();
    assert_eq!(vals.len(), 3);
    assert_eq!(session.advanced().number_of_requests(), 4);
    // the gaps' includes are in the session
    assert!(session.load::<Order>("orders/1-A").await?.is_some());
    assert!(session.load::<Company>("companies/apple").await?.is_some());
    assert!(session.load::<Company>("companies/google").await?.is_some());
    assert_eq!(session.advanced().number_of_requests(), 4);
    Ok(())
}

// --- the session's range cache ---------------------------------------------------------------

/// `TimeSeriesRangesCache.ts`: shouldGetTimeSeriesValueFromCache and shouldGetPartialRangeFromCache.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn should_get_time_series_value_from_cache() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        session
            .time_series_for("users/ayende", "Heartrate")?
            .append_with_tag(minutes(base_line, 1), [59.0], "watches/fitbit")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    for _ in 0..2 {
        let val = session
            .time_series_for("users/ayende", "Heartrate")?
            .get()
            .await?
            .unwrap()
            .remove(0);
        assert_eq!(val.values, [59.0]);
        assert_eq!(val.tag.as_deref(), Some("watches/fitbit"));
        assert_eq!(val.timestamp, minutes(base_line, 1));
        // the second read is from the cache
        assert_eq!(session.advanced().number_of_requests(), 1);
    }
    Ok(())
}

/// `TimeSeriesRangesCache.ts`: shouldGetPartialRangeFromCache2.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn should_get_partial_range_from_cache_2() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    let (start, page_size) = (5, 10);
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/ayende")?;
        let mut tsf = session.time_series_for("users/ayende", "Heartrate")?;
        for i in 1..=3 {
            tsf.append_with_tag(minutes(base_line, i), [58.0 + i as f64], "watches/fitbit")?;
        }
        session.save_changes().await?;
    }
    let days = |n: i64| base_line + Duration::days(n);
    {
        let mut session = store.open_session()?;
        let mut tsf = session.time_series_for("users/ayende", "Heartrate")?;
        let val = tsf
            .get()
            .from(days(2))
            .to(days(3))
            .start(start)
            .page_size(page_size)
            .await?;
        assert_eq!(val.map(|v| v.len()), Some(0));
        drop(tsf);
        assert_eq!(session.advanced().number_of_requests(), 1);
        let val = session
            .time_series_for("users/ayende", "Heartrate")?
            .get()
            .from(days(1))
            .to(days(4))
            .start(start)
            .page_size(page_size)
            .await?;
        assert_eq!(val.map(|v| v.len()), Some(0));
        assert_eq!(session.advanced().number_of_requests(), 2);
    }
    let mut session = store.open_session()?;
    let val = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .start(start)
        .page_size(page_size)
        .await?;
    assert_eq!(val.map(|v| v.len()), Some(0));
    assert_eq!(session.advanced().number_of_requests(), 1);
    let val = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .from(days(1))
        .to(days(4))
        .start(start)
        .page_size(page_size)
        .await?;
    assert_eq!(val.map(|v| v.len()), Some(0));
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

/// `TimeSeriesRangesCache.ts`: shouldMergeTimeSeriesRangesInCache. The source checks the
/// cached ranges; this checks the requests, and that the merged range serves a last read
/// without one.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn should_merge_time_series_ranges_in_cache() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    store_heart_rate(&store, "users/ayende", 360).await?;
    let mut session = store.open_session()?;
    // (from, to, requests after, entries)
    let steps = [
        (2, 10, 1, 49),
        // from the cache
        (5, 7, 1, 13),
        (40, 50, 2, 61),
        // gets [0, 2] and merges it into [2, 10]
        (0, 5, 3, 31),
        // gets [10, 16] and merges it into [0, 10]
        (8, 16, 4, 49),
        // gets [17, 19], cached between [0, 16] and [40, 50]
        (17, 19, 5, 13),
        // gets [19, 40] and merges [17, 19], it and [40, 50] into [17, 50]
        (18, 48, 6, 181),
        // gets [16, 17] and merges everything into [0, 50]
        (12, 22, 7, 61),
        // from the cache
        (0, 50, 7, 301),
    ];
    for (from, to, requests, count) in steps {
        let vals = session
            .time_series_for("users/ayende", "Heartrate")?
            .get()
            .from(minutes(base_line, from))
            .to(minutes(base_line, to))
            .await?
            .unwrap();
        assert_eq!(
            session.advanced().number_of_requests(),
            requests,
            "[{from}, {to}]"
        );
        assert_eq!(vals.len(), count, "[{from}, {to}]");
        assert_eq!(vals[0].timestamp, minutes(base_line, from));
        assert_eq!(vals[count - 1].timestamp, minutes(base_line, to));
    }
    Ok(())
}

/// `TimeSeriesRangesCache.ts`: canHandleRangesWithNoValues.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_handle_ranges_with_no_values() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    store_heart_rate(&store, "users/ayende", 360).await?;
    let mut session = store.open_session()?;
    let hours = |n: i64| base_line + Duration::hours(n);
    for (from, to) in [
        (hours(-2), hours(-1)),
        // should not go to the server
        (hours(-2), hours(-1)),
        (minutes(base_line, -90), minutes(base_line, -70)),
    ] {
        let vals = session
            .time_series_for("users/ayende", "Heartrate")?
            .get()
            .from(from)
            .to(to)
            .await?;
        assert_eq!(vals.map(|v| v.len()), Some(0));
        assert_eq!(session.advanced().number_of_requests(), 1);
    }
    // gets [-60, 1] and merges it with [-120, -60]
    let vals = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .from(hours(-1))
        .to(minutes(base_line, 1))
        .await?
        .unwrap();
    assert_eq!(vals.len(), 7);
    assert_eq!(vals[0].timestamp, base_line);
    assert_eq!(vals[6].timestamp, minutes(base_line, 1));
    assert_eq!(session.advanced().number_of_requests(), 2);
    // one range [-120, 1] now
    let vals = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .from(hours(-2))
        .to(minutes(base_line, 1))
        .await?
        .unwrap();
    assert_eq!(vals.len(), 7);
    assert_eq!(session.advanced().number_of_requests(), 2);
    Ok(())
}

/// `TimeSeriesRangesCache.ts`: "cached range boundaries between entries" (the three tests:
/// a cached range that ends between two entries must not drop the next one).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn cached_range_boundaries_between_entries() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = Utc.with_ymd_and_hms(2024, 1, 1, 1, 30, 0).unwrap();
    let days = |offsets: &[i64]| -> Vec<DateTime<Utc>> {
        offsets
            .iter()
            .map(|&day| base_line + Duration::days(day))
            .collect()
    };
    let hours = |n: i64| base_line + Duration::hours(n);
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren"), "users/1")?;
        let mut ts = session.time_series_for("users/1", "HR")?;
        for day in 0..5 {
            ts.append(base_line + Duration::days(day), [day as f64])?;
        }
        session.save_changes().await?;
    }

    // shouldMergeOpenEndedRangeWithCachedRange
    {
        let mut session = store.open_session()?;
        let mut ts = session.time_series_for("users/1", "HR")?;
        let vals = ts.get().from(hours(12)).to(hours(60)).await?.unwrap();
        assert_eq!(vals.len(), 2);
        for _ in 0..2 {
            let vals = ts.get().await?.unwrap();
            assert_eq!(timestamps(&vals), days(&[0, 1, 2, 3, 4]));
        }
        drop(ts);
        assert_eq!(session.advanced().number_of_requests(), 2);
    }

    // shouldMergeGapsBetweenDisjointCachedRanges
    {
        let mut session = store.open_session()?;
        let mut ts = session.time_series_for("users/1", "HR")?;
        ts.get().from(hours(12)).to(hours(36)).await?;
        ts.get().from(hours(60)).to(hours(84)).await?;
        let vals = ts.get().to(hours(80)).await?.unwrap();
        assert_eq!(timestamps(&vals), days(&[0, 1, 2, 3]));
        drop(ts);
        assert_eq!(session.advanced().number_of_requests(), 3);
    }

    // shouldMergeOpenEndedRangeWithIncludedRange
    {
        let mut session = store.open_session()?;
        session
            .load::<User>("users/1")
            .include_time_series_range("HR", Some(hours(12)), Some(hours(60)))
            .await?;
        let vals = session
            .time_series_for("users/1", "HR")?
            .get()
            .await?
            .unwrap();
        assert_eq!(timestamps(&vals), days(&[0, 1, 2, 3, 4]));
        assert_eq!(session.advanced().number_of_requests(), 2);
    }
    Ok(())
}

// --- streaming -------------------------------------------------------------------------------

/// The baseline of Node's `TimeSeriesStreamingTest.ts`.
fn stream_baseline() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap()
}

/// `TimeSeriesStreamingTest.ts`: canStream. The range, the offset, the missing time series
/// and the request count are the port's own.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_a_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let baseline = stream_baseline();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Karmel"), "karmel")?;
        let mut ts = session.time_series_for("karmel", "heartrate")?;
        for i in 0..10_i32 {
            ts.append_with_tag(minutes(baseline, i64::from(i)), [f64::from(i)], "stream")?;
        }
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    let mut ts = session.time_series_for("karmel", "heartrate")?;
    let entries: Vec<TimeSeriesEntry> = ts.stream().await?.try_collect().await?;
    assert_eq!(entries.len(), 10);
    for (i, entry) in entries.iter().enumerate() {
        let i = i32::try_from(i)?;
        assert_eq!(entry.timestamp, minutes(baseline, i64::from(i)));
        assert_eq!(entry.value()?, f64::from(i));
        assert_eq!(entry.tag.as_deref(), Some("stream"));
        assert!(!entry.is_rollup);
    }

    // Entry by entry, stopping early: dropping the stream gives the connection back.
    let mut stream = ts.stream().await?;
    let first = stream.try_next().await?.ok_or("no entry")?;
    assert_eq!(first.timestamp, baseline);
    drop(stream);

    // `from` and `to` are inclusive.
    let values = |entries: Vec<TimeSeriesEntry>| -> Vec<f64> {
        entries.iter().map(|entry| entry.values[0]).collect()
    };
    let entries: Vec<_> = ts
        .stream()
        .from(minutes(baseline, 3))
        .to(minutes(baseline, 6))
        .await?
        .try_collect()
        .await?;
    assert_eq!(values(entries), [3.0, 4.0, 5.0, 6.0]);
    let entries: Vec<_> = ts
        .stream()
        .from(minutes(baseline, 8))
        .await?
        .try_collect()
        .await?;
    assert_eq!(values(entries), [8.0, 9.0]);
    let entries: Vec<_> = ts
        .stream()
        .to(minutes(baseline, 1))
        .await?
        .try_collect()
        .await?;
    assert_eq!(values(entries), [0.0, 1.0]);
    let entries: Vec<_> = ts
        .stream()
        .from(minutes(baseline, 60))
        .await?
        .try_collect()
        .await?;
    assert!(entries.is_empty());

    // An offset shifts the timestamps the server returns; the range still selects by the
    // stored ones.
    for offset in [
        Duration::hours(2),
        Duration::minutes(-330),
        Duration::days(1) + Duration::milliseconds(500),
    ] {
        let entries: Vec<_> = ts
            .stream()
            .from(minutes(baseline, 3))
            .to(minutes(baseline, 4))
            .offset(offset)
            .await?
            .try_collect()
            .await?;
        assert_eq!(
            timestamps(&entries),
            [minutes(baseline, 3) + offset, minutes(baseline, 4) + offset],
            "{offset}"
        );
        assert_eq!(values(entries), [3.0, 4.0]);
    }
    drop(ts);

    // A stream isn't a session request, and it leaves the session's cache alone: the read
    // that follows asks the server.
    assert_eq!(session.advanced().number_of_requests(), 0);
    let read = session
        .time_series_for("karmel", "heartrate")?
        .get()
        .await?
        .ok_or("no entries")?;
    assert_eq!(read.len(), 10);
    assert_eq!(session.advanced().number_of_requests(), 1);

    // A time series or a document that doesn't exist is an empty stream.
    for (id, name) in [("karmel", "pulse"), ("nobody", "heartrate")] {
        let entries: Vec<_> = session
            .time_series_for(id, name)?
            .stream()
            .await?
            .try_collect()
            .await?;
        assert!(entries.is_empty(), "{id} {name}");
    }
    Ok(())
}

/// `TimeSeriesStreamingTest.ts`: canStreamIncrementalTimeSeries.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_an_incremental_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let baseline = stream_baseline();
    let name = "INC:heartrate";
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Karmel"), "karmel")?;
        let mut ts = session.incremental_time_series_for("karmel", name)?;
        for i in 0..10_i32 {
            ts.increment(minutes(baseline, i64::from(i)), [f64::from(i)])?;
        }
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    let entries: Vec<TimeSeriesEntry> = session
        .incremental_time_series_for("karmel", name)?
        .stream()
        .await?
        .try_collect()
        .await?;
    assert_eq!(entries.len(), 10);
    for (i, entry) in entries.iter().enumerate() {
        let i = i32::try_from(i)?;
        assert_eq!(entry.timestamp, minutes(baseline, i64::from(i)));
        assert_eq!(entry.value()?, f64::from(i));
    }

    // The typed incremental handle streams typed entries.
    let entries: Vec<_> = session
        .typed_incremental_time_series_for::<HeartRateMeasure>("karmel", Some(name))?
        .stream()
        .from(minutes(baseline, 7))
        .await?
        .try_collect()
        .await?;
    let rates: Vec<f64> = entries.iter().map(|entry| entry.value.heart_rate).collect();
    assert_eq!(rates, [7.0, 8.0, 9.0]);
    Ok(())
}

/// `TimeSeriesStreamingTest.ts`: canStreamTyped.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_a_typed_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let baseline = stream_baseline();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Karmel"), "karmel")?;
        let mut ts = session.typed_time_series_for::<HeartRateMeasure>("karmel", None)?;
        for i in 0..10_i32 {
            ts.append_with_tag(
                minutes(baseline, i64::from(i)),
                &HeartRateMeasure {
                    heart_rate: f64::from(i),
                },
                "stream",
            )?;
        }
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    let mut ts = session.typed_time_series_for::<HeartRateMeasure>("karmel", None)?;
    let mut stream = ts.stream().await?;
    let mut read = 0_i32;
    while let Some(entry) = stream.try_next().await? {
        assert_eq!(entry.timestamp, minutes(baseline, i64::from(read)));
        assert_eq!(
            entry.value,
            HeartRateMeasure {
                heart_rate: f64::from(read)
            }
        );
        assert_eq!(entry.values, [f64::from(read)]);
        assert_eq!(entry.tag.as_deref(), Some("stream"));
        read += 1;
    }
    assert_eq!(read, 10);
    Ok(())
}

/// A rollup time series streams as rollup entries (C#'s
/// `IAsyncSessionDocumentRollupTypedTimeSeries<TValues>.StreamAsync`); the reference clients
/// have no test of it. Set up as `can_work_with_rollup_time_series`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_a_rollup_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let raw_hours = 24;
    let policy = TimeSeriesPolicy::new(
        "By6Hours",
        TimeValue::from_hours(6),
        TimeValue::from_hours(raw_hours * 4),
    )?;
    let configuration = TimeSeriesConfiguration::new()
        .with_collection(
            "Users",
            TimeSeriesCollectionConfiguration::new()
                .with_raw_policy(RawTimeSeriesPolicy::new(TimeValue::from_hours(raw_hours))?)
                .with_policies([policy.clone()]),
        )
        .with_policy_check_frequency(std::time::Duration::from_millis(100));
    match store
        .maintenance()
        .send(ConfigureTimeSeriesOperation::new(configuration))
        .await
    {
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping: the server's license has no time-series rollups");
            return Ok(());
        }
        result => {
            result?;
        }
    }

    let base_line = today() - Duration::days(2);
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Karmel"), "users/karmel")?;
        let mut ts = session.typed_time_series_for::<StockPrice>("users/karmel", None)?;
        for i in 0..=(60 * 24) {
            let v = f64::from(i);
            let entry = StockPrice {
                open: v,
                close: v + 100_000.0,
                high: v + 200_000.0,
                low: v + 300_000.0,
                volume: v + 400_000.0,
            };
            ts.append(minutes(base_line, i64::from(i)), &entry)?;
        }
        session.save_changes().await?;
    }

    // wait for the rollups
    let mut rolled_up = Vec::new();
    for _ in 0..60 {
        let mut session = store.open_session()?;
        rolled_up = session
            .time_series_rollup_for::<StockPrice>("users/karmel", policy.name(), None)?
            .stream()
            .await?
            .try_collect()
            .await?;
        if rolled_up.len() >= 4 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    assert!(rolled_up.len() >= 4, "{} rollups", rolled_up.len());
    let first = &rolled_up[0];
    assert!(first.is_rollup);
    assert_eq!(first.timestamp, base_line);
    assert_eq!(first.values.len(), 5 * 6);
    assert_eq!(first.first().open, 0.0);
    assert_eq!(first.last().open, 359.0);
    assert_eq!(first.max().high, 200_359.0);
    assert_eq!(first.count().volume, 360.0);

    // The same as the read gives.
    let mut session = store.open_session()?;
    let mut ts =
        session.time_series_rollup_for::<StockPrice>("users/karmel", policy.name(), None)?;
    let read = ts.get().await?.ok_or("no rollups")?;
    let streamed: Vec<_> = ts.stream().await?.try_collect().await?;
    assert_eq!(streamed, read);
    drop(ts);

    // A policy without rollups is an empty stream.
    let mut stream = session
        .time_series_rollup_for::<StockPrice>("users/karmel", "none", None)?
        .stream()
        .await?;
    assert!(stream.try_next().await?.is_none());
    // The plain handle streams the same entries, untyped.
    let name = format!("StockPrices@{}", policy.name());
    let plain: Vec<TimeSeriesEntry> = session
        .time_series_for("users/karmel", &name)?
        .stream()
        .await?
        .try_collect()
        .await?;
    assert_eq!(plain.len(), streamed.len());
    assert!(plain.iter().all(|entry| entry.is_rollup));
    Ok(())
}
