//! Aggregation (faceted) query tests: ported from the Node.js client's
//! `test/Ported/Faceted/AggregationTest.ts`, `test/Ported/Faceted/FacetPagingTest.ts`,
//! `test/Ported/Issues/RavenDB_14600.ts` and `test/Ported/Issues/RavenDB_12902.ts` (MIT).

use crate::common::{TestResult, database, wait_for_indexing};
use chrono::{DateTime, Duration as Days, Utc};
use ravendb_client::documents::conventions::DocumentConventions;
use ravendb_client::documents::indexes::{IndexCreationTask, IndexDefinition};
use ravendb_client::documents::operations::indexes::PutIndexesOperation;
use ravendb_client::documents::queries::facets::{
    Facet, FacetOptions, FacetResult, FacetSetup, FacetTermSortMode, FacetValue, RangeBuilder,
    RangeFacet,
};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Order {
    #[serde(default)]
    id: Option<String>,
    currency: String,
    product: String,
    total: f64,
    region: i32,
    quantity: i32,
    tax: f64,
}

impl Order {
    fn new(currency: &str, product: &str, total: f64, region: i32) -> Self {
        Order {
            currency: currency.into(),
            product: product.into(),
            total,
            region,
            ..Order::default()
        }
    }
}

/// The Node.js test's `Orders_All` (a JavaScript index there).
struct OrdersAll;

impl IndexCreationTask for OrdersAll {
    fn index_name(&self) -> String {
        "Orders/All".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map(
                "from o in docs.Orders select new { o.Currency, o.Product, o.Total, o.Quantity, o.Region, o.Tax }",
            )
            .build()
    }
}

async fn orders(store: &DocumentStore, orders: impl IntoIterator<Item = Order>) -> Result<()> {
    OrdersAll.execute(store).await?;
    let mut session = store.open_session()?;
    for order in orders {
        session.store(order).await?;
    }
    session.save_changes().await?;
    wait_for_indexing(store).await
}

/// Milk (EUR 3, NIS 9) and an iPhone (EUR 3333).
fn three_orders() -> [Order; 3] {
    [
        Order::new("EUR", "Milk", 3.0, 0),
        Order::new("NIS", "Milk", 9.0, 0),
        Order::new("EUR", "iPhone", 3333.0, 0),
    ]
}

fn value<'a>(result: &'a FacetResult, range: &str) -> &'a FacetValue {
    result
        .values
        .iter()
        .find(|v| v.range.as_deref() == Some(range))
        .unwrap_or_else(|| panic!("no value {range} in {result:?}"))
}

// Port of AggregationTest.ts "can correctly aggregate - double"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn aggregate_double() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    orders(
        &store,
        [
            Order::new("EUR", "Milk", 1.1, 1),
            Order::new("EUR", "Milk", 1.0, 1),
        ],
    )
    .await?;

    let mut session = store.open_session()?;
    let result = session
        .query_index::<Order>("Orders/All")
        .aggregate_by(|f| f.by_field("Region").max_on("Total").min_on("Total"))
        .execute()
        .await?;
    let facet = &result["Region"];
    assert_eq!(facet.values[0].count, 2);
    assert_eq!(facet.values[0].min, Some(1.0));
    assert_eq!(facet.values[0].max, Some(1.1));
    Ok(())
}

// Port of AggregationTest.ts "can correctly aggregate - multiple items"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn aggregate_multiple_items() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    orders(&store, three_orders()).await?;

    let mut session = store.open_session()?;
    let result = session
        .query_index::<Order>("Orders/All")
        .aggregate_by(|f| f.by_field("Product").sum_on("Total"))
        .and_aggregate_by(|f| f.by_field("Currency").sum_on("Total"))
        .await?;

    let product = &result["Product"];
    assert_eq!(product.values.len(), 2);
    assert_eq!(value(product, "milk").sum, Some(12.0));
    assert_eq!(value(product, "iphone").sum, Some(3333.0));

    let currency = &result["Currency"];
    assert_eq!(currency.values.len(), 2);
    assert_eq!(value(currency, "eur").sum, Some(3336.0));
    assert_eq!(value(currency, "nis").sum, Some(9.0));
    Ok(())
}

// Port of AggregationTest.ts "can correctly aggregate - multiple aggregations"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn aggregate_multiple_aggregations() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    orders(&store, three_orders()).await?;

    let mut session = store.open_session()?;
    let result = session
        .query_index::<Order>("Orders/All")
        .aggregate_by(|f| f.by_field("Product").max_on("Total").min_on("Total"))
        .await?;

    let product = &result["Product"];
    assert_eq!(product.values.len(), 2);
    assert_eq!(value(product, "milk").max, Some(9.0));
    assert_eq!(value(product, "milk").min, Some(3.0));
    assert_eq!(value(product, "iphone").max, Some(3333.0));
    assert_eq!(value(product, "iphone").min, Some(3333.0));
    Ok(())
}

