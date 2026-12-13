//! Streaming documents and query results through the session, against a live server.
//!
//! Ported from the MIT reference clients' tests:
//! - Java `test/core/streaming/DocumentStreamingTest.java`, Node.js
//!   `test/Ported/Core/Streaming/DocumentStreaming.ts` and Python
//!   `jvm_migrated_tests/client_tests/streaming_tests/test_document_streaming.py`;
//! - Java `test/core/streaming/QueryStreamingTest.java`, Node.js
//!   `test/Ported/Core/Streaming/QueryStreaming.ts` and Python `test_query_streaming.py`;
//! - Java `test/client/LoadIntoStreamTest.java` and Node.js `test/Ported/LoadIntoStreamTest.ts`;
//! - Java `test/issues/RavenDB_14109Test.java` (statistics before the first result),
//!   `RavenDB_14272Test.java` (streaming a projection) and `RavenDB_16321Test.java`
//!   (streaming from a missing index).
//!
//! - Node.js `test/Ported/TimeSeries/TimeSeriesStreamingTest.ts` (time-series queries,
//!   whole and entry by entry; streaming one time series is in `session/time_series.rs`).
//!
//! Most tests stream an `IndexQuery` or RQL through the session; the "query builder" section
//! streams `DocumentQuery` and `RawDocumentQuery` (C#'s `Advanced.StreamAsync(query)`).

use futures_util::{StreamExt, TryStreamExt};
use ravendb_client::documents::commands::StreamResult;
use ravendb_client::documents::commands::batches::{
    CommandData, SingleNodeBatchCommand, TimeSeriesBatchCommandData,
};
use ravendb_client::documents::indexes::{
    FieldIndexing, FieldStorage, IndexCreationTask, IndexDefinition, IndexState, SearchEngineType,
};
use ravendb_client::documents::operations::GetStatisticsOperation;
use ravendb_client::documents::operations::indexes::GetIndexErrorsOperation;
use ravendb_client::documents::operations::time_series::AppendOperation;
use ravendb_client::documents::queries::IndexQuery;
use ravendb_client::documents::queries::time_series::TimeSeriesRawResult;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

// The driver throttles database creation and retries it when a fresh server answers 408.
use ravendb_test_driver::database;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "camelCase")]
struct User {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    last_name: Option<String>,
}

impl User {
    fn named(i: usize) -> Self {
        User {
            id: None,
            name: Some(format!("jon{i}")),
            last_name: Some(format!("snow{i}")),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "camelCase")]
struct Company {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "camelCase")]
struct Employee {
    #[serde(default)]
    id: Option<String>,
    first_name: String,
}

/// The reference clients' `Users_ByName`.
struct UsersByName;

impl IndexCreationTask for UsersByName {
    fn index_name(&self) -> String {
        "Users/ByName".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from u in docs.Users select new { u.name, lastName = u.lastName.Boost(10) }")
            .index("name", FieldIndexing::Search)
            .suggestion("name")
            .store("name", FieldStorage::Yes)
            .build()
    }

    // Corax doesn't support boosting in the index; the reference tests run on Lucene.
    fn search_engine_type(&self) -> Option<SearchEngineType> {
        Some(SearchEngineType::Lucene)
    }
}

/// A map-reduce index, whose results have no id.
struct UsersCountByLastName;

impl IndexCreationTask for UsersCountByLastName {
    fn index_name(&self) -> String {
        "Users/CountByLastName".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from u in docs.Users select new { u.lastName, count = 1 }")
            .reduce(
                "from r in results group r by r.lastName into g select new { lastName = g.Key, count = g.Sum(x => x.count) }",
            )
            .build()
    }

    fn is_map_reduce(&self) -> bool {
        true
    }
}

async fn store_users(store: &DocumentStore, count: usize) -> Result<()> {
    let mut session = store.open_session()?;
    for i in 0..count {
        session.store(User::named(i)).await?;
    }
    session.save_changes().await
}

/// Port of the reference test drivers' `waitForIndexing`.
async fn wait_for_indexing(store: &DocumentStore) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let statistics = store
            .maintenance()
            .send(GetStatisticsOperation::new())
            .await?;
        let indexes: Vec<_> = statistics
            .indexes
            .iter()
            .filter(|i| i.state != IndexState::Disabled)
            .collect();
        if let Some(errored) = indexes.iter().find(|i| i.state == IndexState::Error) {
            let errors = store
                .maintenance()
                .send(GetIndexErrorsOperation::for_indexes([errored
                    .name
                    .as_str()]))
                .await?;
            panic!("index {} is in the error state: {errors:?}", errored.name);
        }
        if indexes.iter().all(|i| !i.is_stale) {
            return Ok(());
        }
        assert!(Instant::now() < deadline, "indexes still stale after 60s");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Node's `assertStreamResultEntry`.
fn assert_stream_result_entry(entry: &StreamResult<User>) {
    assert!(entry.change_vector.is_some());
    let id = entry.id.as_deref().expect("an id");
    assert_eq!(entry.metadata["@id"], id);
    assert!(entry.metadata.contains_key("@last-modified"));
    assert_eq!(entry.metadata["@collection"], "Users");
    // The identity field is filled from the metadata.
    assert_eq!(entry.document.id.as_deref(), Some(id));
    assert!(entry.document.name.is_some());
    assert!(entry.document.last_name.is_some());
}

