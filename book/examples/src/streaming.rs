//! Samples for the "Streaming" page (`book/src/client-api/streaming.md`).

// ANCHOR: model
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct Order {
    #[serde(default)]
    pub id: Option<String>,
    pub company: String,
    pub total: f64,
}
// ANCHOR_END: model

// ANCHOR: starts_with
use futures_util::TryStreamExt;

/// Adds up the totals of every order, reading the orders as they arrive.
pub async fn total_of_all_orders(store: &DocumentStore) -> Result<f64> {
    let mut session = store.open_session()?;
    let mut orders = session
        .advanced()
        .stream_starts_with::<Order>("orders/")
        .await?;
    let mut total = 0.0;
    while let Some(result) = orders.try_next().await? {
        // result.id, result.change_vector and result.metadata come from the document's
        // metadata; result.document is the entity, with its id field set.
        total += result.document.total;
    }
    Ok(total)
}
// ANCHOR_END: starts_with

// ANCHOR: paging
/// The ids of up to `count` orders after `after`, for paging through a large prefix.
pub async fn next_order_ids(
    store: &DocumentStore,
    after: Option<&str>,
    count: i32,
) -> Result<Vec<String>> {
    let mut session = store.open_session()?;
    let mut builder = session
        .advanced()
        .stream_starts_with::<Order>("orders/")
        .page_size(count);
    if let Some(after) = after {
        builder = builder.start_after(after);
    }
    builder
        .await?
        .try_filter_map(|result| std::future::ready(Ok(result.id)))
        .try_collect()
        .await
}
// ANCHOR_END: paging

// ANCHOR: query
use ravendb_client::documents::queries::IndexQuery;

/// Streams the orders of a company from a collection query and returns them with the
/// number of results the server reported up front.
pub async fn orders_of(store: &DocumentStore, company: &str) -> Result<(i32, Vec<Order>)> {
    let mut session = store.open_session()?;
    let query = IndexQuery::new("from Orders where Company = $company")
        .with_parameter("company", company)?;
    let orders = session.advanced().stream_query::<Order>(query).await?;
    // The statistics are read before the first result.
    let total_results = orders.statistics().map_or(0, |s| s.total_results);
    let orders = orders
        .map_ok(|result| result.document)
        .try_collect()
        .await?;
    Ok((total_results, orders))
}
// ANCHOR_END: query

// ANCHOR: raw_query
/// A projection: one JSON object per order, with only the fields the query selects.
pub async fn large_order_totals(store: &DocumentStore, minimum: f64) -> Result<Vec<f64>> {
    let mut session = store.open_session()?;
    session
        .advanced()
        .stream_raw_query::<serde_json::Value>("from Orders where Total >= $min select Total")
        .add_parameter("min", minimum)
        .await?
        .map_ok(|result| result.document["Total"].as_f64().unwrap_or_default())
        .try_collect()
        .await
}
// ANCHOR_END: raw_query

// ANCHOR: document_query
/// The query builder streams itself: `stream()` instead of awaiting the query.
pub async fn orders_over(store: &DocumentStore, minimum: f64) -> Result<Vec<Order>> {
    let mut session = store.open_session()?;
    session
        .query::<Order>()
        .where_greater_than_or_equal("Total", minimum)
        .order_by_descending_with("Total", OrderingType::Double)
        .stream()
        .await?
        .map_ok(|result| result.document)
        .try_collect()
        .await
}

/// A projection streams into its own type; one selected field streams as the field's value.
pub async fn companies_with_orders(store: &DocumentStore) -> Result<Vec<String>> {
    let mut session = store.open_session()?;
    session
        .query::<Order>()
        .select_fields::<String>(["Company"])
        .distinct()
        .stream()
        .await?
        .map_ok(|result| result.document)
        .try_collect()
        .await
}
// ANCHOR_END: document_query

// ANCHOR: time_series
use ravendb_client::documents::queries::time_series::TimeSeriesRawResult;

/// The highest heart rate of each employee. The entries are read from the response one at
/// a time, so only one of them is in memory however long the time series are.
pub async fn highest_heart_rates(store: &DocumentStore) -> Result<Vec<(String, f64)>> {
    let mut session = store.open_session()?;
    let mut results = session
        .query_collection::<serde_json::Value>("Employees")
        .select_time_series::<TimeSeriesRawResult>("from HeartRates")
        .stream_time_series()
        .await?;

    let mut highest = Vec::new();
    // One result per employee...
    while let Some(mut result) = results.try_next().await? {
        let mut maximum = f64::MIN;
        // ...whose entries arrive one by one. Read them before the next result.
        while let Some(entry) = result.entries.try_next().await? {
            maximum = maximum.max(entry.value()?);
        }
        highest.push((result.id.unwrap_or_default(), maximum));
    }
    Ok(highest)
}
// ANCHOR_END: time_series

// ANCHOR: time_series_whole
use ravendb_client::documents::queries::time_series::TimeSeriesAggregationResult;

