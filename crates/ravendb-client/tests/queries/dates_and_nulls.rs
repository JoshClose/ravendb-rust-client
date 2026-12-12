//! Server-side `now()` / `today()` and nulls ordering (RavenDB 7.2): ported from the Node.js
//! client's `RavenQueryDateMethodsTest.ts` and `RavenDB_26091.ts` (MIT), run against the
//! server as well.

use crate::common::{TestResult, database};
use chrono::{Duration as TimeDelta, Utc};
use ravendb_client::documents::session::{MethodCall, NullsOrdering, OrderingType};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Order {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    priority: Option<i64>,
}

fn order(name: &str, expires_at: Option<TimeDelta>, priority: Option<i64>) -> Order {
    Order {
        id: None,
        name: name.to_owned(),
        expires_at: expires_at.map(|delta| {
            (Utc::now() + delta)
                .format("%Y-%m-%dT%H:%M:%S.0000000Z")
                .to_string()
        }),
        priority,
    }
}

async fn store_orders(store: &DocumentStore, orders: Vec<Order>) -> Result<()> {
    let mut session = store.open_session()?;
    for order in orders {
        session.store(order).await?;
    }
    session.save_changes().await
}

fn names(results: &[Doc<Order>]) -> Vec<String> {
    results.iter().map(|o| o.read().name.clone()).collect()
}

// Port of RavenQueryDateMethodsTest.ts (the RQL checks), and the queries run
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn now_and_today_are_evaluated_by_the_server() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_orders(
        &store,
        vec![
            order("expired", Some(TimeDelta::days(-3)), None),
            order("this week", Some(TimeDelta::days(3)), None),
            order("next year", Some(TimeDelta::days(400)), None),
        ],
    )
    .await?;
    let mut session = store.open_session()?;

    let query = session
        .query::<Order>()
        .where_greater_than_method("ExpiresAt", MethodCall::now());
    let index_query = query.index_query()?;
    assert!(
        index_query.query.contains("ExpiresAt > now()"),
        "{}",
        index_query.query
    );
    assert_eq!(index_query.query_parameters, Some(vec![]));
    let results = query.wait_for_non_stale_results(None).await?;
    let mut current = names(&results);
    current.sort_unstable();
    assert_eq!(current, ["next year", "this week"]);

    let query = session
        .query::<Order>()
        .where_less_than_method("ExpiresAt", MethodCall::now_with_offset("+30d"));
    let index_query = query.index_query()?;
    assert!(
        index_query.query.contains("ExpiresAt < now($p0)"),
        "{}",
        index_query.query
    );
    assert_eq!(
        index_query.query_parameters,
        Some(vec![("p0".to_owned(), json!("+30d"))])
    );
    let results = query.await?;
    let mut within_a_month = names(&results);
    within_a_month.sort_unstable();
    assert_eq!(within_a_month, ["expired", "this week"]);

    let query = session
        .query::<Order>()
        .where_greater_than_or_equal_method("ExpiresAt", MethodCall::today());
    assert!(query.index_query()?.query.contains("ExpiresAt >= today()"));
    assert_eq!(query.await?.len(), 2);

    let results = session
        .query::<Order>()
        .where_less_than_method("ExpiresAt", MethodCall::today())
        .await?;
    assert_eq!(names(&results), ["expired"]);

    // The builder writes them in filter too, as C# does, but the 7.2.11 server rejects
    // today() and now() in filter expressions.
    let query = session.query::<Order>().filter(|f| {
        f.less_than_method("ExpiresAt", MethodCall::today());
    });
    assert!(
        query
            .index_query()?
            .query
            .ends_with("filter ExpiresAt < today()")
    );
    Ok(())
}

// Port of RavenDB_26091.ts (the RQL checks; the fixture tests check every overload), and the
// orderings run
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn nulls_first_and_last_order_documents_without_the_field() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_orders(
        &store,
        vec![
            order("low", None, Some(1)),
            order("none", None, None),
            order("high", None, Some(5)),
        ],
    )
    .await?;
    let mut session = store.open_session()?;

    let query = session
        .query::<Order>()
        .order_by_with("Priority", OrderingType::Long)
        .nulls(NullsOrdering::First);
    assert!(
        query
            .index_query()?
            .query
            .ends_with("order by Priority as long nulls first")
    );
    let results = query.wait_for_non_stale_results(None).await?;
    assert_eq!(names(&results), ["none", "low", "high"]);

    let query = session
        .query::<Order>()
        .order_by_descending_with("Priority", OrderingType::Long)
        .nulls(NullsOrdering::Last);
    assert!(
        query
            .index_query()?
            .query
            .ends_with("order by Priority as long desc nulls last")
    );
    let results = query.await?;
    assert_eq!(names(&results), ["high", "low", "none"]);

    let query = session
        .query::<Value>()
        .order_by("Priority")
        .nulls(NullsOrdering::Default);
    assert!(query.index_query()?.query.ends_with("order by Priority"));
    Ok(())
}