// Java DocumentStreamingTest.canStreamDocumentsStartingWith, Node "can stream documents
// starting with", Python test_can_stream_documents_starting_with.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_documents_starting_with() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, 200).await?;

    let mut session = store.open_session()?;
    let mut stream = session
        .advanced()
        .stream_starts_with::<User>("users/")
        .await?;
    assert!(stream.statistics().is_none());
    let mut count = 0;
    while let Some(entry) = stream.try_next().await? {
        assert_stream_result_entry(&entry);
        count += 1;
    }
    assert_eq!(count, 200);
    // Document streams don't count as session requests, and nothing is tracked.
    assert_eq!(session.advanced().number_of_requests(), 0);
    assert!(!session.advanced().is_loaded("users/1-A"));

    // The stream doesn't borrow the session: it can be used while a stream is read.
    let mut stream = session
        .advanced()
        .stream_starts_with::<User>("users/")
        .page_size(10)
        .await?;
    let first = stream.try_next().await?.expect("a result");
    let loaded = session
        .load::<User>(first.id.as_deref().expect("an id"))
        .await?;
    assert!(loaded.is_some());
    assert_eq!(stream.try_collect::<Vec<_>>().await?.len(), 9);
    store.close().await;
    Ok(())
}

// Java DocumentStreamingTest.streamWithoutIterationDoesntLeakConnection, Node "can stream
// without iteration does not leak connection".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn stream_without_iteration_does_not_leak_connection() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, 200).await?;
    for _ in 0..5 {
        let mut session = store.open_session()?;
        let stream = session
            .advanced()
            .stream_starts_with::<User>("users/")
            .await?;
        drop(stream);
    }
    // The connections went back to the pool: a normal request still works.
    let mut session = store.open_session()?;
    assert!(session.load::<User>("users/1-A").await?.is_some());
    store.close().await;
    Ok(())
}

// Node's "[TODO] can stream starting with prefix using opts": matches, start, page size and
// start after, as for load_starting_with.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_starting_with_options() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        for i in 1..=12 {
            session.store_with_id(User::named(i), format!("users/{i:02}"))?;
        }
        session.store_with_id(Company::default(), "companies/1")?;
        session.save_changes().await?;
    }
    let ids = |results: Vec<StreamResult<User>>| -> Vec<String> {
        results.into_iter().filter_map(|r| r.id).collect()
    };
    let mut session = store.open_session()?;

    let all = session
        .advanced()
        .stream_starts_with::<User>("users/")
        .await?;
    assert_eq!(all.try_collect::<Vec<_>>().await?.len(), 12);

    let matching = session
        .advanced()
        .stream_starts_with::<User>("users/")
        .matches("1*")
        .await?
        .try_collect()
        .await?;
    assert_eq!(ids(matching), ["users/10", "users/11", "users/12"]);

    let page = session
        .advanced()
        .stream_starts_with::<User>("users/")
        .start(2)
        .page_size(3)
        .await?
        .try_collect()
        .await?;
    assert_eq!(ids(page), ["users/03", "users/04", "users/05"]);

    let after = session
        .advanced()
        .stream_starts_with::<User>("users/")
        .start_after("users/10")
        .await?
        .try_collect()
        .await?;
    assert_eq!(ids(after), ["users/11", "users/12"]);

    // An empty prefix streams every document.
    let everything = session
        .advanced()
        .stream_starts_with::<Value>("")
        .await?
        .try_collect::<Vec<_>>()
        .await?;
    assert_eq!(everything.len(), 13);
    store.close().await;
    Ok(())
}

// Java QueryStreamingTest.canStreamQueryResults, Node "can stream query results", Python
// test_can_stream_query_results.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_query_results() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    UsersByName.execute(&store).await?;
    store_users(&store, 200).await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let stream = session
        .advanced()
        .stream_query::<User>(IndexQuery::new("from index 'Users/ByName'"))
        .index_name("Users/ByName")
        .await?;
    let results: Vec<_> = stream.try_collect().await?;
    assert_eq!(results.len(), 200);
    results.iter().for_each(assert_stream_result_entry);
    // Query streams count as a session request.
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

// RavenDB 7.2 sends a query's tag in the query string; the port's own check that the server
// takes it.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_a_tagged_query() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, 3).await?;
    let mut session = store.open_session()?;
    let mut query = IndexQuery::new("from Users");
    query.tag = Some("nightly export/users".to_owned());
    let stream = session.advanced().stream_query::<User>(query).await?;
    let results: Vec<_> = stream.try_collect().await?;
    assert_eq!(results.len(), 3);
    store.close().await;
    Ok(())
}

// Java QueryStreamingTest.canStreamQueryResultsWithQueryStatistics, Node "can stream query
// results with query statistics", Python test_can_stream_query_results_with_query_statistics.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_query_results_with_query_statistics() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    UsersByName.execute(&store).await?;
    store_users(&store, 100).await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let mut stream = session
        .advanced()
        .stream_query::<User>(IndexQuery::new("from index 'Users/ByName'"))
        .await?;
    let mut count = 0;
    while let Some(entry) = stream.try_next().await? {
        assert_stream_result_entry(&entry);
        count += 1;
    }
    assert_eq!(count, 100);
    let statistics = stream.statistics().expect("query statistics");
    assert_eq!(statistics.index_name.as_deref(), Some("Users/ByName"));
    assert!(!statistics.is_stale);
    assert_eq!(statistics.total_results, 100);
    assert_eq!(
        statistics.index_timestamp.date_naive(),
        chrono::Utc::now().date_naive()
    );
    store.close().await;
    Ok(())
}

