//! Samples for the "Bulk insert" page (`book/src/client-api/bulk-insert.md`).

// ANCHOR: basic
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct Employee {
    #[serde(default)]
    pub id: Option<String>,
    pub first_name: String,
    pub last_name: String,
}

/// Inserts `count` employees and returns their ids.
pub async fn insert_employees(store: &DocumentStore, count: usize) -> Result<Vec<String>> {
    let mut bulk_insert = store.bulk_insert()?;
    let mut ids = Vec::with_capacity(count);
    for i in 0..count {
        let employee = Employee {
            id: None,
            first_name: format!("First {i}"),
            last_name: format!("Last {i}"),
        };
        // The id comes from the conventions (HiLo by default): `Employees/1-A`, ...
        ids.push(bulk_insert.store(&employee).await?);
    }
    // Sends the end of the stream and reports the server's errors.
    bulk_insert.finish().await?;
    Ok(ids)
}
// ANCHOR_END: basic

// ANCHOR: ids_and_metadata
use serde_json::{Map, json};

/// Stores employees under ids of your own, one of them with extra metadata.
pub async fn insert_with_ids(store: &DocumentStore) -> Result<()> {
    let mut bulk_insert = store.bulk_insert()?;
    let employee = Employee {
        id: None,
        first_name: "Robert".to_owned(),
        last_name: "King".to_owned(),
    };
    bulk_insert
        .store_with_id(&employee, "employees/robert")
        .await?;

    let mut metadata = Map::new();
    metadata.insert("@expires".to_owned(), json!("2030-01-01T00:00:00.0000000Z"));
    bulk_insert
        .store_with_id_and_metadata(&employee, "employees/temporary", metadata)
        .await?;
    bulk_insert.finish().await?;
    Ok(())
}
// ANCHOR_END: ids_and_metadata

// ANCHOR: options
use ravendb_client::documents::bulk_insert::{BulkInsertOptions, CompressionLevel};

/// Inserts into `database` with the smallest traffic, skipping documents that didn't change.
pub async fn insert_compressed(
    store: &DocumentStore,
    database: &str,
    employees: &[Employee],
) -> Result<()> {
    let options = BulkInsertOptions::new()
        .with_compression_level(CompressionLevel::SmallestSize)
        .with_skip_overwrite_if_unchanged(true);
    let mut bulk_insert = store.bulk_insert_with(Some(database), options)?;
    for employee in employees {
        bulk_insert.store(employee).await?;
    }
    bulk_insert.finish().await?;
    Ok(())
}
// ANCHOR_END: options

// ANCHOR: extensions
use ravendb_client::serde::parse_date_time;
use std::time::Duration;

/// Stores a sensor document with a counter, a time series and an attachment.
pub async fn insert_sensor(store: &DocumentStore, photo: Vec<u8>) -> Result<()> {
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .store_with_id(&json!({ "Name": "Boiler" }), "sensors/1")
        .await?;

    bulk_insert
        .counters_for("sensors/1")?
        .increment("restarts", 1)
        .await?;

    {
        // The time series command stays open until `readings` is dropped.
        let start = parse_date_time("2024-05-01T08:00:00Z")?;
        let mut readings = bulk_insert.time_series_for("sensors/1", "Temperature")?;
        for (minute, celsius) in [61.5, 62.0, 61.8].into_iter().enumerate() {
            let at = start + Duration::from_secs(60 * minute as u64);
            readings.append_with_tag(at, celsius, "probes/a").await?;
        }
    }

    bulk_insert
        .attachments_for("sensors/1")?
        .store("photo.jpg", photo)
        .content_type("image/jpeg")
        .await?;
    bulk_insert.finish().await?;
    Ok(())
}
// ANCHOR_END: extensions

// ANCHOR: typed_time_series
use ravendb_client::TimeSeriesValues;

/// The values of a reading: value 0 is the temperature, value 1 the pressure.
#[derive(Debug, Default, Clone, PartialEq, TimeSeriesValues)]
pub struct Reading {
    #[time_series_value(0)]
    pub celsius: f64,
    #[time_series_value(1)]
    pub bar: f64,
}

/// Appends readings, a minute apart, to the `Readings` time series of `sensors/1`.
pub async fn insert_readings(store: &DocumentStore, readings: &[Reading]) -> Result<()> {
    let start = parse_date_time("2024-05-01T09:00:00Z")?;
    let mut bulk_insert = store.bulk_insert()?;
    {
        // Without a name, the time series is named after the type: "Readings".
        let mut series = bulk_insert.typed_time_series_for::<Reading>("sensors/1", None)?;
        for (minute, reading) in readings.iter().enumerate() {
            let at = start + Duration::from_secs(60 * minute as u64);
            series.append_with_tag(at, reading, "probes/a").await?;
        }
    }
    bulk_insert.finish().await?;
    Ok(())
}
// ANCHOR_END: typed_time_series

// ANCHOR: stream_attachment
use ravendb_client::http::StreamBody;