// Port of AggregationTest.ts "can correctly aggregate - display name"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn aggregate_display_name() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    orders(&store, three_orders()).await?;

    let mut session = store.open_session()?;
    let result = session
        .query_index::<Order>("Orders/All")
        .aggregate_by(|f| {
            f.by_field("Product")
                .with_display_name("ProductMax")
                .max_on("Total")
        })
        .and_aggregate_by(|f| f.by_field("Product").with_display_name("ProductMin"))
        .await?;

    assert_eq!(result.len(), 2);
    assert_eq!(result["ProductMax"].values[0].max, Some(3333.0));
    assert_eq!(result["ProductMin"].values[1].count, 2);
    Ok(())
}

// Port of AggregationTest.ts "can correctly aggregate - ranges"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn aggregate_ranges() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    orders(&store, three_orders()).await?;

    let mut session = store.open_session()?;
    let range = RangeBuilder::for_path("Total");
    let result = session
        .query_index::<Order>("Orders/All")
        .aggregate_by(|f| f.by_field("Product").sum_on("Total"))
        .and_aggregate_by(|f| {
            f.by_ranges([
                range.clone().is_less_than(100),
                range
                    .clone()
                    .is_greater_than_or_equal_to(100)
                    .is_less_than(500),
                range
                    .clone()
                    .is_greater_than_or_equal_to(500)
                    .is_less_than(1500),
                range.clone().is_greater_than_or_equal_to(1500),
            ])
            .sum_on("Total")
        })
        .await?;

    assert_eq!(result.len(), 2);
    let product = &result["Product"];
    assert_eq!(value(product, "milk").sum, Some(12.0));
    assert_eq!(value(product, "iphone").sum, Some(3333.0));

    let total = &result["Total"];
    assert_eq!(total.values.len(), 4);
    assert_eq!(value(total, "Total < 100").sum, Some(12.0));
    assert_eq!(value(total, "Total >= 1500").sum, Some(3333.0));
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct ItemsOrder {
    #[serde(default)]
    id: Option<String>,
    items: Vec<String>,
    at: String,
}

/// A date as the C# and Node.js clients write it (`yyyy-MM-ddTHH:mm:ss.fffffffZ`), which
/// the server reads as a date. (chrono's default writes nine fraction digits.)
fn date(at: DateTime<Utc>) -> String {
    format!(
        "{}.{:07}Z",
        at.format("%Y-%m-%dT%H:%M:%S"),
        at.timestamp_subsec_nanos() / 100
    )
}

// Port of AggregationTest.ts "can correctly aggregate - with range counts"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn aggregate_date_ranges() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store
        .maintenance()
        .send(PutIndexesOperation::new([IndexDefinition::builder(
            "ItemsOrders/All",
        )
        .map("from o in docs.ItemsOrders select new { o.At, o.Items }")
        .build()?]))
        .await?;

    let now = Utc::now();
    let order = |items: &[&str], at: DateTime<Utc>| ItemsOrder {
        id: None,
        items: items.iter().map(|s| (*s).to_owned()).collect(),
        at: date(at),
    };
    let mut session = store.open_session()?;
    for item in [
        order(&["first", "second"], now),
        order(&["first", "second"], now - Days::days(1)),
        order(&["first"], now),
        order(&["first"], now),
    ] {
        session.store(item).await?;
    }
    session.save_changes().await?;
    wait_for_indexing(&store).await?;

    let min_value = date(now - Days::days(365 * 40));
    let end0 = date(now - Days::days(2));
    let end1 = date(now - Days::days(1));
    let end2 = date(now);

    let mut session = store.open_session()?;
    let at = RangeBuilder::for_path("At");
    let result = session
        .query_index::<ItemsOrder>("ItemsOrders/All")
        .where_greater_than_or_equal("At", &end0)
        .aggregate_by(|f| {
            f.by_ranges([
                at.clone().is_greater_than_or_equal_to(&min_value),
                at.clone()
                    .is_greater_than_or_equal_to(&end0)
                    .is_less_than(&end1),
                at.clone()
                    .is_greater_than_or_equal_to(&end1)
                    .is_less_than(&end2),
            ])
        })
        .await?;

    let counts: Vec<i32> = result["At"].values.iter().map(|v| v.count).collect();
    assert_eq!(counts, [4, 0, 1]);
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Camera {
    #[serde(default)]
    id: Option<String>,
    manufacturer: String,
    model: String,
    cost: f64,
    megapixels: f64,
}