// Java QueryStreamingTest.canStreamRawQueryResults and
// canStreamRawQueryResultsWithQueryStatistics, Node "can stream raw query results" and "can
// stream raw query results with query statistics", Python test_can_stream_raw_query_results*.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_raw_query_results_with_query_statistics() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    UsersByName.execute(&store).await?;
    store_users(&store, 200).await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let stream = session
        .advanced()
        .stream_raw_query::<User>("from index 'Users/ByName' where startsWith(name, $prefix)")
        .add_parameter("prefix", "jon1")
        .await?;
    let statistics = stream.statistics().cloned().expect("query statistics");
    let results: Vec<_> = stream.try_collect().await?;
    // jon1, jon10..jon19, jon100..jon199
    assert_eq!(results.len(), 111);
    results.iter().for_each(assert_stream_result_entry);
    assert_eq!(statistics.index_name.as_deref(), Some("Users/ByName"));
    assert_eq!(statistics.total_results, 111);
    store.close().await;
    Ok(())
}

// Java RavenDB_14109Test.queryStatsShouldBeFilledBeforeCallingMoveNext: a collection query.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn query_statistics_are_filled_before_the_first_result() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store(Company::default()).await?;
        session.store(Company::default()).await?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let mut stream = session
        .advanced()
        .stream_query::<Company>(IndexQuery::new("from Companies"))
        .await?;
    let total = stream.statistics().expect("query statistics").total_results;
    assert_eq!(total, 2);
    let mut count = 0;
    while stream.try_next().await?.is_some() {
        count += 1;
    }
    assert_eq!(count, total);
    store.close().await;
    Ok(())
}

// Java QueryStreamingTest.canStreamRawQueryIntoStream and canStreamQueryIntoStream, Node
// "can stream raw query into stream".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_query_into_stream() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    UsersByName.execute(&store).await?;
    store_users(&store, 10).await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let mut output: Vec<u8> = Vec::new();
    session
        .advanced()
        .stream_into(IndexQuery::new("from index 'Users/ByName'"), &mut output)
        .index_name("Users/ByName")
        .await?;
    let result: Value = serde_json::from_slice(&output)?;
    assert!(result.is_object());
    assert_eq!(result["IndexName"], "Users/ByName");
    let results = result["Results"].as_array().expect("Results");
    assert_eq!(results.len(), 10);
    assert!(results[0]["name"].is_string());

    // Into a file, through tokio's AsyncWrite.
    let path = std::env::temp_dir().join(format!("phase6b-stream-{}.json", db.name()));
    let mut file = tokio::fs::File::create(&path).await?;
    session
        .advanced()
        .stream_into(IndexQuery::new("from Users"), &mut file)
        .await?;
    drop(file);
    let written: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    std::fs::remove_file(&path)?;
    assert_eq!(written["Results"].as_array().map(Vec::len), Some(10));
    assert_eq!(session.advanced().number_of_requests(), 2);
    store.close().await;
    Ok(())
}

// --- the query builder ------------------------------------------------------------------------

// Java QueryStreamingTest.canStreamQueryResults and canStreamQueryResultsWithQueryStatistics,
// which stream `session.query(User.class, Users_ByName.class)`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_document_query_results() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    UsersByName.execute(&store).await?;
    store_users(&store, 100).await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let stream = session.query_index::<User>("Users/ByName").stream().await?;
    let statistics = stream.statistics().cloned().expect("query statistics");
    let results: Vec<_> = stream.try_collect().await?;
    assert_eq!(results.len(), 100);
    results.iter().for_each(assert_stream_result_entry);
    assert_eq!(statistics.index_name.as_deref(), Some("Users/ByName"));
    assert_eq!(statistics.total_results, 100);
    assert_eq!(session.advanced().number_of_requests(), 1);

    // A collection query with a condition, and a raw query with a parameter.
    let filtered: Vec<_> = session
        .query::<User>()
        .where_starts_with("name", "jon1")
        .stream()
        .await?
        .try_collect()
        .await?;
    // jon1, jon10..jon19
    assert_eq!(filtered.len(), 11);
    let raw: Vec<_> = session
        .raw_query::<User>("from index 'Users/ByName' where startsWith(name, $prefix)")
        .add_parameter("prefix", "jon2")
        .stream()
        .await?
        .try_collect()
        .await?;
    assert_eq!(raw.len(), 11);
    assert_eq!(session.advanced().number_of_requests(), 3);
    store.close().await;
    Ok(())
}

// Node IDocumentQueryCustomizationMethodsTest "afterStreamExecuted is raised for every
// streamed result".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn after_stream_executed_runs_for_every_streamed_result() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, 3).await?;

    let mut session = store.open_session()?;
    let raw_results = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen = Arc::clone(&raw_results);
    let names: Vec<Option<String>> = session
        .query::<User>()
        .after_stream_executed(move |result| seen.lock().unwrap().push(result.clone()))
        .stream()
        .await?
        .map_ok(|result| result.document.name)
        .try_collect()
        .await?;
    assert_eq!(names.len(), 3);
    let raw_results = std::mem::take(&mut *raw_results.lock().unwrap());
    assert_eq!(raw_results.len(), 3);
    let mut raw_names: Vec<_> = raw_results
        .iter()
        .map(|result| result["name"].as_str().map(str::to_owned))
        .collect();
    raw_names.sort();
    let mut names = names;
    names.sort();
    assert_eq!(raw_names, names);
    assert!(
        raw_results
            .iter()
            .all(|result| result["@metadata"].is_object())
    );

    // On a raw query, and through customize; an awaited query doesn't run it.
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    let streamed: Vec<_> = session
        .raw_query::<User>("from Users")
        .after_stream_executed(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .stream()
        .await?
        .try_collect()
        .await?;
    assert_eq!(streamed.len(), 3);
    assert_eq!(count.load(Ordering::SeqCst), 3);
    let counter = Arc::clone(&count);
    let users = session
        .query::<User>()
        .customize(|c| {
            c.after_stream_executed(move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
            });
        })
        .await?;
    assert_eq!(users.len(), 3);
    assert_eq!(count.load(Ordering::SeqCst), 3);
    store.close().await;
    Ok(())
}