/// Stores a file as an attachment, read while it is sent.
pub async fn insert_file(
    store: &DocumentStore,
    file: impl tokio::io::AsyncRead + Send + 'static,
    length: u64,
) -> Result<()> {
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .store_with_id(&json!({ "Name": "Report" }), "reports/1")
        .await?;
    bulk_insert
        .attachments_for("reports/1")?
        .store_stream("report.pdf", StreamBody::from_reader(file), length)
        .content_type("application/pdf")
        .await?;
    bulk_insert.finish().await?;
    Ok(())
}
// ANCHOR_END: stream_attachment

// ANCHOR: errors
/// Inserts employees, reporting how a failure ended the bulk insert.
pub async fn insert_or_explain(store: &DocumentStore, employees: &[Employee]) -> Result<()> {
    let mut bulk_insert = store.bulk_insert()?;
    for employee in employees {
        if let Err(error) = bulk_insert.store(employee).await {
            if let Error::BulkInsertAborted { message, .. } = &error {
                eprintln!("the server stopped the bulk insert: {message}");
            }
            return Err(error);
        }
    }
    bulk_insert.finish().await
}
// ANCHOR_END: errors

// ANCHOR: progress
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

/// Inserts employees and returns how many the server reported as processed.
pub async fn insert_with_progress(store: &DocumentStore, employees: &[Employee]) -> Result<i64> {
    let mut bulk_insert = store.bulk_insert()?;
    let processed = Arc::new(AtomicI64::new(0));
    let seen = processed.clone();
    // Register before the first store.
    let _registration = bulk_insert.on_progress(move |progress| {
        seen.store(progress.documents_processed, Ordering::Relaxed);
    });
    for employee in employees {
        bulk_insert.store(employee).await?;
    }
    bulk_insert.finish().await?;
    Ok(processed.load(Ordering::Relaxed))
}
// ANCHOR_END: progress

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::documents::operations::GetStatisticsOperation;
    use ravendb_client::documents::operations::attachments::GetAttachmentOperation;
    use ravendb_client::documents::operations::counters::GetCountersOperation;
    use ravendb_client::documents::operations::time_series::GetTimeSeriesOperation;

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;

        let ids = insert_employees(&store, 100).await?;
        assert_eq!(ids.len(), 100);
        let mut session = store.open_session()?;
        let first = session
            .load::<Employee>(ids[0].as_str())
            .await?
            .expect("stored");
        assert_eq!(first.read().first_name, "First 0");

        insert_with_ids(&store).await?;
        let mut session = store.open_session()?;
        let temporary = session
            .load::<Employee>("employees/temporary")
            .await?
            .expect("stored");
        let metadata = session.advanced().metadata_for(&temporary)?;
        assert!(metadata.get("@expires").is_some());

        insert_sensor(&store, vec![1, 2, 3]).await?;
        let counters = store
            .operations()
            .send(GetCountersOperation::new("sensors/1", ["restarts"]))
            .await?
            .expect("counters");
        assert_eq!(
            counters.counters[0].as_ref().map(|c| c.total_value),
            Some(1)
        );
        let readings = store
            .operations()
            .send(GetTimeSeriesOperation::new("sensors/1", "Temperature")?)
            .await?
            .expect("time series");
        assert_eq!(readings.entries.len(), 3);
        let measured = [
            Reading {
                celsius: 61.5,
                bar: 2.1,
            },
            Reading {
                celsius: 62.0,
                bar: 2.2,
            },
        ];
        insert_readings(&store, &measured).await?;
        let mut session = store.open_session()?;
        let stored = session
            .typed_time_series_for::<Reading>("sensors/1", None)?
            .get()
            .await?
            .expect("time series");
        let values: Vec<Reading> = stored.into_iter().map(|entry| entry.value).collect();
        assert_eq!(values, measured);
        let photo = store
            .operations()
            .send(GetAttachmentOperation::new("sensors/1", "photo.jpg"))
            .await?
            .expect("attachment");
        assert_eq!(photo.details.content_type.as_deref(), Some("image/jpeg"));

        let report = b"%PDF-1.7 not really".to_vec();
        let length = report.len() as u64;
        insert_file(&store, std::io::Cursor::new(report), length).await?;
        let stored = store
            .operations()
            .send(GetAttachmentOperation::new("reports/1", "report.pdf"))
            .await?
            .expect("attachment");
        assert_eq!(stored.details.size, length as i64);

        let employees: Vec<Employee> = (0..10)
            .map(|i| Employee {
                id: Some(format!("employees/progress-{i}")),
                first_name: format!("First {i}"),
                last_name: "Progress".to_owned(),
            })
            .collect();
        insert_or_explain(&store, &employees).await?;
        let processed = insert_with_progress(&store, &employees).await?;
        assert!((0..=10).contains(&processed));

        insert_compressed(&store, db.name(), &employees).await?;
        let statistics = store
            .maintenance()
            .send(GetStatisticsOperation::new())
            .await?;
        // 100 + 2 + 2 + 10 documents and the HiLo document.
        assert_eq!(statistics.count_of_documents, 115);

        store.close().await;
        db.delete().await?;
        Ok(())
    }
}
