//! Spatial query tests: ported from the Node.js client's `test/Ported/Spatial` (MIT).

use crate::common::{TestResult, database, wait_for_indexing};
use ravendb_client::documents::conventions::DocumentConventions;
use ravendb_client::documents::indexes::spatial::{SpatialOptions, SpatialRelation, SpatialUnits};
use ravendb_client::documents::indexes::{
    FieldIndexing, IndexCreationTask, IndexDefinition, SearchEngineType,
};
use ravendb_client::documents::operations::indexes::PutIndexesOperation;
use ravendb_client::documents::queries::spatial::DynamicSpatialField;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};

/// `DummyGeoDoc` of `SpatialQueriesTest.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct DummyGeoDoc {
    #[serde(default)]
    id: Option<String>,
    latitude: f64,
    longitude: f64,
}

impl DummyGeoDoc {
    fn new(latitude: f64, longitude: f64) -> Self {
        Self {
            id: None,
            latitude,
            longitude,
        }
    }
}

async fn put_find_by_lat_lng(store: &DocumentStore) -> Result<()> {
    let definition = IndexDefinition::builder("FindByLatLng")
        .map(
            "from doc in docs select new { coordinates = CreateSpatialField(doc.Latitude, doc.Longitude) }",
        )
        .build()?;
    store
        .maintenance()
        .send(PutIndexesOperation::new(vec![definition]))
        .await?;
    Ok(())
}

async fn store_each<T: Document>(store: &DocumentStore, entities: Vec<T>) -> Result<()> {
    let mut session = store.open_session()?;
    for entity in entities {
        session.store(entity).await?;
    }
    session.save_changes().await
}

// Port of SpatialQueriesTest.ts "can successfully do spatial query of nearby locations"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_successfully_do_spatial_query_of_nearby_locations() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_each(
        &store,
        vec![
            // Within 4 miles of each other.
            DummyGeoDoc::new(55.688_050_800_1, 13.571_734_667_3),
            DummyGeoDoc::new(55.682_197_845_6, 13.607_618_396_5),
            DummyGeoDoc::new(55.673_251_569, 13.594_669_760_7),
            // 12 miles from the closest of them.
            DummyGeoDoc::new(55.863_415_729_7, 13.549_773_198_7),
            // New York.
            DummyGeoDoc::new(40.713_757_822_8, -74.012_690_193_6),
        ],
    )
    .await?;
    put_find_by_lat_lng(&store).await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let nearby = session
        .query_index::<DummyGeoDoc>("FindByLatLng")
        .within_radius_of("coordinates", 5.0, 55.683_642_242_6, 13.587_180_835_2)
        .wait_for_non_stale_results(None)
        .await?;
    assert_eq!(nearby.len(), 3);
    Ok(())
}

// Port of SpatialQueriesTest.ts "can successfully query by miles"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_successfully_query_by_miles() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let my_house = DummyGeoDoc::new(44.757_767, -93.355_322);
    // About 7.32 miles (11.79 kilometers) from the house.
    let gym = DummyGeoDoc::new(44.682_861, -93.25);
    store_each(&store, vec![my_house.clone(), gym]).await?;
    put_find_by_lat_lng(&store).await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let within_miles = session
        .query_index::<DummyGeoDoc>("FindByLatLng")
        .within_radius_of_with(
            "coordinates",
            8.0,
            my_house.latitude,
            my_house.longitude,
            Some(SpatialUnits::Miles),
            0.025,
        )
        .wait_for_non_stale_results(None)
        .await?;
    assert_eq!(within_miles.len(), 2);

    let within_kilometers = session
        .query_index::<DummyGeoDoc>("FindByLatLng")
        .spatial("coordinates", |f| {
            f.within_radius(8.0, my_house.latitude, my_house.longitude)
                .units(SpatialUnits::Kilometers)
        })
        .wait_for_non_stale_results(None)
        .await?;
    assert_eq!(within_kilometers.len(), 1);
    Ok(())
}

/// `Event` of `SpatialSearchTest.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Event {
    #[serde(default)]
    id: Option<String>,
    venue: String,
    latitude: f64,
    longitude: f64,
    #[serde(default)]
    capacity: i32,
}

impl Event {
    fn new(venue: &str, latitude: f64, longitude: f64, capacity: i32) -> Self {
        Self {
            id: None,
            venue: venue.to_owned(),
            latitude,
            longitude,
            capacity,
        }
    }
}

/// `SpatialIdx` of `SpatialSearchTest.ts`.
struct SpatialIdx;

impl IndexCreationTask for SpatialIdx {
    fn index_name(&self) -> String {
        "SpatialIdx".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map(
                "from e in docs.Events select new { e.Capacity, e.Venue, coordinates = CreateSpatialField(e.Latitude, e.Longitude) }",
            )
            .index("Venue", FieldIndexing::Search)
            .build()
    }
}