const MANUFACTURERS: [&str; 5] = ["Sony", "Nikon", "Phillips", "Canon", "Jessops"];
const MODELS: [&str; 5] = ["Model1", "Model2", "Model3", "Model4", "Model5"];

/// `FacetTestContext.getCameras`, with fixed data: distinct counts per manufacturer, so the
/// expected order doesn't depend on how the server breaks ties.
fn cameras() -> Vec<Camera> {
    let weights = [300, 250, 200, 150, 100];
    let mut cameras = Vec::new();
    for (m, count) in weights.iter().enumerate() {
        for i in 0..*count {
            cameras.push(Camera {
                id: None,
                manufacturer: MANUFACTURERS[m].to_owned(),
                model: MODELS[i % MODELS.len()].to_owned(),
                cost: 100.0 + f64::from(i as u32 % 900),
                megapixels: 1.0 + f64::from(i as u32 % 10),
            });
        }
    }
    cameras
}

/// The `setup` of `FacetPagingTest.ts`: the `CameraCost` index (over the cameras only:
/// the Node.js map reads all documents, the facet setup included) and the cameras, saved
/// 40 at a time.
async fn camera_setup(store: &DocumentStore, data: &[Camera]) -> Result<()> {
    store
        .maintenance()
        .send(PutIndexesOperation::new([IndexDefinition::builder("CameraCost")
            .map(
                "from camera in docs.Cameras select new { camera.Manufacturer, camera.Model, camera.Cost, camera.Megapixels }",
            )
            .build()?]))
        .await?;
    let mut session = store.open_session()?;
    for (i, camera) in data.iter().enumerate() {
        session.store(camera.clone()).await?;
        if (i + 1) % 40 == 0 {
            session.save_changes().await?;
        }
    }
    session.save_changes().await?;
    wait_for_indexing(store).await
}

/// The manufacturers (lowercase) and their counts, by count descending.
fn by_hits(data: &[Camera]) -> Vec<(String, i32)> {
    let mut counts: HashMap<String, i32> = HashMap::new();
    for camera in data {
        *counts
            .entry(camera.manufacturer.to_lowercase())
            .or_default() += 1;
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    counts
}

async fn camera_facets(store: &DocumentStore, options: FacetOptions) -> Result<FacetResult> {
    let mut session = store.open_session()?;
    let mut facet = Facet::new("Manufacturer");
    facet.options = Some(options);
    session
        .store(FacetSetup::new("facets/CameraFacets").with_facet(facet))
        .await?;
    session.save_changes().await?;

    let mut results = session
        .query_index::<Camera>("CameraCost")
        .aggregate_using("facets/CameraFacets")
        .await?;
    Ok(results
        .remove("Manufacturer")
        .expect("a Manufacturer facet"))
}

// Port of FacetPagingTest.ts "canPerformFacetedPagingSearchWithNoPageSizeNoMaxResults_HitsDesc"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn facet_paging_no_page_size() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let data = cameras();
    camera_setup(&store, &data).await?;

    let facet = camera_facets(
        &store,
        FacetOptions::new()
            .with_start(2)
            .with_term_sort_mode(FacetTermSortMode::CountDesc)
            .with_include_remaining_terms(true),
    )
    .await?;

    let expected: Vec<(String, i32)> = by_hits(&data).into_iter().skip(2).collect();
    assert_eq!(facet.values.len(), 3);
    for (value, (name, count)) in facet.values.iter().zip(&expected) {
        assert_eq!(value.range.as_deref(), Some(name.as_str()));
        assert_eq!(value.count, *count);
    }
    assert_eq!(facet.remaining_terms_count, 0);
    assert!(facet.remaining_terms.is_empty());
    assert_eq!(facet.remaining_hits, 0);
    Ok(())
}

// Port of FacetPagingTest.ts "canPerformFacetedPagingSearchWithNoPageSizeWithMaxResults_HitsDesc"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn facet_paging_with_page_size() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let data = cameras();
    camera_setup(&store, &data).await?;

    let facet = camera_facets(
        &store,
        FacetOptions::new()
            .with_start(2)
            .with_page_size(2)
            .with_term_sort_mode(FacetTermSortMode::CountDesc)
            .with_include_remaining_terms(true),
    )
    .await?;

    let hits = by_hits(&data);
    let expected: Vec<&(String, i32)> = hits.iter().skip(2).take(2).collect();
    assert_eq!(facet.values.len(), 2);
    for (value, (name, count)) in facet.values.iter().zip(expected) {
        assert_eq!(value.range.as_deref(), Some(name.as_str()));
        assert_eq!(value.count, *count);
    }
    assert_eq!(facet.remaining_terms_count, 1);
    assert_eq!(facet.remaining_terms.len(), 1);
    assert_eq!(facet.remaining_hits, hits.last().unwrap().1);
    Ok(())
}