// Java QueryStreamingTest.canStreamQueryIntoStream, through the query builder.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_a_document_query_into_a_stream() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    UsersByName.execute(&store).await?;
    store_users(&store, 10).await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let mut output: Vec<u8> = Vec::new();
    session
        .query_index::<User>("Users/ByName")
        .stream_into(&mut output)
        .await?;
    let result: Value = serde_json::from_slice(&output)?;
    assert_eq!(result["IndexName"], "Users/ByName");
    assert_eq!(result["Results"].as_array().map(Vec::len), Some(10));

    let mut output: Vec<u8> = Vec::new();
    session
        .raw_query::<User>("from Users where name = $name")
        .add_parameter("name", "jon3")
        .stream_into(&mut output)
        .await?;
    let result: Value = serde_json::from_slice(&output)?;
    assert_eq!(result["Results"].as_array().map(Vec::len), Some(1));
    assert_eq!(session.advanced().number_of_requests(), 2);
    store.close().await;
    Ok(())
}

// Java RavenDB_14272Test.streaming_query_projection and streaming_document_query_projection.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_a_document_query_projection() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let user_defs: HashMap<String, TalkUserDef> = [
        ("test1".to_owned(), TalkUserDef::default()),
        ("test2".to_owned(), TalkUserDef::default()),
    ]
    .into();
    {
        let mut session = store.open_session()?;
        session
            .store(UserTalk {
                id: None,
                user_defs: user_defs.clone(),
                name: "Grisha".into(),
            })
            .await?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let results: Vec<_> = session
        .query::<UserTalk>()
        .select_fields::<TalkUserIds>(["userDefs"])
        .stream()
        .await?
        .try_collect()
        .await?;
    assert_eq!(results.len(), 1);
    let keys: BTreeSet<_> = results[0].document.user_defs.keys().cloned().collect();
    assert_eq!(keys, user_defs.keys().cloned().collect());

    // A single projected field of a scalar type is the field's value.
    let names: Vec<String> = session
        .query::<UserTalk>()
        .select_fields::<String>(["name"])
        .stream()
        .await?
        .map_ok(|result| result.document)
        .try_collect()
        .await?;
    assert_eq!(names, ["Grisha"]);
    store.close().await;
    Ok(())
}

// Java RavenDB_16321Test.streamingOnIndexThatDoesNotExistShouldThrow, through the query
// builder: the index name comes from the query.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn streaming_a_document_query_on_a_missing_index_fails() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let error = session
        .query_index::<Employee>("Does_Not_Exist")
        .where_equals("firstName", "Robert")
        .stream()
        .await
        .unwrap_err();
    assert!(
        matches!(&error, Error::IndexDoesNotExist { message, .. } if message.contains("Does_Not_Exist")),
        "{error:?}"
    );
    // Streams don't wait for non-stale results.
    let error = session
        .query::<Employee>()
        .wait_for_non_stale_results(None)
        .stream()
        .await
        .unwrap_err();
    assert!(matches!(error, Error::NotSupported { .. }), "{error:?}");
    store.close().await;
    Ok(())
}

/// A user with an age, for the time-series query of TimeSeriesStreamingTest.ts.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "camelCase")]
#[ravendb(collection = "Users")]
struct AgedUser {
    #[serde(default)]
    id: Option<String>,
    name: String,
    age: i32,
}

// Node TimeSeriesStreamingTest.canQueryTimeSeriesUsingDocumentQuery.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_a_time_series_query() -> TestResult {
    use chrono::{Duration as Span, Months, TimeZone, Utc};
    use ravendb_client::documents::queries::time_series::TimeSeriesAggregationResult;
    use ravendb_client::serde::format_date_time;

    let db = database().await?;
    let store = db.store()?;
    let baseline = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let month_later = |t: chrono::DateTime<Utc>| t + Months::new(1);
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            AgedUser {
                id: None,
                name: "Oren".into(),
                age: 35,
            },
            "users/ayende",
        )?;
        let mut tsf = session.time_series_for("users/ayende", "Heartrate")?;
        let at = |minutes| baseline + Span::minutes(minutes);
        tsf.append_with_tag(at(61), [59.0], "watches/fitbit")?;
        tsf.append_with_tag(at(62), [79.0], "watches/apple")?;
        tsf.append_with_tag(at(63), [69.0], "watches/fitbit")?;
        tsf.append_with_tag(month_later(at(61)), [159.0], "watches/apple")?;
        tsf.append_with_tag(month_later(at(62)), [179.0], "watches/apple")?;
        tsf.append_with_tag(month_later(at(63)), [169.0], "watches/fitbit")?;
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    let docs: Vec<_> = session
        .query::<AgedUser>()
        .where_greater_than("age", 21)
        .select_time_series::<TimeSeriesAggregationResult>(
            "from Heartrate between $start and $end \
             where Tag = 'watches/fitbit' \
             group by '1 month' \
             select min(), max(), avg()",
        )
        // Dates go in .NET's round-trip format (ADR-0006), which time-series ranges require.
        .add_parameter("start", format_date_time(&baseline))
        .add_parameter("end", format_date_time(&(baseline + Months::new(3))))
        .stream()
        .await?
        .try_collect()
        .await?;
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].id.as_deref(), Some("users/ayende"));
    let results = &docs[0].document.results;
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].max.as_deref(), Some(&[69.0][..]));
    assert_eq!(results[0].min.as_deref(), Some(&[59.0][..]));
    assert_eq!(results[0].average.as_deref(), Some(&[64.0][..]));
    assert_eq!(results[1].max.as_deref(), Some(&[169.0][..]));
    assert_eq!(results[1].min.as_deref(), Some(&[169.0][..]));
    assert_eq!(results[1].average.as_deref(), Some(&[169.0][..]));
    store.close().await;
    Ok(())
}