// Port of SpatialSearchTest.ts "can do spatial search with client api 3"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_do_spatial_search_with_client_api_3() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    SpatialIdx.execute(&store).await?;
    let mut session = store.open_session()?;
    let query = session
        .query_index::<Event>("SpatialIdx")
        .spatial("coordinates", |f| f.within_radius(5.0, 38.9103, -77.3942))
        .wait_for_non_stale_results(None);
    let index_query = query.index_query()?;
    assert_eq!(
        index_query.query,
        "from index 'SpatialIdx' where spatial.within(coordinates, spatial.circle($p0, $p1, $p2))"
    );
    let parameters = index_query.query_parameters.unwrap_or_default();
    assert_eq!(
        parameters,
        [
            ("p0".to_owned(), serde_json::json!(5.0)),
            ("p1".to_owned(), serde_json::json!(38.9103)),
            ("p2".to_owned(), serde_json::json!(-77.3942)),
        ]
    );
    Ok(())
}

// Port of SpatialSearchTest.ts "can do spatial search with client api within given capacity"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_do_spatial_search_with_client_api_within_given_capacity() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    SpatialIdx.execute(&store).await?;
    store_each(
        &store,
        vec![
            Event::new("a/1", 38.9579, -77.3572, 5000),
            Event::new("a/2", 38.969, -77.3862, 5000),
            Event::new("b/2", 38.969, -77.3862, 2000),
            Event::new("c/3", 38.951, -77.4107, 1500),
            Event::new("d/1", 37.951, -77.4107, 1500),
        ],
    )
    .await?;
    wait_for_indexing(&store).await?;

    let mut statistics = QueryStatistics::default();
    let mut session = store.open_session()?;
    let events = session
        .query_index::<Event>("SpatialIdx")
        .statistics(&mut statistics)
        .open_subclause()
        .where_greater_than_or_equal("Capacity", 0)
        .and_also()
        .where_less_than_or_equal("Capacity", 2000)
        .close_subclause()
        .within_radius_of("coordinates", 6.0, 38.969_39, -77.386_398)
        .order_by_descending("Venue")
        .await?;
    let venues: Vec<String> = events.iter().map(|e| e.read().venue.clone()).collect();
    assert_eq!(venues, ["c/3", "b/2"]);
    drop(session);
    assert_eq!(statistics.total_results, 2);
    Ok(())
}

// Port of SpatialSearchTest.ts "can do spatial search with client api add order"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_do_spatial_search_with_client_api_add_order() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    SpatialIdx.execute(&store).await?;
    let mut events = Vec::new();
    for venue in ["a/1", "b/1", "c/1"] {
        events.push(Event::new(venue, 38.9579, -77.3572, 0));
    }
    for venue in ["a/2", "b/2", "c/2"] {
        events.push(Event::new(venue, 38.969, -77.3862, 0));
    }
    for venue in ["a/3", "b/3", "c/3"] {
        events.push(Event::new(venue, 38.951, -77.4107, 0));
    }
    events.push(Event::new("d/1", 37.951, -77.4107, 0));
    store_each(&store, events).await?;
    wait_for_indexing(&store).await?;

    let venues = |events: Vec<Doc<Event>>| -> Vec<String> {
        events.iter().map(|e| e.read().venue.clone()).collect()
    };
    let mut session = store.open_session()?;
    let by_distance = session
        .query_index::<Event>("SpatialIdx")
        .within_radius_of("coordinates", 6.0, 38.969_39, -77.386_398)
        .order_by_distance("coordinates", 38.969_39, -77.386_398)
        .order_by("Venue")
        .await?;
    assert_eq!(
        venues(by_distance),
        [
            "a/2", "b/2", "c/2", "a/1", "b/1", "c/1", "a/3", "b/3", "c/3"
        ]
    );

    let by_venue = session
        .query_index::<Event>("SpatialIdx")
        .within_radius_of("coordinates", 6.0, 38.969_39, -77.386_398)
        .order_by("Venue")
        .order_by_distance("coordinates", 38.969_39, -77.386_398)
        .await?;
    assert_eq!(
        venues(by_venue),
        [
            "a/1", "a/2", "a/3", "b/1", "b/2", "b/3", "c/1", "c/2", "c/3"
        ]
    );
    Ok(())
}

/// `Shop` of `SpatialSortingTest.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Shop {
    #[serde(default)]
    id: Option<String>,
    latitude: f64,
    longitude: f64,
}

