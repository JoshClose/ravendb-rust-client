//! Query tags (RavenDB 7.2): ported from the Node.js client's `WithTagTest.ts` (MIT).

use crate::common::{TestResult, database};
use ravendb_client::documents::commands::QueryCommand;
use ravendb_client::documents::queries::IndexQuery;
use ravendb_client::http::{RavenCommand, ServerNode};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Order {
    #[serde(default)]
    id: Option<String>,
    name: String,
}

async fn store_order(store: &DocumentStore) -> Result<()> {
    let mut session = store.open_session()?;
    session.store_with_id(
        Order {
            id: None,
            name: "order".to_owned(),
        },
        "orders/1",
    )?;
    session.save_changes().await
}

fn query_url(index_query: IndexQuery) -> String {
    QueryCommand::new(index_query, Duration::from_secs(30))
        .unwrap()
        .create_request(&ServerNode::new("http://localhost:8080", "db"))
        .unwrap()
        .url
}

// Port of WithTagTest.ts "withTag_setsTagOnIndexQuery", "withTag_withNoTag_tagIsUndefined" and
// "withTag_isChainable"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn with_tag_sets_the_tag_of_the_index_query() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_order(&store).await?;
    let mut session = store.open_session()?;
    let query = session
        .query_collection::<Value>("Orders")
        .with_tag("my-tag");
    assert_eq!(query.index_query()?.tag.as_deref(), Some("my-tag"));
    drop(query);
    let query = session.query_collection::<Value>("Orders");
    assert_eq!(query.index_query()?.tag, None);
    drop(query);
    let results = session
        .query_collection::<Value>("Orders")
        .with_tag("chained")
        .where_equals("Name", "order")
        .await?;
    assert_eq!(results.len(), 1);
    Ok(())
}

// Port of WithTagTest.ts "withTag_emptyOrWhitespace_throws"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_blank_tag_fails_the_query() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    for tag in ["", "   "] {
        let error = session
            .query_collection::<Value>("Orders")
            .with_tag(tag)
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Query tag cannot be null or whitespace"),
            "{error}"
        );
    }
    Ok(())
}

// Port of WithTagTest.ts "withTag_onCustomization_reachesQueryUrl": the tag is set through the
// query customization of a session's `beforeQuery` handler.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_customization_tag_reaches_the_query_url() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_order(&store).await?;
    let mut session = store.open_session()?;
    let _registration = session.advanced().on_before_query(|event| {
        event.query_customization().with_tag("customization-tag");
    });
    let seen: Arc<Mutex<Option<IndexQuery>>> = Arc::default();
    let sink = seen.clone();
    let results = session
        .query_collection::<Value>("Orders")
        .before_query_executed(move |query| *sink.lock().unwrap() = Some(query.clone()))
        .await?;
    assert_eq!(results.len(), 1);
    let index_query = seen.lock().unwrap().take().expect("the query ran");
    assert_eq!(index_query.tag.as_deref(), Some("customization-tag"));
    assert!(query_url(index_query).contains("&tag=customization-tag"));
    Ok(())
}

// The same through `customize` on the query itself, and for a streamed query, which the
// server gets with the handler's tag too (the Node.js client has no test of it).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_customization_tag_reaches_customized_and_streamed_queries() -> TestResult {
    use futures_util::TryStreamExt;

    let db = database().await?;
    let store = db.store()?;
    store_order(&store).await?;
    let mut session = store.open_session()?;
    let seen: Arc<Mutex<Option<IndexQuery>>> = Arc::default();
    let sink = seen.clone();
    let results = session
        .query_collection::<Value>("Orders")
        .customize(|c| {
            c.with_tag("customize-tag");
        })
        .before_query_executed(move |query| *sink.lock().unwrap() = Some(query.clone()))
        .await?;
    assert_eq!(results.len(), 1);
    let index_query = seen.lock().unwrap().take().expect("the query ran");
    assert_eq!(index_query.tag.as_deref(), Some("customize-tag"));

    // The request executor's event shows the URL of the stream request.
    let urls: Arc<Mutex<Vec<String>>> = Arc::default();
    let kept = urls.clone();
    let _requests = store
        .request_executor(None)?
        .on_before_request(move |args| kept.lock().unwrap().push(args.request.url.clone()));
    let _registration = session.advanced().on_before_query(|event| {
        event.query_customization().with_tag("stream tag");
    });
    let streamed: Vec<_> = session
        .advanced()
        .stream_query::<Order>(IndexQuery::new("from Orders"))
        .await?
        .try_collect()
        .await?;
    assert_eq!(streamed.len(), 1);
    let stream_urls: Vec<String> = urls
        .lock()
        .unwrap()
        .iter()
        .filter(|url| url.contains("/streams/queries"))
        .cloned()
        .collect();
    assert_eq!(stream_urls.len(), 1, "{stream_urls:?}");
    assert!(
        stream_urls[0].contains("tag=stream%20tag"),
        "{stream_urls:?}"
    );
    Ok(())
}

// Port of WithTagTest.ts "withTag_isEncodedInQueryUrl" and "withTag_isKeptOnProjection"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn the_tag_is_encoded_and_kept_on_projections() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let index_query = session
        .query_collection::<Value>("Orders")
        .with_tag("tag with space")
        .index_query()?;
    assert!(query_url(index_query).contains("&tag=tag%20with%20space"));
    let index_query = session
        .query_collection::<Value>("Orders")
        .with_tag("projection-tag")
        .select_fields::<Value>(["Name"])
        .index_query()?;
    assert_eq!(index_query.tag.as_deref(), Some("projection-tag"));
    Ok(())
}

// Port of WithTagTest.ts "withTag_reachesLazyQueryRequests" (the request itself is checked by
// a unit test of LazyQueryOperation)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_tagged_lazy_query_runs() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_order(&store).await?;
    let mut session = store.open_session()?;
    let lazy = session
        .query_collection::<Value>("Orders")
        .with_tag("lazy-query-tag")
        .lazily();
    assert_eq!(lazy.value(&mut session).await?.len(), 1);
    let raw = session
        .raw_query::<Value>("from Orders")
        .with_tag("raw-tag")
        .await?;
    assert_eq!(raw.len(), 1);
    Ok(())
}
