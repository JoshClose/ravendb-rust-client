//! Query includes of counters, time series, compare exchange values and revisions, built with
//! `IncludeBuilder` and passed to `with_includes`. Ported from the Node.js client's
//! test/Ported/Counters/QueryOnCountersTest.ts, test/Ported/TimeSeries/TimeSeriesIncludes.ts,
//! test/Ported/Issues/RavenDB_14006.ts and test/Ported/Documents/CanQueryAndIncludeRevisions.ts
//! (MIT).

#![cfg_attr(not(feature = "licensed-tests"), allow(unused_imports, dead_code))]

use super::common::*;
use chrono::{DateTime, Duration, TimeZone, Utc};
use ravendb_client::documents::operations::revisions::{
    ConfigureRevisionsOperation, RevisionsCollectionConfiguration, RevisionsConfiguration,
};
use ravendb_client::documents::session::{
    CompareExchangeSessionValue, IncludeBuilder, TransactionMode,
};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Order {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    company: Option<String>,
    #[serde(default)]
    employee: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Company {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    external_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Address {
    city: String,
}

/// A user that remembers change vectors of its own revisions.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "Users")]
struct Versioned {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    first_revision: Option<String>,
    #[serde(default)]
    second_revision: Option<String>,
    #[serde(default)]
    change_vectors: Vec<String>,
}

fn city_of(value: &CompareExchangeSessionValue<Address>) -> String {
    value.read().as_ref().expect("a value").city.clone()
}

/// Stores orders/1-A to orders/3-A (for companies/1-A to companies/3-A, sold by
/// employees/1-A to employees/3-A).
async fn store_orders(store: &DocumentStore) -> TestResult {
    let mut session = store.open_session()?;
    for i in 1..=3 {
        let order = Order {
            company: Some(format!("companies/{i}-A")),
            employee: Some(format!("employees/{i}-A")),
            ..Order::default()
        };
        session.store_with_id(order, format!("orders/{i}-A"))?;
    }
    session.save_changes().await?;
    Ok(())
}

// --- QueryOnCountersTest.ts -------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_query_include_single_counter() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_orders(&store).await?;
    {
        let mut session = store.open_session()?;
        for (i, downloads) in [(1, 100), (2, 200), (3, 300)] {
            session
                .counters_for(format!("orders/{i}-A"))
                .increment("downloads", downloads)?;
        }
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    let query = session
        .query::<Order>()
        .with_includes(IncludeBuilder::new().include_counter("downloads"));
    assert_eq!(
        query.to_string(),
        "from 'Orders' include counters('downloads')"
    );
    let orders = query.await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    for (order, downloads) in orders.iter().zip([100, 200, 300]) {
        let id = order.id().expect("an id");
        assert_eq!(
            session.counters_for(id).get("downloads").await?,
            Some(downloads)
        );
    }
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_query_include_all_counters() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_orders(&store).await?;
    {
        let mut session = store.open_session()?;
        let increments = [
            ("orders/1-A", "Downloads", 100),
            ("orders/2-A", "Downloads", 200),
            ("orders/3-A", "Downloads", 300),
            ("orders/1-A", "Likes", 1000),
            ("orders/2-A", "Likes", 2000),
            ("orders/1-A", "Votes", 10000),
            ("orders/3-A", "Cats", 5),
        ];
        for (id, name, delta) in increments {
            session.counters_for(id).increment(name, delta)?;
        }
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    let query = session
        .query::<Order>()
        .with_includes(IncludeBuilder::new().include_all_counters());
    assert_eq!(query.to_string(), "from 'Orders' include counters()");
    let orders = query.await?;
    assert_eq!(session.advanced().number_of_requests(), 1);

    let counters = session.counters_for("orders/1-A").get_all().await?;
    assert_eq!(counters.len(), 3);
    assert_eq!(counters["Downloads"], Some(100));
    assert_eq!(counters["Likes"], Some(1000));
    assert_eq!(counters["Votes"], Some(10000));
    let counters = session.counters_for("orders/2-A").get_all().await?;
    assert_eq!(counters.len(), 2);
    assert_eq!(counters["Downloads"], Some(200));
    assert_eq!(counters["Likes"], Some(2000));
    let counters = session.counters_for("orders/3-A").get_all().await?;
    assert_eq!(counters.len(), 2);
    assert_eq!(counters["Cats"], Some(5));
    assert_eq!(counters["Downloads"], Some(300));
    assert_eq!(orders.len(), 3);
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_query_include_counter_and_document() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_orders(&store).await?;
    {
        let mut session = store.open_session()?;
        for (i, name) in [(1, "HR"), (2, "HP"), (3, "Google")] {
            let company = Company {
                name: name.to_owned(),
                ..Company::default()
            };
            session.store_with_id(company, format!("companies/{i}-A"))?;
            session
                .counters_for(format!("orders/{i}-A"))
                .increment("downloads", i * 100)?;
        }
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    let query = session.query::<Order>().with_includes(
        IncludeBuilder::new()
            .include_counter("downloads")
            .include_documents("Company"),
    );
    assert_eq!(
        query.to_string(),
        "from 'Orders' include Company,counters('downloads')"
    );
    query.await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    let companies = session
        .load_many::<Company, _, _>(["companies/1-A", "companies/2-A", "companies/3-A"])
        .await?;
    assert_eq!(companies.len(), 3);
    for i in 1..=3 {
        assert_eq!(
            session
                .counters_for(format!("orders/{i}-A"))
                .get("downloads")
                .await?,
            Some(i * 100)
        );
    }
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_query_include_counter_of_related_document() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_orders(&store).await?;
    {
        let mut session = store.open_session()?;
        for (i, name) in [(1, "Aviv"), (2, "Jerry"), (3, "Bob")] {
            session.store_with_id(User::new(name, 0), format!("employees/{i}-A"))?;
            session
                .counters_for(format!("employees/{i}-A"))
                .increment("downloads", i * 100)?;
        }
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    let query = session
        .query::<Order>()
        .with_includes(IncludeBuilder::new().include_counter_at("Employee", "downloads"));
    assert_eq!(
        query.to_string(),
        "from 'Orders' include counters(Employee, 'downloads')"
    );
    query.await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    for i in 1..=3 {
        assert_eq!(
            session
                .counters_for(format!("employees/{i}-A"))
                .get("downloads")
                .await?,
            Some(i * 100)
        );
    }
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

// --- TimeSeriesIncludes.ts --------------------------------------------------------------------

fn today() -> DateTime<Utc> {
    let now = Utc::now();
    Utc.from_utc_datetime(&now.date_naive().and_hms_opt(0, 0, 0).unwrap())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn query_with_include_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base_line = today();
    {
        let mut session = store.open_session()?;
        session.store_with_id(User::new("Oren", 0), "users/ayende")?;
        let mut tsf = session.time_series_for("users/ayende", "Heartrate")?;
        for i in 0..360 {
            tsf.append_with_tag(
                base_line + Duration::seconds(i * 10),
                [67.0],
                "watches/fitbit",
            )?;
        }
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    let users = session
        .query::<User>()
        .with_includes(IncludeBuilder::new().include_time_series("Heartrate"))
        .await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(users[0].read().name, "Oren");

    // Served from the session: no request.
    let values = session
        .time_series_for("users/ayende", "Heartrate")?
        .get()
        .from(base_line)
        .to(base_line + Duration::minutes(30))
        .await?
        .expect("the time series was included");
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(values.len(), 181);
    assert_eq!(values[0].timestamp, base_line);
    assert_eq!(values[0].tag.as_deref(), Some("watches/fitbit"));
    assert_eq!(values[0].values, [67.0]);
    assert_eq!(values[180].timestamp, base_line + Duration::minutes(30));
    Ok(())
}

// --- RavenDB_14006.ts -------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_compare_exchange_value_includes_in_dynamic_queries() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let cluster_wide = || SessionOptions::new().transaction_mode(TransactionMode::ClusterWide);
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let company = Company {
            name: "CF".to_owned(),
            external_id: Some("companies/cf".to_owned()),
            ..Company::default()
        };
        session.store_with_id(company, "companies/1")?;
        let mut cluster = session.advanced().cluster_transaction();
        cluster.create_compare_exchange_value(
            "companies/cf",
            Address {
                city: "Torun".to_owned(),
            },
        )?;
        cluster.create_compare_exchange_value(
            "companies/hr",
            Address {
                city: "Hadera".to_owned(),
            },
        )?;
        session.save_changes().await?;
    }

    let mut session = store.open_session_with(cluster_wide())?;
    let includes = || IncludeBuilder::new().include_compare_exchange_value("ExternalId");
    let mut stats = QueryStatistics::default();
    let companies = session
        .query::<Company>()
        .with_includes(includes())
        .statistics(&mut stats)
        .await?;
    assert_eq!(companies.len(), 1);
    assert!(stats.duration_in_ms > -1);
    let result_etag = stats.result_etag;
    let requests = session.advanced().number_of_requests();

    let value = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Address>("companies/cf")
        .await?
        .expect("included");
    assert_eq!(city_of(&value), "Torun");
    assert_eq!(session.advanced().number_of_requests(), requests);

    // The same query again: served from the HTTP cache.
    let mut stats = QueryStatistics::default();
    let companies = session
        .query::<Company>()
        .with_includes(includes())
        .statistics(&mut stats)
        .await?;
    assert_eq!(companies.len(), 1);
    assert_eq!(stats.duration_in_ms, -1);
    assert_eq!(stats.result_etag, result_etag);

    {
        let mut other = store.open_session_with(cluster_wide())?;
        let value = other
            .advanced()
            .cluster_transaction()
            .get_compare_exchange_value::<Address>("companies/cf")
            .await?
            .expect("exists");
        value.modify(|address| {
            *address = Some(Address {
                city: "Bydgoszcz".to_owned(),
            });
        });
        other.save_changes().await?;
        wait_for_indexing(&store).await?;
    }

    // The value changed, so the query result did too.
    let mut stats = QueryStatistics::default();
    let companies = session
        .query::<Company>()
        .with_includes(includes())
        .statistics(&mut stats)
        .await?;
    assert_eq!(companies.len(), 1);
    assert!(stats.duration_in_ms > -1);
    assert_ne!(stats.result_etag, result_etag);

    // The session keeps the value it tracks...
    let value = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Address>("companies/cf")
        .await?
        .expect("tracked");
    assert_eq!(city_of(&value), "Torun");

    // ...until it is cleared.
    session.advanced().clear();
    let value = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Address>("companies/cf")
        .await?
        .expect("exists");
    assert_eq!(city_of(&value), "Bydgoszcz");
    Ok(())
}

// --- CanQueryAndIncludeRevisions.ts -----------------------------------------------------------

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn query_include_all_query_functionality() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let configuration = RevisionsCollectionConfiguration::new().minimum_revisions_to_keep(5);
    store
        .maintenance()
        .send(ConfigureRevisionsOperation::new(
            RevisionsConfiguration::new().collection("Users", configuration),
        ))
        .await?;

    let id = "users/rhino";
    {
        let mut session = store.open_session()?;
        let user = Versioned {
            name: "Omer".to_owned(),
            ..Versioned::default()
        };
        session.store_with_id(user, id)?;
        session.save_changes().await?;
    }
    let mut change_vectors = Vec::new();
    {
        let mut session = store.open_session()?;
        let change_vector_of = |metadata: &serde_json::Map<String, serde_json::Value>| {
            metadata["@change-vector"]
                .as_str()
                .expect("a change vector")
                .to_owned()
        };
        let metadata = session.advanced().revisions().get_metadata_for(id).await?;
        assert_eq!(metadata.len(), 1);
        let first = change_vector_of(&metadata[0]);
        session.advanced().patch(id, "FirstRevision", &first)?;
        session.save_changes().await?;
        change_vectors.push(first);

        let metadata = session.advanced().revisions().get_metadata_for(id).await?;
        let second = change_vector_of(&metadata[0]);
        change_vectors.push(second.clone());
        session.advanced().patch(id, "SecondRevision", &second)?;
        session.save_changes().await?;

        let metadata = session.advanced().revisions().get_metadata_for(id).await?;
        change_vectors.push(change_vector_of(&metadata[0]));
        session
            .advanced()
            .patch(id, "ChangeVectors", &change_vectors)?;
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    session
        .query::<Versioned>()
        .with_includes(
            IncludeBuilder::new()
                .include_revisions("ChangeVectors")
                .include_revisions("FirstRevision")
                .include_revisions("SecondRevision"),
        )
        .wait_for_non_stale_results(None)
        .await?;
    for change_vector in &change_vectors {
        let revision = session
            .advanced()
            .revisions()
            .get::<Versioned>(change_vector)
            .await?;
        assert!(revision.is_some(), "{change_vector} was included");
    }
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

// --- the Rust API -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn query_includes_in_a_no_tracking_session_fail() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session_with(SessionOptions::new().no_tracking(true))?;
    let error = session
        .query::<Order>()
        .with_includes(IncludeBuilder::new().include_counter("downloads"))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    Ok(())
}