const FILTERED_LAT: f64 = 44.419_575;
const FILTERED_LNG: f64 = 34.042_618;
const SORTED_LAT: f64 = 44.417_398;
const SORTED_LNG: f64 = 34.042_575;
const FILTERED_RADIUS: f64 = 100.0;

// shops/1: 0.36 km, shops/2: 0.26 km, shops/3: 0.15 km from the sorted point.
const SORTED_EXPECTED_ORDER: [&str; 3] = ["shops/3-A", "shops/2-A", "shops/1-A"];
// shops/1: 0.12 km, shops/2: 0.03 km, shops/3: 0.11 km from the filtered point.
const FILTERED_EXPECTED_ORDER: [&str; 3] = ["shops/2-A", "shops/3-A", "shops/1-A"];

/// `createData` of `SpatialSortingTest.ts`.
async fn create_shops(store: &DocumentStore) -> Result<()> {
    let by_lat_lng = IndexDefinition::builder("eventsByLatLng")
        .map(
            "from e in docs.Shops select new { e.Venue, coordinates = CreateSpatialField(e.Latitude, e.Longitude) }",
        )
        .index("Tag", FieldIndexing::Exact)
        .build()?;
    let special_field = IndexDefinition::builder("eventsByLatLngWSpecialField")
        .map(
            "from e in docs.Shops select new { e.Venue, mySpacialField = CreateSpatialField(e.Latitude, e.Longitude) }",
        )
        .index("Tag", FieldIndexing::Exact)
        .build()?;
    store
        .maintenance()
        .send(PutIndexesOperation::new(vec![by_lat_lng, special_field]))
        .await?;
    let shops = [
        (44.420_678, 34.042_490),
        (44.419_712, 34.042_232),
        (44.418_686, 34.043_219),
    ];
    store_each(
        store,
        shops
            .iter()
            .map(|&(latitude, longitude)| Shop {
                id: None,
                latitude,
                longitude,
            })
            .collect(),
    )
    .await?;
    wait_for_indexing(store).await
}

fn ids(shops: &[Doc<Shop>]) -> Vec<String> {
    shops
        .iter()
        .map(|s| s.read().id.clone().unwrap_or_default())
        .collect()
}

// Port of SpatialSortingTest.ts "canFilterByLocationAndSortByDistanceFromDifferentPointWDocQuery"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_filter_by_location_and_sort_by_distance_from_different_point() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    create_shops(&store).await?;
    let mut session = store.open_session()?;
    let shape = format!("Circle({FILTERED_LNG} {FILTERED_LAT} d={FILTERED_RADIUS})");
    let shops = session
        .query_index::<Shop>("eventsByLatLng")
        .spatial("coordinates", |f| f.within(shape))
        .order_by_distance("coordinates", SORTED_LAT, SORTED_LNG)
        .await?;
    assert_eq!(ids(&shops), SORTED_EXPECTED_ORDER);
    Ok(())
}

// Port of SpatialSortingTest.ts "canSortByDistanceWOFilteringWDocQuery" and
// "canSortByDistanceWOFilteringWDocQueryBySpecifiedField"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_sort_by_distance_without_filtering() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    create_shops(&store).await?;
    let mut session = store.open_session()?;
    let shops = session
        .query_index::<Shop>("eventsByLatLng")
        .order_by_distance("coordinates", SORTED_LAT, SORTED_LNG)
        .await?;
    assert_eq!(ids(&shops), SORTED_EXPECTED_ORDER);
    let shops = session
        .query_index::<Shop>("eventsByLatLngWSpecialField")
        .order_by_distance("mySpacialField", SORTED_LAT, SORTED_LNG)
        .await?;
    assert_eq!(ids(&shops), SORTED_EXPECTED_ORDER);
    Ok(())
}

// Port of SpatialSortingTest.ts "canSortByDistanceWOFiltering" and
// "canSortByDistanceWOFilteringBySpecifiedField"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_sort_by_distance_descending_without_filtering() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    create_shops(&store).await?;
    let mut session = store.open_session()?;
    for (index, field) in [
        ("eventsByLatLng", "coordinates"),
        ("eventsByLatLngWSpecialField", "mySpacialField"),
    ] {
        let shops = session
            .query_index::<Shop>(index)
            .order_by_distance(field, FILTERED_LAT, FILTERED_LNG)
            .await?;
        assert_eq!(ids(&shops), FILTERED_EXPECTED_ORDER);
        let shops = session
            .query_index::<Shop>(index)
            .order_by_distance_descending(field, FILTERED_LAT, FILTERED_LNG)
            .await?;
        let mut reversed = ids(&shops);
        reversed.reverse();
        assert_eq!(reversed, FILTERED_EXPECTED_ORDER);
    }
    // The same through WKT points (`POINT(lng lat)`).
    let point = format!("POINT({FILTERED_LNG} {FILTERED_LAT})");
    let shops = session
        .query_index::<Shop>("eventsByLatLng")
        .order_by_distance_wkt("coordinates", &point)
        .await?;
    assert_eq!(ids(&shops), FILTERED_EXPECTED_ORDER);
    let shops = session
        .query_index::<Shop>("eventsByLatLng")
        .order_by_distance_descending_wkt("coordinates", &point)
        .await?;
    let mut reversed = ids(&shops);
    reversed.reverse();
    assert_eq!(reversed, FILTERED_EXPECTED_ORDER);
    Ok(())
}