/// The highest heart rate of each employee per day, streamed one employee at a time. Each
/// result holds the employee's whole aggregation.
pub async fn daily_heart_rate_maximums(store: &DocumentStore) -> Result<Vec<(String, Vec<f64>)>> {
    let mut session = store.open_session()?;
    session
        .query_collection::<serde_json::Value>("Employees")
        .select_time_series::<TimeSeriesAggregationResult>(
            "from HeartRates group by '1 day' select max()",
        )
        .stream()
        .await?
        .map_ok(|result| {
            let maximums = result
                .document
                .results
                .iter()
                .filter_map(|range| range.max.as_ref()?.first().copied())
                .collect();
            (result.id.unwrap_or_default(), maximums)
        })
        .try_collect()
        .await
}
// ANCHOR_END: time_series_whole

// ANCHOR: into
use tokio::io::AsyncWrite;

/// Writes the server's JSON for a query to `output` (a file, a socket, an HTTP response
/// body) without deserializing it.
pub async fn export_orders<W>(store: &DocumentStore, output: &mut W) -> Result<()>
where
    W: AsyncWrite + Unpin + Send,
{
    let mut session = store.open_session()?;
    session
        .advanced()
        .stream_into(IndexQuery::new("from Orders"), output)
        .await
}

/// The same through the query builder: `stream_into` on the query.
pub async fn export_orders_of<W>(store: &DocumentStore, company: &str, output: &mut W) -> Result<()>
where
    W: AsyncWrite + Unpin + Send,
{
    let mut session = store.open_session()?;
    session
        .query::<Order>()
        .where_equals("Company", company)
        .stream_into(output)
        .await
}

/// Writes the JSON of some orders, loaded by id, to `output`.
pub async fn export_some_orders<W>(
    store: &DocumentStore,
    ids: &[&str],
    output: &mut W,
) -> Result<()>
where
    W: AsyncWrite + Unpin + Send,
{
    let mut session = store.open_session()?;
    session
        .advanced()
        .load_into_stream(ids.iter().copied(), output)
        .await
}
// ANCHOR_END: into

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    async fn store_orders(store: &DocumentStore) -> Result<()> {
        let mut session = store.open_session()?;
        for (i, (company, total)) in [
            ("companies/1", 10.0),
            ("companies/2", 25.5),
            ("companies/1", 100.0),
        ]
        .into_iter()
        .enumerate()
        {
            session.store_with_id(
                Order {
                    id: None,
                    company: company.into(),
                    total,
                },
                format!("orders/{}", i + 1),
            )?;
        }
        session.save_changes().await
    }

    #[derive(Serialize, Deserialize, Document)]
    #[serde(rename_all = "PascalCase")]
    struct Employee {
        #[serde(default)]
        id: Option<String>,
        name: String,
    }

    async fn store_heart_rates(store: &DocumentStore) -> Result<()> {
        use ravendb_client::serde::parse_date_time;
        use std::time::Duration;
        let mut session = store.open_session()?;
        session.store_with_id(
            Employee {
                id: None,
                name: "Nancy".into(),
            },
            "employees/1",
        )?;
        let morning = parse_date_time("2026-03-01T08:00:00Z")?;
        let hour = Duration::from_secs(3600);
        let mut heart_rates = session.time_series_for("employees/1", "HeartRates")?;
        heart_rates.append(morning, [70.0])?;
        heart_rates.append(morning + hour, [80.0])?;
        heart_rates.append(morning + hour * 24, [95.0])?;
        session.save_changes().await
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        store_orders(&store).await?;

        assert_eq!(total_of_all_orders(&store).await?, 135.5);
        assert_eq!(
            next_order_ids(&store, None, 2).await?,
            ["orders/1", "orders/2"]
        );
        assert_eq!(
            next_order_ids(&store, Some("orders/2"), 2).await?,
            ["orders/3"]
        );

        let (total_results, orders) = orders_of(&store, "companies/1").await?;
        assert_eq!(total_results, 2);
        assert_eq!(orders.len(), 2);
        assert!(orders.iter().all(|o| o.id.is_some()));

        let mut totals = large_order_totals(&store, 20.0).await?;
        totals.sort_by(f64::total_cmp);
        assert_eq!(totals, [25.5, 100.0]);

        let mut output = Vec::new();
        export_orders(&store, &mut output).await?;
        let json: Value = serde_json::from_slice(&output)?;
        assert_eq!(json["Results"].as_array().map(Vec::len), Some(3));

        let orders = orders_over(&store, 20.0).await?;
        let totals: Vec<f64> = orders.iter().map(|o| o.total).collect();
        assert_eq!(totals, [100.0, 25.5]);
        let mut companies = companies_with_orders(&store).await?;
        companies.sort();
        assert_eq!(companies, ["companies/1", "companies/2"]);

        let mut output = Vec::new();
        export_orders_of(&store, "companies/2", &mut output).await?;
        let json: Value = serde_json::from_slice(&output)?;
        assert_eq!(json["Results"].as_array().map(Vec::len), Some(1));

        store_heart_rates(&store).await?;
        let maximums = daily_heart_rate_maximums(&store).await?;
        assert_eq!(maximums, [("employees/1".to_owned(), vec![80.0, 95.0])]);
        assert_eq!(
            highest_heart_rates(&store).await?,
            [("employees/1".to_owned(), 95.0)]
        );

        let mut output = Vec::new();
        export_some_orders(&store, &["orders/1", "orders/3"], &mut output).await?;
        let json: Value = serde_json::from_slice(&output)?;
        assert_eq!(json["Results"].as_array().map(Vec::len), Some(2));

        store.close().await;
        Ok(())
    }
}