// Java RavenDB_16321Test.streamingOnIndexThatDoesNotExistShouldThrow.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn streaming_on_an_index_that_does_not_exist_fails() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let error = session
        .advanced()
        .stream_query::<Employee>(IndexQuery::new(
            "from index 'Does_Not_Exist' where firstName = 'Robert'",
        ))
        .index_name("Does_Not_Exist")
        .await
        .unwrap_err();
    assert!(
        matches!(&error, Error::IndexDoesNotExist { message, .. } if message.contains("Does_Not_Exist")),
        "{error:?}"
    );
    let error = session
        .advanced()
        .stream_raw_query::<Employee>("from index 'Does_Not_Exist'")
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::IndexDoesNotExist { .. }),
        "{error:?}"
    );
    let mut output = Vec::new();
    let error = session
        .advanced()
        .stream_into(IndexQuery::new("from index 'Does_Not_Exist'"), &mut output)
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::IndexDoesNotExist { .. }),
        "{error:?}"
    );
    assert!(output.is_empty());
    store.close().await;
    Ok(())
}

// An invalid query fails with the server's error before any result (a parse error the
// client has no type for, so a generic server error, as C#'s RavenException).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn an_invalid_query_fails_the_stream() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let error = session
        .advanced()
        .stream_raw_query::<User>("from Users where")
        .await
        .unwrap_err();
    assert!(
        matches!(&error, Error::Server { status, message, .. } if status.as_u16() == 500 && message.contains("Unable to parse")),
        "{error:?}"
    );
    // Streams never wait for indexing.
    let error = session
        .advanced()
        .stream_query::<User>(IndexQuery::new("from Users").wait_for_non_stale_results(None))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::NotSupported { .. }), "{error:?}");
    store.close().await;
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "camelCase")]
struct UserTalk {
    #[serde(default)]
    id: Option<String>,
    user_defs: HashMap<String, TalkUserDef>,
    name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TalkUserDef {
    a: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "camelCase")]
#[ravendb(no_identity)]
struct TalkUserIds {
    user_defs: HashMap<String, TalkUserDef>,
}

// Java RavenDB_14272Test.streaming_query_projection and streaming_document_query_projection,
// with the projection written in RQL.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_a_projection() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let user_defs: HashMap<String, TalkUserDef> = [
        ("test1".to_owned(), TalkUserDef::default()),
        ("test2".to_owned(), TalkUserDef::default()),
    ]
    .into();
    {
        let mut session = store.open_session()?;
        session
            .store(UserTalk {
                id: None,
                user_defs: user_defs.clone(),
                name: "Grisha".into(),
            })
            .await?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let mut stream = session
        .advanced()
        .stream_raw_query::<TalkUserIds>("from UserTalks select userDefs")
        .await?;
    let mut count = 0;
    while let Some(result) = stream.try_next().await? {
        assert_eq!(result.metadata["@projection"], true);
        let keys: BTreeSet<_> = result.document.user_defs.keys().cloned().collect();
        assert_eq!(keys, user_defs.keys().cloned().collect());
        count += 1;
    }
    assert_eq!(count, 1);

    // A JavaScript projection, streamed as dynamic documents.
    let names: Vec<Value> = session
        .advanced()
        .stream_raw_query::<Value>("from UserTalks as u select { Upper: u.name.toUpperCase() }")
        .await?
        .map_ok(|result| result.document)
        .try_collect()
        .await?;
    assert_eq!(names.len(), 1);
    assert_eq!(names[0]["Upper"], "GRISHA");
    store.close().await;
    Ok(())
}

// Map-reduce results have no id or change vector.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_map_reduce_results() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    UsersCountByLastName.execute(&store).await?;
    {
        let mut session = store.open_session()?;
        for (i, last_name) in ["snow", "stark", "snow"].into_iter().enumerate() {
            session
                .store(User {
                    id: None,
                    name: Some(format!("jon{i}")),
                    last_name: Some(last_name.into()),
                })
                .await?;
        }
        session.save_changes().await?;
    }
    wait_for_indexing(&store).await?;
    let mut session = store.open_session()?;
    let results: Vec<StreamResult<Value>> = session
        .advanced()
        .stream_raw_query::<Value>("from index 'Users/CountByLastName' order by lastName")
        .await?
        .try_collect()
        .await?;
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .all(|r| r.id.is_none() && r.change_vector.is_none())
    );
    assert_eq!(results[0].document["lastName"], "snow");
    assert_eq!(results[0].document["count"], 2);
    store.close().await;
    Ok(())
}