/// `Item` of `RavenDB_9676.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Item {
    #[serde(default)]
    id: Option<String>,
    name: String,
    latitude: f64,
    longitude: f64,
}

// Port of RavenDB_9676.ts "can order by distance on dynamic spatial field"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_order_by_distance_on_dynamic_spatial_field() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_each(
        &store,
        vec![
            Item {
                id: None,
                name: "Item1".into(),
                latitude: 10.0,
                longitude: 10.0,
            },
            Item {
                id: None,
                name: "Item2".into(),
                latitude: 11.0,
                longitude: 11.0,
            },
        ],
    )
    .await?;

    let location = || DynamicSpatialField::point("Latitude", "Longitude");
    let names = |items: Vec<Doc<Item>>| -> Vec<String> {
        items.iter().map(|i| i.read().name.clone()).collect()
    };
    let mut session = store.open_session()?;
    let items = session
        .query::<Item>()
        .wait_for_non_stale_results(None)
        .spatial_dynamic(location(), |f| f.within_radius(1000.0, 10.0, 10.0))
        .order_by_distance_dynamic(location(), 10.0, 10.0)
        .await?;
    assert_eq!(names(items), ["Item1", "Item2"]);

    let items = session
        .query::<Item>()
        .wait_for_non_stale_results(None)
        .spatial_dynamic(location(), |f| f.within_radius(1000.0, 10.0, 10.0))
        .order_by_distance_descending_dynamic(location(), 10.0, 10.0)
        .await?;
    assert_eq!(names(items), ["Item2", "Item1"]);
    Ok(())
}

/// `GeoDocument` of `SimonBartlettTest.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
struct GeoDocument {
    #[serde(rename = "Id", default)]
    id: Option<String>,
    #[serde(rename = "WKT")]
    wkt: String,
}

/// `GeoIndex` of `SimonBartlettTest.ts`.
struct GeoIndex;

impl IndexCreationTask for GeoIndex {
    fn index_name(&self) -> String {
        "GeoIndex".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        // The default strategy is the geohash prefix tree the Node.js test sets. Corax
        // indexes only points, so the index asks for Lucene.
        IndexDefinition::builder(self.index_name())
            .map("from doc in docs.GeoDocuments select new { WKT = CreateSpatialField(doc.WKT) }")
            .spatial("WKT", SpatialOptions::new())
            .search_engine_type(SearchEngineType::Lucene)
            .build()
    }
}

async fn geo_count(store: &DocumentStore, wkt: &str, shape: &str) -> Result<(i32, i32)> {
    GeoIndex.execute(store).await?;
    store_each(
        store,
        vec![GeoDocument {
            id: None,
            wkt: wkt.to_owned(),
        }],
    )
    .await?;
    wait_for_indexing(store).await?;
    let mut session = store.open_session()?;
    let through_criteria = session
        .query_index::<GeoDocument>("GeoIndex")
        .spatial("WKT", |f| {
            f.relates_to_shape(shape, SpatialRelation::Intersects)
        })
        .wait_for_non_stale_results(None)
        .count()
        .await?;
    let through_relates_to_shape = session
        .query_index::<GeoDocument>("GeoIndex")
        .relates_to_shape("WKT", shape, SpatialRelation::Intersects)
        .wait_for_non_stale_results(None)
        .count()
        .await?;
    Ok((through_criteria, through_relates_to_shape))
}

// Port of SimonBartlettTest.ts "lineStringsShouldIntersect"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn line_strings_should_intersect() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let counts = geo_count(
        &store,
        "LINESTRING (0 0, 1 1, 2 1)",
        "LINESTRING (1 0, 1 1, 1 2)",
    )
    .await?;
    assert_eq!(counts, (1, 1));
    Ok(())
}

// Port of SimonBartlettTest.ts "circlesShouldNotIntersect"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn circles_should_not_intersect() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    // 110 km is about 1 degree: the circles are a degree apart.
    let counts = geo_count(
        &store,
        "CIRCLE(0.000000 0.000000 d=110)",
        "CIRCLE(0.000000 3.000000 d=110)",
    )
    .await?;
    assert_eq!(counts, (0, 0));
    Ok(())
}