/// A facet setup with a range facet built from range builders: stored with the values
/// written out, as C# stores a `RangeFacet<T>`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn facet_setup_with_ranges() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    orders(&store, three_orders()).await?;

    let mut session = store.open_session()?;
    let total = RangeBuilder::for_path("Total");
    session
        .store(
            FacetSetup::new("facets/Orders")
                .with_facet(Facet::new("Currency").with_display_name("Currencies"))
                .with_range_facet(
                    RangeFacet::from_ranges([
                        total.clone().is_less_than(100),
                        total.clone().is_greater_than_or_equal_to(100),
                    ])?
                    .with_display_name("Totals"),
                ),
        )
        .await?;
    session.save_changes().await?;

    let result = session
        .query_index::<Order>("Orders/All")
        .aggregate_using("facets/Orders")
        .await?;
    assert_eq!(value(&result["Currencies"], "eur").count, 2);
    let totals = &result["Totals"];
    assert_eq!(value(totals, "Total < 100").count, 2);
    assert_eq!(value(totals, "Total >= 100").count, 1);

    let mut session = store.open_session()?;
    let setup = session
        .load::<FacetSetup>("facets/Orders")
        .await?
        .expect("facets/Orders");
    assert_eq!(
        setup.read().range_facets[0].ranges,
        ["Total < 100", "Total >= 100"]
    );
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Employee {
    #[serde(default)]
    id: Option<String>,
    first_name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct CompanyOrder {
    #[serde(default)]
    id: Option<String>,
    employee: String,
    company: String,
}

// Port of RavenDB_14600.ts "canIncludeFacetResult"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn facet_results_register_includes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.store_with_id(
        Employee {
            id: None,
            first_name: "Test".into(),
        },
        "employees/1",
    )?;
    session.store_with_id(
        CompanyOrder {
            id: None,
            employee: "employees/1".into(),
            company: "companies/1-A".into(),
        },
        "orders/1",
    )?;
    session.save_changes().await?;
    store
        .maintenance()
        .send(PutIndexesOperation::new([IndexDefinition::builder(
            "MyIndex",
        )
        .map("from o in docs.CompanyOrders select new { o.Employee, o.Company }")
        .build()?]))
        .await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let facets = session
        .query_index::<CompanyOrder>("MyIndex")
        .include("Employee")
        .where_equals("Company", "companies/1-A")
        .aggregate_by(|f| f.by_field("Employee"))
        .await?;
    let values = &facets["Employee"].values;
    assert!(!values.is_empty());
    for value in values {
        let employee = session
            .load::<Employee>(value.range.clone().unwrap())
            .await?
            .expect("the included employee");
        assert!(session.advanced().change_vector_for(&employee)?.is_some());
    }
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

/// The Node.js test's `UsersByName` (a JavaScript index there).
async fn users_by_name(store: &DocumentStore) -> Result<()> {
    store
        .maintenance()
        .send(PutIndexesOperation::new([IndexDefinition::builder(
            "UsersByName",
        )
        .map("from u in docs.Users select new { u.Name, u.LastName }")
        .suggestion("Name")
        .build()?]))
        .await?;
    Ok(())
}

// Port of RavenDB_12902.ts "afterAggregationQueryExecutedShouldBeExecutedOnlyOnce" and
// "canGetValidStatisticsInAggregationQuery"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn aggregation_runs_callbacks_once() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    users_by_name(&store).await?;

    let mut session = store.open_session()?;
    let mut stats = QueryStatistics::default();
    let mut counter = 0;
    let results = session
        .query_index::<crate::common::User>("UsersByName")
        .statistics(&mut stats)
        .after_query_executed(|_| counter += 1)
        .where_equals("LastName", "Doe")
        .aggregate_by(|f| f.by_field("Name").sum_on("Count"))
        .await?;
    assert_eq!(results.len(), 1);
    assert!(results["Name"].values.is_empty());
    assert_eq!(counter, 1);
    assert_eq!(stats.index_name.as_deref(), Some("UsersByName"));
    Ok(())
}

/// A raw facet query (`RawDocumentQuery::execute_aggregation`) and the index-does-not-exist
/// error.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn raw_aggregation_and_missing_index() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    orders(&store, three_orders()).await?;

    let mut session = store.open_session()?;
    let result = session
        .raw_query::<Order>("from index 'Orders/All' select facet(Currency, sum(Total))")
        .execute_aggregation()
        .await?;
    assert_eq!(value(&result["Currency"], "eur").sum, Some(3336.0));

    let error = session
        .query_index::<Order>("Missing/Index")
        .aggregate_by(|f| f.by_field("Currency"))
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::IndexDoesNotExist { .. }),
        "unexpected error {error:?}"
    );
    Ok(())
}