// Node "can stream query results with time series", with the time series selected in RQL.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_query_results_with_time_series() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(&store, 20).await?;
    let now = chrono::Utc::now();
    let commands: Vec<Box<dyn CommandData>> = (1..=20)
        .map(|i| -> Box<dyn CommandData> {
            Box::new(
                TimeSeriesBatchCommandData::new(
                    format!("users/{i}-A"),
                    "Heartrate",
                    vec![AppendOperation::new(now, vec![f64::from(i)])],
                    Vec::new(),
                )
                .expect("a time series command"),
            )
        })
        .collect();
    let mut batch = SingleNodeBatchCommand::new(store.conventions(), commands);
    store
        .request_executor(None)?
        .execute(&mut batch, None)
        .await?;

    let mut session = store.open_session()?;
    let results: Vec<StreamResult<Value>> = session
        .advanced()
        .stream_raw_query::<Value>("from Users select timeseries(from Heartrate) as heartrate")
        .await?
        .try_collect()
        .await?;
    assert_eq!(results.len(), 20);
    for result in &results {
        let entries = result.document["heartrate"]
            .as_array()
            .unwrap_or_else(|| panic!("entries in {result:?}"));
        assert_eq!(entries.len(), 1);
    }

    // The same through the query builder: one raw result per user.
    let results: Vec<_> = session
        .query::<User>()
        .select_time_series::<TimeSeriesRawResult>("from Heartrate")
        .stream()
        .await?
        .try_collect()
        .await?;
    assert_eq!(results.len(), 20);
    for result in &results {
        assert!(
            result
                .id
                .as_deref()
                .is_some_and(|id| id.starts_with("users/"))
        );
        assert_eq!(result.document.count, 1);
        assert_eq!(result.document.results.len(), 1);
    }
    store.close().await;
    Ok(())
}

// Many results are read as they arrive; the conversion events run for each one.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_a_large_result_set() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    const COUNT: usize = 10_000;
    {
        let mut session = store.open_session()?;
        for i in 0..COUNT {
            session.store_with_id(User::named(i), format!("users/{i:05}"))?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let converted = Arc::new(AtomicUsize::new(0));
    let counter = converted.clone();
    let _registration = session
        .advanced()
        .on_after_conversion_to_entity(move |event| {
            if event.entity::<User>().is_some() {
                counter.fetch_add(1, Ordering::Relaxed);
            }
        });
    let mut stream = session
        .advanced()
        .stream_starts_with::<User>("users/")
        .await?;
    let mut previous: Option<String> = None;
    let mut count = 0;
    while let Some(result) = stream.next().await {
        let id = result?.id.expect("an id");
        assert!(
            previous.as_deref() < Some(id.as_str()),
            "results come in id order"
        );
        previous = Some(id);
        count += 1;
    }
    assert_eq!(count, COUNT);
    assert_eq!(converted.load(Ordering::Relaxed), COUNT);

    // The same through a collection query.
    let stream = session
        .advanced()
        .stream_raw_query::<User>("from Users")
        .await?;
    assert_eq!(
        stream.statistics().map(|s| s.total_results),
        Some(i32::try_from(COUNT)?)
    );
    assert_eq!(stream.try_collect::<Vec<_>>().await?.len(), COUNT);
    store.close().await;
    Ok(())
}

async fn insert_employees(store: &DocumentStore) -> Result<()> {
    let mut session = store.open_session()?;
    for name in [
        "Aviv", "Iftah", "Tal", "Maxim", "Karmel", "Grisha", "Michael",
    ] {
        session
            .store(Employee {
                id: None,
                first_name: name.into(),
            })
            .await?;
    }
    session.save_changes().await
}

fn first_names(output: &[u8]) -> BTreeSet<String> {
    let json: Value = serde_json::from_slice(output).expect("JSON");
    json["Results"]
        .as_array()
        .expect("Results")
        .iter()
        .map(|r| r["firstName"].as_str().expect("a name").to_owned())
        .collect()
}

// Java LoadIntoStreamTest.canLoadByIdsIntoStream, Node "can load by ids into stream".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_load_by_ids_into_stream() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    insert_employees(&store).await?;

    let mut session = store.open_session()?;
    let mut output = Vec::new();
    session
        .advanced()
        .load_into_stream(
            ["employees/1-A", "employees/4-A", "employees/7-A"],
            &mut output,
        )
        .await?;
    assert_eq!(
        first_names(&output),
        ["Aviv", "Maxim", "Michael"].map(str::to_owned).into()
    );
    // Nothing is tracked, and it counts as a request.
    assert!(!session.advanced().is_loaded("employees/1-A"));
    assert_eq!(session.advanced().number_of_requests(), 1);
    store.close().await;
    Ok(())
}

// Java LoadIntoStreamTest.canLoadStartingWithIntoStream, Node "can load starting with into
// stream".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_load_starting_with_into_stream() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    insert_employees(&store).await?;

    let mut session = store.open_session()?;
    let mut output = Vec::new();
    session
        .advanced()
        .load_starting_with_into_stream("employees/", &mut output)
        .await?;
    assert_eq!(
        first_names(&output),
        [
            "Aviv", "Iftah", "Tal", "Maxim", "Karmel", "Grisha", "Michael"
        ]
        .map(str::to_owned)
        .into()
    );

    let mut page = Vec::new();
    session
        .advanced()
        .load_starting_with_into_stream("employees/", &mut page)
        .start(1)
        .page_size(2)
        .await?;
    let json: Value = serde_json::from_slice(&page)?;
    assert_eq!(json["Results"].as_array().map(Vec::len), Some(2));
    store.close().await;
    Ok(())
}

// --- time-series queries, entry by entry -----------------------------------------------------

/// Node's `HeartRateMeasure` (`test/Ported/TimeSeries/TimeSeriesTypedSession.ts`).
#[derive(Debug, Clone, Default, PartialEq, ravendb_client::TimeSeriesValues)]
struct HeartRateMeasure {
    #[time_series_value(0)]
    heart_rate: f64,
}

/// Node's `storeTypedHeartRates`: ten entries a minute apart in each document's
/// `HeartRateMeasures`, with the values `i * (index of the document + 1)`.
async fn store_typed_heart_rates(store: &DocumentStore, ids: &[&str]) -> TestResult {
    use chrono::{Duration as Span, TimeZone, Utc};
    let baseline = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let mut session = store.open_session()?;
    for (factor, id) in (1_i32..).zip(ids) {
        session.store_with_id(
            AgedUser {
                id: None,
                name: (*id).to_owned(),
                age: 30,
            },
            *id,
        )?;
        let mut ts = session.typed_time_series_for::<HeartRateMeasure>(*id, None)?;
        for i in 0..10_i32 {
            ts.append_with_tag(
                baseline + Span::minutes(i64::from(i)),
                &HeartRateMeasure {
                    heart_rate: f64::from(i * factor),
                },
                "stream",
            )?;
        }
    }
    session.save_changes().await?;
    Ok(())
}

// Node TimeSeriesStreamingTest.canStreamRawQuery, read entry by entry (C#'s
// `TimeSeriesStreamResult<T>.Result.StreamAsync`) and whole.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_a_time_series_query_entry_by_entry() -> TestResult {
    use ravendb_client::documents::queries::time_series::{
        TimeSeriesAggregationResult, TypedTimeSeriesAggregationResult,
    };

    let db = database().await?;
    let store = db.store()?;
    store_typed_heart_rates(&store, &["karmel", "karmel2"]).await?;
    let query = "from HeartRateMeasures group by '5 min' select last()";
    let factor = |id: Option<&str>| match id {
        Some("karmel") => Ok(1.0),
        Some("karmel2") => Ok(2.0),
        other => Err(format!("unexpected document {other:?}")),
    };

    // Entry by entry, typed.
    let mut session = store.open_session()?;
    let mut results = session
        .query::<AgedUser>()
        .select_time_series::<TypedTimeSeriesAggregationResult<HeartRateMeasure>>(query)
        .stream_time_series()
        .await?;
    let statistics = results.statistics().ok_or("no statistics")?;
    assert_eq!(statistics.total_results, 2);
    assert_eq!(statistics.index_name.as_deref(), Some("collection/Users"));
    let mut documents = 0;
    while let Some(mut result) = results.try_next().await? {
        let factor = factor(result.id.as_deref())?;
        assert!(result.change_vector.is_some());
        assert_eq!(result.metadata["@id"], result.id.clone().unwrap());
        let mut ranges = 0_i32;
        while let Some(range) = result.entries.try_next().await? {
            assert_eq!(range.last()?.heart_rate, f64::from(ranges * 5 + 4) * factor);
            // `max()` wasn't selected.
            assert!(range.max().is_err());
            ranges += 1;
        }
        assert_eq!(ranges, 2);
        documents += 1;
    }
    assert_eq!(documents, 2);
    drop(results);
    assert_eq!(session.advanced().number_of_requests(), 1);

    // Entry by entry, untyped.
    let mut results = session
        .query::<AgedUser>()
        .select_time_series::<TimeSeriesAggregationResult>(query)
        .stream_time_series()
        .await?;
    while let Some(result) = results.try_next().await? {
        let factor = factor(result.id.as_deref())?;
        let ranges: Vec<_> = result.entries.try_collect().await?;
        let last: Vec<_> = ranges.iter().map(|range| range.last.clone()).collect();
        assert_eq!(last, [Some(vec![4.0 * factor]), Some(vec![9.0 * factor])]);
        assert_eq!(ranges[0].to, ranges[1].from);
    }

    // Each result whole (Node's test), typed.
    let docs: Vec<_> = session
        .query::<AgedUser>()
        .select_time_series::<TypedTimeSeriesAggregationResult<HeartRateMeasure>>(query)
        .stream()
        .await?
        .try_collect()
        .await?;
    assert_eq!(docs.len(), 2);
    for doc in &docs {
        let factor = factor(doc.id.as_deref())?;
        assert_eq!(doc.document.results.len(), 2);
        for (i, range) in (0_i32..).zip(&doc.document.results) {
            assert_eq!(range.last()?.heart_rate, f64::from(i * 5 + 4) * factor);
        }
    }
    store.close().await;
    Ok(())
}

// Node TimeSeriesStreamingTest.canStreamTyped and canStreamRawQuery as a raw time-series
// query (C#'s `StreamAsync(IAsyncRawDocumentQuery<TimeSeriesRawResult<T>>)`); skipping
// entries and the failures are the port's own.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stream_the_entries_of_a_raw_time_series_query() -> TestResult {
    use ravendb_client::documents::operations::time_series::TimeSeriesEntry;
    use ravendb_client::documents::queries::time_series::TypedTimeSeriesRawResult;

    let db = database().await?;
    let store = db.store()?;
    store_typed_heart_rates(&store, &["karmel", "karmel2", "karmel3"]).await?;

    // A raw query, typed entries.
    let mut session = store.open_session()?;
    let mut results = session
        .raw_query::<AgedUser>(
            "from Users as u where id() in ($ids) \
             select timeseries(from u.HeartRateMeasures where Value > $min)",
        )
        .add_parameter("ids", ["karmel", "karmel2"])
        .add_parameter("min", 4)
        .as_projection::<TypedTimeSeriesRawResult<HeartRateMeasure>>()
        .stream_time_series()
        .await?;
    let mut read = HashMap::new();
    while let Some(mut result) = results.try_next().await? {
        let mut rates = Vec::new();
        while let Some(entry) = result.entries.try_next().await? {
            assert_eq!(entry.tag.as_deref(), Some("stream"));
            assert_eq!(entry.values, [entry.value.heart_rate]);
            rates.push(entry.value.heart_rate);
        }
        read.insert(result.id.ok_or("no id")?, rates);
    }
    assert_eq!(read.len(), 2);
    assert_eq!(read["karmel"], [5.0, 6.0, 7.0, 8.0, 9.0]);
    assert_eq!(read["karmel2"], [6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0]);
    drop(results);

    // The document query, plain entries. Asking for the next result skips the entries
    // that weren't read, which then can't be read anymore.
    let mut results = session
        .query::<AgedUser>()
        .select_time_series::<TimeSeriesRawResult>("from HeartRateMeasures")
        .stream_time_series()
        .await?;
    let mut first = results.try_next().await?.ok_or("no result")?;
    let entry: TimeSeriesEntry = first.entries.try_next().await?.ok_or("no entry")?;
    assert_eq!(entry.values, [0.0]);
    let mut second = results.try_next().await?.ok_or("no result")?;
    assert_ne!(first.id, second.id);
    let error = first.entries.try_next().await.unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    assert!(first.entries.try_next().await?.is_none());
    let mut count = 0;
    while second.entries.try_next().await?.is_some() {
        count += 1;
    }
    assert_eq!(count, 10);
    // The third result isn't read at all: dropping the stream gives the connection back.
    drop(results);

    // A document without the time series is a result without entries.
    {
        let mut other = store.open_session()?;
        other.store_with_id(
            AgedUser {
                id: None,
                name: "none".into(),
                age: 99,
            },
            "nobody",
        )?;
        other.save_changes().await?;
    }
    let mut results = session
        .query::<AgedUser>()
        .where_equals("age", 99)
        .select_time_series::<TimeSeriesRawResult>("from HeartRateMeasures")
        .stream_time_series()
        .await?;
    let mut result = results.try_next().await?.ok_or("no result")?;
    assert_eq!(result.id.as_deref(), Some("nobody"));
    assert!(result.entries.try_next().await?.is_none());
    assert!(results.try_next().await?.is_none());
    drop(results);

    // A query that selects no time series isn't one to stream entry by entry.
    let mut results = session
        .raw_query::<AgedUser>("from Users")
        .as_projection::<TimeSeriesRawResult>()
        .stream_time_series()
        .await?;
    let error = results.try_next().await.unwrap_err();
    assert!(matches!(error, Error::InvalidData { .. }), "{error:?}");
    assert!(
        error
            .to_string()
            .contains("not the result of a time-series query"),
        "{error}"
    );
    assert!(results.try_next().await?.is_none());
    drop(results);

    // A query that fails does so before any result.
    let error = session
        .query::<AgedUser>()
        .select_time_series::<TimeSeriesRawResult>("from HeartRateMeasures where")
        .stream_time_series()
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidQuery { .. }), "{error:?}");
    store.close().await;
    Ok(())
}

/// Time series too long for one chunk of the response: the entries arrive while the
/// response is read, in order and complete, from a query and from the session's handle.
/// The port's own.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn long_time_series_stream_entry_by_entry() -> TestResult {
    use chrono::{Duration as Span, TimeZone, Utc};

    let db = database().await?;
    let store = db.store()?;
    let baseline = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let count = 30_000_i32;
    let ids = ["users/1", "users/2", "users/3"];
    let mut bulk_insert = store.bulk_insert()?;
    for id in ids {
        bulk_insert
            .store_with_id(
                &AgedUser {
                    id: None,
                    name: id.to_owned(),
                    age: 30,
                },
                id,
            )
            .await?;
        let mut series = bulk_insert.typed_time_series_for::<HeartRateMeasure>(id, None)?;
        for i in 0..count {
            let value = HeartRateMeasure {
                heart_rate: f64::from(i),
            };
            series
                .append_with_tag(
                    baseline + Span::seconds(i64::from(i)),
                    &value,
                    "watches/fitbit",
                )
                .await?;
        }
    }
    bulk_insert.finish().await?;

    let mut session = store.open_session()?;
    let mut entries = session
        .typed_time_series_for::<HeartRateMeasure>("users/2", None)?
        .stream()
        .await?;
    let mut next = 0_i32;
    while let Some(entry) = entries.try_next().await? {
        assert_eq!(entry.value.heart_rate, f64::from(next));
        assert_eq!(entry.timestamp, baseline + Span::seconds(i64::from(next)));
        next += 1;
    }
    assert_eq!(next, count);
    drop(entries);

    let mut results = session
        .query::<AgedUser>()
        .select_time_series::<TimeSeriesRawResult>("from HeartRateMeasures")
        .stream_time_series()
        .await?;
    let mut documents = BTreeSet::new();
    while let Some(mut result) = results.try_next().await? {
        let id = result.id.clone().ok_or("no id")?;
        // Read the first document's entries in part, the others' to the end.
        let limit = if documents.is_empty() { 1_000 } else { count };
        let mut next = 0_i32;
        while next < limit {
            let Some(entry) = result.entries.try_next().await? else {
                break;
            };
            assert_eq!(entry.values, [f64::from(next)], "{id}");
            next += 1;
        }
        assert_eq!(next, limit, "{id}");
        documents.insert(id);
    }
    assert_eq!(documents.len(), ids.len());
    store.close().await;
    Ok(())
}
