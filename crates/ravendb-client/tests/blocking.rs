//! The blocking facade (`ravendb_client::blocking`) against a live server: a representative
//! subset of the async integration tests, run through the synchronous API from plain
//! `#[test]` functions (no Tokio runtime on the test thread).
//!
//! The scenarios are ported from the MIT reference clients, as their async counterparts are
//! (each test names its source): Node.js `test/Ported/CrudTest.ts`, `LoadTest.ts`,
//! `ExistsTest.ts`, `Includes.ts`, `QueryTest.ts`, `Faceted/AggregationTest.ts`,
//! `Suggestions/SuggestionsTest.ts`, `Lazy/LazyTest.ts`,
//! `Attachments/AttachmentsSessionTest.ts`, `Counters/SessionCountersTest.ts`,
//! `TimeSeries/TimeSeriesSessionTest.ts`, `RevisionsTest.ts`,
//! `Cluster/ClusterTransactionTest.ts`, `Core/Streaming/DocumentStreaming.ts`,
//! `Core/Streaming/QueryStreaming.ts`, `LoadIntoStreamTest.ts`,
//! `BulkInsert/BulkInsertsTest.ts`, `Server/Documents/Notifications/ChangesTest.ts` and
//! `Subscriptions/SubscriptionsBasicTest.ts`.
//!
//! The test database comes from the async test driver, created on a short-lived runtime.

#![cfg_attr(not(feature = "licensed-tests"), allow(unused_imports, dead_code))]

use ravendb_client::blocking::DocumentStoreBuilder;
use ravendb_client::blocking::documents::indexes::IndexCreation;
use ravendb_client::blocking::prelude::*;
use ravendb_client::documents::changes::DocumentChangeTypes;
use ravendb_client::documents::indexes::{IndexDefinition, IndexState, SearchEngineType};
use ravendb_client::documents::operations::attachments::AttachmentRequest;
use ravendb_client::documents::operations::indexes::PutIndexesOperation;
use ravendb_client::documents::operations::revisions::{
    ConfigureRevisionsOperation, RevisionsCollectionConfiguration, RevisionsConfiguration,
};
use ravendb_client::documents::operations::{
    GetStatisticsOperation, OperationResult, PatchByQueryOperation,
};
use ravendb_client::documents::queries::{IndexQuery, QueryOperationOptions};
use ravendb_client::documents::session::TransactionMode;
use ravendb_client::documents::subscriptions::{
    SubscriptionCreationOptions, SubscriptionWorkerOptions,
};
use ravendb_client::server_wide::operations::GetDatabaseNamesOperation;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::sync::mpsc;
use std::time::{Duration, Instant};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// How long a test waits for a change or a batch.
const WAIT: Duration = Duration::from_secs(15);

/// At most this many test databases are created at once: a freshly started server times out
/// (`408`) on many simultaneous database creations.
static CREATING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// A test database and a blocking store for it. Dropped in field order: the store closes,
/// then the database is deleted.
struct Fixture {
    store: DocumentStore,
    _db: ravendb_test_driver::TestDatabase,
}

/// A fresh database (created a few at a time, retried when the server times out) and a
/// blocking store with the driver's settings.
fn fixture() -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
    let setup = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let db = setup.block_on(async {
        let _permit = CREATING.acquire().await;
        let mut attempts = 0;
        loop {
            match ravendb_test_driver::database().await {
                Err(ravendb_test_driver::Error::Server { status: 408, .. }) if attempts < 3 => {
                    attempts += 1;
                }
                result => return result,
            }
        }
    })?;
    let store = DocumentStoreBuilder::from(db.store_builder()?).initialize()?;
    Ok(Fixture { store, _db: db })
}

/// Port of the Node.js test driver's `waitForIndexing`.
fn wait_for_indexing(store: &DocumentStore) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let statistics = store.maintenance().send(GetStatisticsOperation::new())?;
        let indexes: Vec<_> = statistics
            .indexes
            .iter()
            .filter(|i| i.state != IndexState::Disabled)
            .collect();
        assert!(
            indexes.iter().all(|i| i.state != IndexState::Error),
            "an index errored"
        );
        if indexes.iter().all(|i| !i.is_stale) {
            return Ok(());
        }
        assert!(Instant::now() < deadline, "indexes still stale after 60s");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct User {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    age: i32,
    #[serde(default)]
    company_id: Option<String>,
}

impl User {
    fn new(name: &str, age: i32) -> Self {
        User {
            name: name.to_owned(),
            age,
            ..User::default()
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Company {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
}

fn store_users(store: &DocumentStore, users: &[(&str, &str, i32)]) -> Result<()> {
    let mut session = store.open_session()?;
    for (id, name, age) in users {
        session.store_with_id(User::new(name, *age), *id)?;
    }
    session.save_changes()
}

// Node CrudTest.ts "crud operations", LoadTest.ts "load document by id" and "load documents
// by ids", ExistsTest.ts "check if document exists"
#[test]
#[ignore = "requires a RavenDB server"]
fn crud_round_trip() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;

    let mut session = store.open_session()?;
    let john = session.store(User::new("John", 30))?;
    session.store_with_id(User::new("Mary", 25), "users/mary")?;
    session.save_changes()?;
    let id = john.id().expect("a generated id");

    let mut session = store.open_session()?;
    let loaded = session.load::<User>(&id).wait()?.expect("stored");
    assert_eq!(loaded.read().name, "John");
    let many = session
        .load_many::<User, _, _>([id.as_str(), "users/mary", "users/missing"])
        .wait()?;
    assert_eq!(many.len(), 3);
    assert!(many["users/missing"].is_none());
    assert!(many["users/mary"].is_some());
    assert_eq!(session.advanced().number_of_requests(), 2);

    loaded.write().age = 31;
    session.delete_by_id("users/mary")?;
    session.save_changes()?;

    let mut session = store.open_session()?;
    assert_eq!(
        session
            .load::<User>(&id)
            .wait()?
            .expect("stored")
            .read()
            .age,
        31
    );
    assert!(!session.advanced().exists("users/mary")?);
    assert!(session.advanced().exists(&id)?);
    let prefixed = session
        .advanced()
        .load_starting_with::<User>("users/")
        .wait()?;
    assert_eq!(prefixed.len(), 1);
    Ok(())
}

// Node Includes.ts "include" (a load with include needs no request for the included document)
#[test]
#[ignore = "requires a RavenDB server"]
fn includes_load_related_documents() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    let mut session = store.open_session()?;
    session.store_with_id(
        Company {
            id: None,
            name: "Acme".to_owned(),
        },
        "companies/1",
    )?;
    session.store_with_id(
        User {
            company_id: Some("companies/1".to_owned()),
            ..User::new("John", 30)
        },
        "users/1",
    )?;
    session.save_changes()?;

    let mut session = store.open_session()?;
    let user = session
        .load::<User>("users/1")
        .include("CompanyId")
        .wait()?
        .expect("stored");
    assert_eq!(user.read().company_id.as_deref(), Some("companies/1"));
    let company = session
        .load::<Company>("companies/1")
        .wait()?
        .expect("included");
    assert_eq!(company.read().name, "Acme");
    assert_eq!(session.advanced().number_of_requests(), 1);

    let mut session = store.open_session()?;
    let loaded = session
        .include("CompanyId")
        .load::<User>("users/1")
        .wait()?;
    assert!(loaded.is_some());
    session.load::<Company>("companies/1").wait()?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

// Node QueryTest.ts "query simple", "query with where clause", "query with projection",
// "query count" and "raw query"
#[test]
#[ignore = "requires a RavenDB server"]
fn queries_run_with_their_terminal_methods() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    store_users(
        store,
        &[
            ("users/1", "John", 3),
            ("users/2", "John", 5),
            ("users/3", "Tarzan", 2),
        ],
    )?;

    let mut session = store.open_session()?;
    let johns = session
        .query::<User>()
        .wait_for_non_stale_results(None)
        .where_equals("Name", "John")
        .order_by("Age")
        .to_list()?;
    assert_eq!(
        johns.iter().map(|u| u.read().age).collect::<Vec<_>>(),
        [3, 5]
    );

    let mut session = store.open_session()?;
    assert_eq!(session.query::<User>().count()?, 3);
    let oldest = session.query::<User>().order_by_descending("Age").first()?;
    assert_eq!(oldest.read().age, 5);
    let tarzan = session
        .query::<User>()
        .where_equals("Name", "Tarzan")
        .single()?;
    assert_eq!(tarzan.id().as_deref(), Some("users/3"));
    assert!(!session.query::<User>().where_equals("Name", "Jane").any()?);

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct NameOnly {
        name: String,
    }
    let names = session
        .query::<User>()
        .where_greater_than("Age", 2)
        .select_fields::<NameOnly>(["Name"])
        .to_list()?;
    assert_eq!(names.len(), 2);
    assert!(names.iter().all(|n| n.name == "John"));

    let raw = session
        .raw_query::<User>("from Users where Age > $min")
        .add_parameter("min", 4)
        .to_list()?;
    assert_eq!(raw.len(), 1);
    Ok(())
}

// Node QueryTest.ts "query with group by" (count and sum by name)
#[test]
#[ignore = "requires a RavenDB server"]
fn group_by_queries() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    store_users(
        store,
        &[
            ("users/1", "John", 3),
            ("users/2", "John", 5),
            ("users/3", "Tarzan", 2),
        ],
    )?;

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct ReduceResult {
        #[serde(default)]
        count: i32,
        name: String,
        #[serde(default)]
        age: i32,
    }

    let mut session = store.open_session()?;
    let counts = session
        .query::<User>()
        .group_by(["Name"])
        .select_whole_key()
        .select_count()
        .order_by_descending("Count")
        .as_projection::<ReduceResult>()
        .wait_for_non_stale_results(None)
        .to_list()?;
    assert_eq!((counts[0].count, counts[0].name.as_str()), (2, "John"));
    assert_eq!((counts[1].count, counts[1].name.as_str()), (1, "Tarzan"));

    let sums = session
        .query::<User>()
        .group_by(["Name"])
        .select_whole_key()
        .select_sum(["Age"])
        .order_by_descending("Age")
        .as_projection::<ReduceResult>()
        .wait_for_non_stale_results(None)
        .to_list()?;
    assert_eq!((sums[0].age, sums[0].name.as_str()), (8, "John"));
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Order {
    #[serde(default)]
    id: Option<String>,
    currency: String,
    product: String,
    total: f64,
}

/// The Node.js test's `Orders/All` index.
struct OrdersAll;

impl IndexCreationTask for OrdersAll {
    fn index_name(&self) -> String {
        "Orders/All".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from o in docs.Orders select new { o.Currency, o.Product, o.Total }")
            .build()
    }
}

// Node AggregationTest.ts "can correctly aggregate - multiple items"; the index is deployed
// with IndexCreation
#[test]
#[ignore = "requires a RavenDB server"]
fn aggregation_queries() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    IndexCreation::create_indexes(store, &[&OrdersAll]).wait()?;

    let mut session = store.open_session()?;
    for (currency, product, total) in [
        ("EUR", "Milk", 3.0),
        ("NIS", "Milk", 9.0),
        ("EUR", "iPhone", 3333.0),
    ] {
        session.store(Order {
            id: None,
            currency: currency.to_owned(),
            product: product.to_owned(),
            total,
        })?;
    }
    session.save_changes()?;
    wait_for_indexing(store)?;

    let mut session = store.open_session()?;
    let result = session
        .query_index::<Order>("Orders/All")
        .aggregate_by(|f| f.by_field("Product").sum_on("Total"))
        .and_aggregate_by(|f| f.by_field("Currency").sum_on("Total"))
        .execute()?;
    let sum = |facet: &str, range: &str| {
        result[facet]
            .values
            .iter()
            .find(|v| v.range.as_deref() == Some(range))
            .and_then(|v| v.sum)
    };
    assert_eq!(sum("Product", "milk"), Some(12.0));
    assert_eq!(sum("Product", "iphone"), Some(3333.0));
    assert_eq!(sum("Currency", "eur"), Some(3336.0));
    assert_eq!(sum("Currency", "nis"), Some(9.0));
    Ok(())
}

// Node SuggestionsTest.ts "can suggest using linq"
#[test]
#[ignore = "requires a RavenDB server"]
fn suggestion_queries() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    store
        .maintenance()
        .send(PutIndexesOperation::new([IndexDefinition::builder("test")
            .map("from doc in docs.Users select new { doc.Name }")
            .suggestion("Name")
            .search_engine_type(SearchEngineType::Lucene)
            .build()?]))?;
    store_users(
        store,
        &[
            ("users/1", "Ayende", 1),
            ("users/2", "Oren", 2),
            ("users/3", "John Steinbeck", 3),
        ],
    )?;
    wait_for_indexing(store)?;

    let mut session = store.open_session()?;
    let result = session
        .query_index::<User>("test")
        .suggest_using(|b| b.by_field("Name", "Owen"))
        .execute()?;
    assert_eq!(result["Name"].suggestions, ["oren"]);
    Ok(())
}

// Node LazyTest.ts "can execute all pending lazy operations" and "can lazily load entity",
// with a lazy count
#[test]
#[ignore = "requires a RavenDB server"]
fn lazy_operations_run_in_one_request() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    store_users(store, &[("users/1", "John", 3), ("users/2", "Mary", 5)])?;

    let mut session = store.open_session()?;
    let john = session.advanced().lazily().load::<User>("users/1");
    let mary = session.advanced().lazily().load::<User>("users/2");
    let count = session
        .query::<User>()
        .wait_for_non_stale_results(None)
        .count_lazily();
    assert!(!john.is_value_created());
    let john = john.value(&mut session)?.expect("stored");
    assert_eq!(john.read().name, "John");
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(
        mary.value(&mut session)?.expect("stored").read().name,
        "Mary"
    );
    assert_eq!(count.value(&mut session)?, 2);
    assert_eq!(session.advanced().number_of_requests(), 1);

    let mut session = store.open_session()?;
    let _ = session.advanced().lazily().load::<User>("users/1");
    session
        .advanced()
        .eagerly()
        .execute_all_pending_lazy_operations()?;
    assert!(session.advanced().is_loaded("users/1"));
    Ok(())
}

// Node AttachmentsSessionTest.ts "put attachments" and "get attachments" (content read with
// std::io::Read), and AttachmentsStreamTest.ts "can get list of different attachments"
#[test]
#[ignore = "requires a RavenDB server"]
fn attachments_in_the_session() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    let mut session = store.open_session()?;
    session.store_with_id(User::new("John", 3), "users/1")?;
    let mut attachments = session.advanced().attachments();
    attachments.store("users/1", "profile.png", vec![1u8, 2, 3], Some("image/png"))?;
    attachments.store_stream("users/1", "notes.txt", &b"hello"[..], Some("text/plain"))?;
    session.save_changes()?;

    let mut session = store.open_session()?;
    assert!(
        session
            .advanced()
            .attachments()
            .exists("users/1", "profile.png")?
    );
    let mut notes = session
        .advanced()
        .attachments()
        .get("users/1", "notes.txt")?
        .expect("stored");
    assert_eq!(notes.details.content_type.as_deref(), Some("text/plain"));
    let mut text = String::new();
    notes.stream.read_to_string(&mut text)?;
    assert_eq!(text, "hello");
    let profile = session
        .advanced()
        .attachments()
        .get("users/1", "profile.png")?
        .expect("stored");
    assert_eq!(profile.stream.bytes()?.as_ref(), [1, 2, 3]);

    let many: Vec<_> = session
        .advanced()
        .attachments()
        .get_many([
            AttachmentRequest::new("users/1", "profile.png")?,
            AttachmentRequest::new("users/1", "notes.txt")?,
        ])?
        .collect::<Result<_>>()?;
    assert_eq!(many.len(), 2);
    let notes = many
        .iter()
        .find(|a| a.details.name == "notes.txt")
        .expect("read");
    assert_eq!(notes.content.as_ref(), b"hello");
    Ok(())
}

// Ours: a `Read` given to the blocking session is read while `save_changes` sends the batch,
// not when it is stored, and it is read once.
#[test]
#[ignore = "requires a RavenDB server"]
fn attachments_are_read_from_a_reader_while_they_are_saved() -> TestResult {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Counting {
        content: std::io::Cursor<Vec<u8>>,
        reads: Arc<AtomicUsize>,
    }
    impl Read for Counting {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            self.content.read(buffer)
        }
    }

    let fixture = fixture()?;
    let store = &fixture.store;
    let content: Vec<u8> = (0..1_000_000u32).map(|i| (i % 251) as u8).collect();
    let reads = Arc::new(AtomicUsize::new(0));
    let mut session = store.open_session()?;
    session.store_with_id(User::new("John", 3), "users/1")?;
    session.advanced().attachments().store_stream(
        "users/1",
        "big.bin",
        Counting {
            content: std::io::Cursor::new(content.clone()),
            reads: Arc::clone(&reads),
        },
        Some("application/octet-stream"),
    )?;
    assert_eq!(reads.load(Ordering::SeqCst), 0);
    session.save_changes()?;
    // A megabyte in chunks of up to 64 KiB, and the read that finds the end.
    assert!(reads.load(Ordering::SeqCst) >= 17);

    let stored = session
        .advanced()
        .attachments()
        .get("users/1", "big.bin")?
        .expect("stored");
    assert_eq!(stored.details.size, content.len() as i64);
    assert!(stored.stream.bytes()?.as_ref() == &content[..]);
    Ok(())
}

// Node SessionCountersTest.ts "session increment counter" and "session get counters"
#[test]
#[ignore = "requires a RavenDB server"]
fn counters_in_the_session() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    let mut session = store.open_session()?;
    session.store_with_id(User::new("John", 3), "users/1")?;
    session.counters_for("users/1").increment("likes", 100)?;
    session.counters_for("users/1").increment("dislikes", 200)?;
    session.save_changes()?;

    let mut session = store.open_session()?;
    session.counters_for("users/1").increment("likes", 1)?;
    session.save_changes()?;

    let mut session = store.open_session()?;
    let mut counters = session.counters_for("users/1");
    assert_eq!(counters.get("likes")?, Some(101));
    let all = counters.get_all()?;
    assert_eq!(all.len(), 2);
    assert_eq!(all["dislikes"], Some(200));
    Ok(())
}

// Node TimeSeriesSessionTest.ts "canCreateSimpleTimeSeries" and
// "canGetTimeSeriesUsingRange"
#[test]
#[ignore = "requires a RavenDB server"]
fn time_series_in_the_session() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    let base = chrono::Utc::now() - chrono::Duration::days(1);
    let mut session = store.open_session()?;
    session.store_with_id(User::new("John", 3), "users/1")?;
    let mut heart_rate = session.time_series_for("users/1", "HeartRate")?;
    heart_rate.append_with_tag(base, [59.0], "watches/fitbit")?;
    heart_rate.append(base + chrono::Duration::minutes(1), [61.0])?;
    session.save_changes()?;

    let mut session = store.open_session()?;
    let entries = session
        .time_series_for("users/1", "HeartRate")?
        .get()
        .wait()?
        .expect("the time series");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].values, [59.0]);
    assert_eq!(entries[0].tag.as_deref(), Some("watches/fitbit"));

    let first = session
        .time_series_for("users/1", "HeartRate")?
        .get()
        .to(base + chrono::Duration::seconds(30))
        .wait()?
        .expect("the time series");
    assert_eq!(first.len(), 1);
    Ok(())
}

// Node RevisionsTest.ts "revisions"
// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[test]
#[ignore = "requires a RavenDB server"]
fn revisions_in_the_session() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    store.maintenance().send(ConfigureRevisionsOperation::new(
        RevisionsConfiguration::new().collection(
            "Users",
            RevisionsCollectionConfiguration::new().minimum_revisions_to_keep(5),
        ),
    ))?;
    for i in 0..4 {
        let mut session = store.open_session()?;
        session.store_with_id(User::new(&format!("user{i}"), i), "users/1")?;
        session.save_changes()?;
    }

    let mut session = store.open_session()?;
    let revisions = session
        .advanced()
        .revisions()
        .get_for::<User>("users/1")
        .wait()?;
    assert_eq!(revisions.len(), 4);
    assert_eq!(revisions[0].read().name, "user3");
    let metadata = session
        .advanced()
        .revisions()
        .get_metadata_for("users/1")
        .page_size(2)
        .wait()?;
    assert_eq!(metadata.len(), 2);
    assert_eq!(session.advanced().revisions().get_count_for("users/1")?, 4);
    Ok(())
}

// Node ClusterTransactionTest.ts "can create cluster transaction request"
#[test]
#[ignore = "requires a RavenDB server"]
fn compare_exchange_values_in_cluster_transactions() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    let options = SessionOptions::new().transaction_mode(TransactionMode::ClusterWide);
    let mut session = store.open_session_with(options.clone())?;
    session
        .advanced()
        .cluster_transaction()
        .create_compare_exchange_value("usernames/ayende", User::new("Ayende", 40))?;
    session.save_changes()?;

    let mut session = store.open_session_with(options)?;
    let value = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<User>("usernames/ayende")?
        .expect("stored");
    assert_eq!(
        value.with(|user| user.as_ref().map(|u| u.name.clone())),
        Some("Ayende".to_owned())
    );
    let values = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_values_starting_with::<User>("usernames/")
        .wait()?;
    assert_eq!(values.len(), 1);
    Ok(())
}

// Node DocumentStreaming.ts "can stream documents starting with", QueryStreaming.ts "can
// stream query results" and LoadIntoStreamTest.ts "can load by ids into stream"
#[test]
#[ignore = "requires a RavenDB server"]
fn streams_are_iterators() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    let users: Vec<_> = (0..20)
        .map(|i| (format!("users/{i}"), format!("user{i}"), i))
        .collect();
    let mut session = store.open_session()?;
    for (id, name, age) in &users {
        session.store_with_id(User::new(name, *age), id.as_str())?;
    }
    session.save_changes()?;

    let mut session = store.open_session()?;
    let stream = session
        .advanced()
        .stream_starts_with::<User>("users/")
        .wait()?;
    let streamed = stream.collect::<Result<Vec<_>>>()?;
    assert_eq!(streamed.len(), 20);
    assert!(streamed.iter().all(|r| r.id.is_some()));

    // Streams don't wait for indexing: let the auto index catch up first.
    let count = session
        .query::<User>()
        .wait_for_non_stale_results(None)
        .where_greater_than_or_equal("Age", 10)
        .count()?;
    assert_eq!(count, 10);
    let query = session
        .query::<User>()
        .where_greater_than_or_equal("Age", 10)
        .stream()?;
    let ages: Vec<i32> = query
        .map(|r| r.map(|r| r.document.age))
        .collect::<Result<_>>()?;
    assert_eq!(ages.len(), 10);
    assert!(ages.iter().all(|age| *age >= 10));

    let mut json = Vec::new();
    session
        .advanced()
        .load_into_stream(["users/1", "users/2"], &mut json)?;
    let parsed: serde_json::Value = serde_json::from_slice(&json)?;
    assert_eq!(parsed["Results"].as_array().map(Vec::len), Some(2));

    let mut json = Vec::new();
    session
        .advanced()
        .stream_into(IndexQuery::new("from Users where Age < 5"), &mut json)
        .wait()?;
    let parsed: serde_json::Value = serde_json::from_slice(&json)?;
    assert_eq!(parsed["Results"].as_array().map(Vec::len), Some(5));
    Ok(())
}

/// Node's `HeartRateMeasure` (`test/Ported/TimeSeries/TimeSeriesTypedSession.ts`).
#[derive(Debug, Clone, Default, PartialEq, ravendb_client::TimeSeriesValues)]
struct HeartRateMeasure {
    #[time_series_value(0)]
    heart_rate: f64,
}

// Node TimeSeriesStreamingTest.ts "canStream", "canStreamTyped" and "canStreamRawQuery", and
// Java TypedBulkInsert.java "canCreateTimeSeriesWithoutPassingName", as iterators
#[test]
#[ignore = "requires a RavenDB server"]
fn time_series_streams_are_iterators() -> TestResult {
    use ravendb_client::documents::operations::time_series::TypedTimeSeriesEntry;
    use ravendb_client::documents::queries::time_series::{
        TimeSeriesRawResult, TypedTimeSeriesAggregationResult,
    };

    let fixture = fixture()?;
    let store = &fixture.store;
    // Time series keep milliseconds.
    let base = chrono::TimeZone::with_ymd_and_hms(&chrono::Utc, 2026, 1, 1, 0, 0, 0).unwrap();
    let at = |minutes: i32| base + chrono::Duration::minutes(i64::from(minutes));

    // The typed bulk-insert writer.
    let mut bulk_insert = store.bulk_insert()?;
    for (factor, id) in [(1, "users/1"), (2, "users/2")] {
        bulk_insert.store_with_id(&User::new(id, 30), id)?;
        let mut series = bulk_insert.typed_time_series_for::<HeartRateMeasure>(id, None)?;
        for i in 0..8 {
            let value = HeartRateMeasure {
                heart_rate: f64::from(i * factor),
            };
            series.append_with_tag(at(i), &value, "stream")?;
        }
        series.append(at(8), &HeartRateMeasure { heart_rate: 100.0 })?;
        let entry = TypedTimeSeriesEntry::new(at(9), HeartRateMeasure { heart_rate: 200.0 })
            .with_tag("entry");
        series.append_entry(&entry)?;
    }
    bulk_insert.finish()?;

    // One time series of one document.
    let mut session = store.open_session()?;
    let entries = session
        .time_series_for("users/1", "HeartRateMeasures")?
        .stream()
        .wait()?
        .collect::<Result<Vec<_>>>()?;
    assert_eq!(entries.len(), 10);
    assert_eq!(entries[3].values, [3.0]);
    assert_eq!(entries[3].tag.as_deref(), Some("stream"));
    assert_eq!(entries[8].tag, None);
    assert_eq!(entries[9].tag.as_deref(), Some("entry"));

    let rates = session
        .typed_time_series_for::<HeartRateMeasure>("users/2", None)?
        .stream()
        .from(at(2))
        .to(at(4))
        .offset(chrono::TimeDelta::hours(1))
        .wait()?
        .map(|entry| entry.map(|entry| (entry.timestamp, entry.value.heart_rate)))
        .collect::<Result<Vec<_>>>()?;
    let hour = chrono::Duration::hours(1);
    assert_eq!(
        rates,
        [
            (at(2) + hour, 4.0),
            (at(3) + hour, 6.0),
            (at(4) + hour, 8.0)
        ]
    );
    assert_eq!(session.advanced().number_of_requests(), 0);

    // A time-series query, result by result and entry by entry.
    let results = session
        .query::<User>()
        .select_time_series::<TimeSeriesRawResult>("from HeartRateMeasures")
        .stream_time_series()?;
    assert_eq!(results.statistics().expect("statistics").total_results, 2);
    let mut read = 0;
    for result in results {
        let result = result?;
        assert!(result.id.is_some());
        assert!(result.change_vector.is_some());
        assert!(!result.metadata.is_empty());
        for entry in result.entries {
            assert_eq!(entry?.values.len(), 1);
            read += 1;
        }
    }
    assert_eq!(read, 20);

    let mut results = session
        .raw_query::<User>(
            "from Users select timeseries(from HeartRateMeasures group by '1 day' select max())",
        )
        .as_projection::<TypedTimeSeriesAggregationResult<HeartRateMeasure>>()
        .stream_time_series()?;
    let first = results.next().expect("a result")?;
    let mut second = results.next().expect("a result")?;
    // The entries the stream moved past can't be read anymore.
    let mut skipped = first.entries;
    assert!(skipped.next().expect("an error").is_err());
    assert!(skipped.next().is_none());
    let mut maximum = 0.0_f64;
    for range in second.entries.by_ref() {
        maximum = maximum.max(range?.max()?.heart_rate);
    }
    assert_eq!(maximum, 200.0);
    assert!(results.next().is_none());
    Ok(())
}

// Node BulkInsertsTest.ts "simple bulk insert should work", with counters and an attachment
#[test]
#[ignore = "requires a RavenDB server"]
fn bulk_insert_writes_documents() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    let mut bulk_insert = store.bulk_insert()?;
    for i in 0..100 {
        bulk_insert.store_with_id(&User::new(&format!("user{i}"), i), &format!("users/{i}"))?;
    }
    bulk_insert.counters_for("users/1")?.increment("likes", 5)?;
    bulk_insert
        .attachments_for("users/2")?
        .store_stream("notes.txt", &b"from a reader"[..], 13)
        .content_type("text/plain")
        .wait()?;
    bulk_insert.finish()?;

    let mut session = store.open_session()?;
    let user = session.load::<User>("users/99").wait()?.expect("inserted");
    assert_eq!(user.read().name, "user99");
    assert_eq!(session.counters_for("users/1").get("likes")?, Some(5));
    let notes = session
        .advanced()
        .attachments()
        .get("users/2", "notes.txt")?
        .expect("inserted");
    assert_eq!(notes.stream.bytes()?.as_ref(), b"from a reader");

    // Dropping an unfinished operation finishes it.
    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert.store_with_id(&User::new("dropped", 1), "users/dropped")?;
    drop(bulk_insert);
    let mut session = store.open_session()?;
    assert!(session.load::<User>("users/dropped").wait()?.is_some());
    Ok(())
}

// Node ChangesTest.ts "can obtain single document changes", read as an iterator and with a
// callback
#[test]
#[ignore = "requires a RavenDB server"]
fn changes_as_iterators_and_callbacks() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    let changes = store.changes(None)?;
    let mut user = changes.for_document("users/1")?;
    user.ensure_subscribed_now()?;

    store_users(store, &[("users/2", "Mary", 5), ("users/1", "John", 3)])?;
    let change = user.next_timeout(WAIT).expect("a change")?;
    assert_eq!(change.id.as_deref(), Some("users/1"));
    assert_eq!(change.change_type, DocumentChangeTypes::Put);
    assert!(
        matches!(
            user.next_timeout(Duration::from_millis(500)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ),
        "users/2 is filtered out"
    );

    let all = changes.for_all_documents()?;
    all.ensure_subscribed_now()?;
    let (sender, received) = mpsc::channel();
    let observer = all.subscribe(move |change| {
        let _ = sender.send(change.map(|c| c.id));
    });
    store_users(store, &[("users/3", "Tarzan", 2)])?;
    let id = received.recv_timeout(WAIT)??;
    assert_eq!(id.as_deref(), Some("users/3"));
    observer.close();
    Ok(())
}

// Node SubscriptionsBasicTest.ts "should stream all documents after subscription creation",
// with a processor that uses the blocking API (a session opened from the batch)
#[test]
#[ignore = "requires a RavenDB server"]
fn subscription_workers_run_synchronous_processors() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    store_users(
        store,
        &[
            ("users/1", "John", 31),
            ("users/12", "Mary", 27),
            ("users/3", "Tarzan", 25),
        ],
    )?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())?;
    let worker = store.subscriptions().subscription_worker::<User>(
        SubscriptionWorkerOptions::new(&name)
            .time_to_wait_before_connection_retry(Duration::from_millis(500)),
    )?;

    let (sender, received) = mpsc::channel();
    let mut run = worker.run(move |batch| {
        // The blocking API works here: record each user in another collection.
        let mut session = batch.open_session()?;
        for item in batch.items() {
            let user = item.result()?;
            let company = Company {
                id: None,
                name: user.read().name.clone(),
            };
            session.store_with_id(company, format!("processed/{}", item.id()))?;
            let _ = sender.send((item.id().to_owned(), user.read().age));
        }
        session.save_changes()
    });
    let mut seen = Vec::new();
    for _ in 0..3 {
        seen.push(received.recv_timeout(WAIT)?);
    }
    seen.sort();
    assert_eq!(
        seen,
        [
            ("users/1".to_owned(), 31),
            ("users/12".to_owned(), 27),
            ("users/3".to_owned(), 25),
        ]
    );
    assert!(run.wait_timeout(Duration::from_millis(100)).is_none());
    let (closed, was_closed) = mpsc::channel();
    let _registration = worker.on_closed(move || {
        let _ = closed.send(());
    });
    assert!(was_closed.try_recv().is_err());
    worker.close();
    was_closed.try_recv().expect("the closed handler ran");
    run.wait_timeout(WAIT).expect("stopped")?;

    let mut session = store.open_session()?;
    let processed = session
        .load::<Company>("processed/users/1")
        .wait()?
        .expect("the processor's session saved");
    assert_eq!(processed.read().name, "John");
    Ok(())
}

// Node SubscriptionsBasicTest.ts "should stop pulling docs and close subscription on
// subscriber error by default"
#[test]
#[ignore = "requires a RavenDB server"]
fn subscriber_errors_stop_the_worker() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())?;
    let worker = store
        .subscriptions()
        .subscription_worker::<serde_json::Value>(SubscriptionWorkerOptions::new(&name))?;
    store_users(store, &[("users/1", "John", 3)])?;
    let run = worker.run(|_| Err::<(), _>(std::io::Error::other("Fake exception")));
    let error = run.wait().expect_err("the processor failed");
    let Error::SubscriberError { source, .. } = &error else {
        panic!("expected a subscriber error, got {error:?}");
    };
    assert_eq!(
        source.as_ref().map(ToString::to_string).as_deref(),
        Some("Fake exception")
    );
    Ok(())
}

// Node patch-by-query operation tests (PatchByQueryOperation started and waited for), with
// maintenance and server operations
#[test]
#[ignore = "requires a RavenDB server"]
fn operations_are_sent_synchronously() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    store_users(store, &[("users/1", "John", 3), ("users/2", "Mary", 8)])?;

    let names = store
        .maintenance()
        .server()
        .send(GetDatabaseNamesOperation::new(0, 1024))?;
    let database = store.database().expect("the driver sets a database");
    assert!(names.iter().any(|n| n == database));

    let operation = store.operations().start(
        PatchByQueryOperation::new("from Users where Age > 5 update { this.Adult = true; }")
            .options(QueryOperationOptions::new().stale_timeout(Duration::from_secs(10))),
    )?;
    let result = operation.wait_for_completion_with_timeout(Duration::from_secs(30))?;
    let bulk = result
        .as_ref()
        .and_then(OperationResult::as_bulk)
        .expect("a bulk result");
    assert_eq!(bulk.total, 1);

    let statistics = store.maintenance().send(GetStatisticsOperation::new())?;
    assert_eq!(statistics.count_of_documents, 2);
    Ok(())
}

// The blocking store and session forward `on_before_query`; the handlers run inside the
// blocking call that runs the query, and their customization reaches the query sent.
#[test]
#[ignore = "requires a RavenDB server"]
fn before_query_handlers_run_in_blocking_queries() -> TestResult {
    let fixture = fixture()?;
    let store = &fixture.store;
    store_users(store, &[("users/1", "John", 3)])?;

    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = std::sync::Arc::clone(&calls);
    let _store_level = store.on_before_query(move |event| {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // The dynamic query below sees the user just saved.
        event.query_customization().wait_for_non_stale_results(None);
    });
    let mut session = store.open_session()?;
    let _session_level = session.advanced().on_before_query(|event| {
        event.query_customization().no_tracking();
    });
    let johns = session
        .query::<User>()
        .where_equals("Name", "John")
        .to_list()?;
    assert_eq!(johns.len(), 1);
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(!session.advanced().is_loaded("users/1"), "not tracked");
    assert_eq!(
        session.advanced().store_identifier(),
        format!("{};{}", store.identifier(), fixture._db.name())
    );
    Ok(())
}

// The store's runtime is shared: a session keeps working after the store handle is dropped
#[test]
#[ignore = "requires a RavenDB server"]
fn sessions_keep_the_runtime_alive() -> TestResult {
    let Fixture { store, _db } = fixture()?;
    let async_store = store.as_async().clone();
    let mut session = store.open_session()?;
    drop(store);
    session.store_with_id(User::new("John", 3), "users/1")?;
    session.save_changes()?;
    assert!(session.load::<User>("users/1").wait()?.is_some());
    assert!(!async_store.is_closed());
    drop(session);
    assert!(async_store.is_closed(), "the last handle closed the store");
    Ok(())
}

// Calls from async code panic instead of blocking a runtime thread (no server needed: the
// check runs before any request)
#[tokio::test]
#[should_panic(expected = "ravendb_client::blocking was called from inside a Tokio runtime")]
async fn blocking_calls_panic_inside_a_runtime() {
    let store = DocumentStore::builder()
        .urls(["http://127.0.0.1:1"])
        .database("db")
        .initialize()
        .expect("store");
    let mut session = store.open_session().expect("session");
    let _ = session.save_changes();
}

// RavenDB 7.2 APIs through the facade.

/// A document with an embedding, for the vector search test.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Product {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    embedding: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    priority: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_at: Option<String>,
}

// Java VectorSearchTest.java (vector search through the query builder), Node WithTagTest.ts
// (query tags), RavenDB_26091.ts (nulls ordering) and RavenQueryDateMethodsTest.ts (today())
#[test]
#[ignore = "requires a RavenDB server"]
fn query_features_of_7_2() -> TestResult {
    use ravendb_client::documents::queries::vector::{VectorEmbeddingField, VectorSearchOptions};
    use ravendb_client::documents::session::{MethodCall, NullsOrdering};

    let fixture = fixture()?;
    let store = &fixture.store;
    let mut session = store.open_session()?;
    for (id, name, embedding, priority, expired) in [
        ("products/1", "close", [0.1f32, 0.2, 0.3], Some(2), true),
        ("products/2", "near", [0.15, 0.25, 0.35], None, false),
        ("products/3", "far", [8.0, 9.3, 10.0], Some(1), false),
    ] {
        let expires_at = if expired {
            "2020-01-01T00:00:00.0000000Z"
        } else {
            "2100-01-01T00:00:00.0000000Z"
        };
        session.store_with_id(
            Product {
                id: None,
                name: name.to_owned(),
                embedding: embedding.to_vec(),
                priority,
                expires_at: Some(expires_at.to_owned()),
            },
            id,
        )?;
    }
    session.save_changes()?;

    let mut session = store.open_session()?;
    let closest = session
        .query::<Product>()
        .vector_search(
            VectorEmbeddingField::new("Embedding"),
            vec![0.1f32, 0.2, 0.3],
        )
        .wait_for_non_stale_results(None)
        .with_tag("blocking-vector-search")
        .first()?;
    assert_eq!(closest.read().name, "close");
    let exact = session
        .query::<Product>()
        .vector_search_with(
            VectorEmbeddingField::new("Embedding"),
            vec![0.1f32, 0.2, 0.3],
            VectorSearchOptions::new()
                .minimum_similarity(0.999)
                .exact(true),
        )
        .to_list()?;
    assert_eq!(exact.len(), 1);

    let query = session
        .query::<Product>()
        .order_by_with(
            "Priority",
            ravendb_client::documents::session::OrderingType::Long,
        )
        .nulls(NullsOrdering::First)
        .with_tag("blocking-nulls");
    assert!(query.to_string().ends_with("nulls first"));
    let ordered = query.wait_for_non_stale_results(None).to_list()?;
    assert_eq!(
        ordered
            .iter()
            .map(|p| p.read().name.clone())
            .collect::<Vec<_>>(),
        ["near", "far", "close"]
    );

    let expired = session
        .query::<Product>()
        .where_less_than_method("ExpiresAt", MethodCall::today())
        .wait_for_non_stale_results(None)
        .to_list()?;
    assert_eq!(expired.len(), 1);
    assert_eq!(expired[0].read().name, "close");
    assert_eq!(
        session
            .query::<Product>()
            .where_greater_than_or_equal_method("ExpiresAt", MethodCall::now())
            .count()?,
        2
    );

    let raw = session
        .raw_query::<Product>("from Products where Name = $name")
        .add_parameter("name", "far")
        .with_tag("blocking-raw")
        .to_list()?;
    assert_eq!(raw.len(), 1);
    Ok(())
}

// Node OptimisticConcurrencyModeTest.ts (the registerForConcurrencyCheck cases that need a
// server)
#[test]
#[ignore = "requires a RavenDB server"]
fn optimistic_concurrency_mode_and_registered_checks() -> TestResult {
    use ravendb_client::documents::session::OptimisticConcurrencyMode;

    let fixture = fixture()?;
    let store = &fixture.store;
    store_users(store, &[("users/1", "John", 3), ("users/2", "Jane", 5)])?;
    let mut session = store.open_session()?;
    let john = session.load::<User>("users/1").wait()?.expect("users/1");
    let change_vector = session
        .advanced()
        .change_vector_for(&john)?
        .expect("a change vector");

    // Someone else changes users/1.
    let mut other = store.open_session()?;
    let theirs = other.load::<User>("users/1").wait()?.expect("users/1");
    theirs.write().age = 4;
    other.save_changes()?;

    // A registered check fails the save even though users/1 isn't written.
    let mut session = store.open_session()?;
    assert_eq!(
        session.advanced().optimistic_concurrency_mode(),
        OptimisticConcurrencyMode::None
    );
    let jane = session.load::<User>("users/2").wait()?.expect("users/2");
    jane.write().age = 6;
    session
        .advanced()
        .register_for_concurrency_check("users/1", Some(&change_vector))?;
    let error = session.save_changes().unwrap_err();
    assert!(matches!(error, Error::Concurrency { .. }), "{error}");

    // The mode, set on the session or in its options.
    let mut session = store.open_session()?;
    session
        .advanced()
        .set_optimistic_concurrency_mode(OptimisticConcurrencyMode::Writes)?;
    assert_eq!(
        session.advanced().optimistic_concurrency_mode(),
        OptimisticConcurrencyMode::Writes
    );
    #[allow(deprecated)]
    let refused = session.advanced().set_use_optimistic_concurrency(false);
    assert!(matches!(refused, Err(Error::InvalidOperation { .. })));
    let mut session = store.open_session_with(
        SessionOptions::new()
            .optimistic_concurrency_mode(OptimisticConcurrencyMode::WritesAndReads),
    )?;
    let jane = session.load::<User>("users/2").wait()?.expect("users/2");
    jane.write().age = 7;
    session.save_changes()?;
    Ok(())
}

// Node RavenDB_27175: statusFollowsTheWorkerFromConnectingThroughProcessing
#[test]
#[ignore = "requires a RavenDB server"]
fn subscription_worker_status() -> TestResult {
    use ravendb_client::documents::subscriptions::SubscriptionWorkerState;

    let fixture = fixture()?;
    let store = &fixture.store;
    store_users(store, &[("users/1", "John", 31)])?;
    let name = store
        .subscriptions()
        .create_for::<User>(SubscriptionCreationOptions::new())?;
    let worker = store.subscriptions().subscription_worker::<User>(
        SubscriptionWorkerOptions::new(&name)
            .time_to_wait_before_connection_retry(Duration::from_millis(500)),
    )?;
    assert_eq!(worker.status().state(), SubscriptionWorkerState::NotStarted);
    assert!(worker.status().error().is_none());

    let (sender, states) = mpsc::channel();
    let _registration = worker.on_state_changed(move |status| {
        let _ = sender.send(status.state());
    });
    let mut run = worker.run(|_batch| Ok::<(), Error>(()));
    let deadline = Instant::now() + WAIT;
    let mut seen = Vec::new();
    while !seen.contains(&SubscriptionWorkerState::Processing) {
        let left = deadline.saturating_duration_since(Instant::now());
        seen.push(states.recv_timeout(left)?);
    }
    assert_eq!(seen[0], SubscriptionWorkerState::Connecting);
    while worker.status().state() != SubscriptionWorkerState::WaitingForDocuments {
        assert!(Instant::now() < deadline, "{:?}", worker.status().state());
        std::thread::sleep(Duration::from_millis(50));
    }
    worker.close();
    run.wait_timeout(WAIT).expect("stopped")?;
    Ok(())
}

// Node AiAgentTest.ts canCreateAiAgent and canListAndDeleteAiAgent.
// Needs a license: an unlicensed server refuses AI agents.
#[cfg(feature = "licensed-tests")]
#[test]
#[ignore = "requires a RavenDB server"]
fn ai_agents() -> TestResult {
    use ravendb_client::documents::operations::ai::agents::AiAgentConfiguration;
    use ravendb_client::documents::operations::ai::{
        AiConnectionString, AiModelType, OpenAiSettings,
    };
    use ravendb_client::documents::operations::connection_strings::PutConnectionStringOperation;

    let fixture = fixture()?;
    let store = &fixture.store;
    store.maintenance().send(PutConnectionStringOperation::new(
        AiConnectionString::new("ai-agents", AiModelType::Chat)
            .with_identifier("openai-test")
            .with_open_ai(OpenAiSettings::new(
                "test-api-key",
                "https://api.openai.example",
                "gpt-test",
            )),
    ))?;
    let mut agent = AiAgentConfiguration::new("TestAgent", "ai-agents", "You answer questions.");
    agent.sample_object = Some(r#"{"answer":"text"}"#.to_owned());
    let created = store.ai().create_agent(agent)?;
    let identifier = created.identifier.expect("an identifier");
    let stored = store.ai().agent(&identifier)?.expect("the agent");
    assert_eq!(stored.name.as_deref(), Some("TestAgent"));

    #[derive(Serialize)]
    struct Answer {
        text: String,
    }
    let typed = store.ai().create_agent_with_sample(
        AiAgentConfiguration::new("Typed", "ai-agents", "Answer."),
        &Answer {
            text: "text".to_owned(),
        },
    )?;
    assert_eq!(store.ai().agents()?.ai_agents.len(), 2);
    store.ai().delete_agent(&identifier)?;
    let left = store
        .ai()
        .for_database(store.database().unwrap())
        .agents()?;
    assert_eq!(left.ai_agents.len(), 1);
    assert_eq!(left.ai_agents[0].identifier, typed.identifier);
    Ok(())
}

// Node PutAttachmentOperationRemoteTest.ts "can put attachment with StoreAttachmentParameters"
// through the session, and remote parameters on bulk-insert attachments.
// Needs a license: an unlicensed server refuses remote attachments.
#[cfg(feature = "licensed-tests")]
#[test]
#[ignore = "requires a RavenDB server"]
fn remote_attachment_parameters() -> TestResult {
    use chrono::{SubsecRound, Utc};
    use ravendb_client::documents::attachments::{
        RemoteAttachmentsConfiguration, RemoteAttachmentsDestinationConfiguration,
        RemoteAttachmentsS3Settings,
    };
    use ravendb_client::documents::operations::attachments::remote::ConfigureRemoteAttachmentsOperation;
    use ravendb_client::documents::operations::attachments::{
        GetAttachmentOperation, RemoteAttachmentParameters, StoreAttachmentParameters,
    };

    let fixture = fixture()?;
    let store = &fixture.store;
    let identifier = "S3-Test";
    store
        .maintenance()
        .send(ConfigureRemoteAttachmentsOperation::new(
            RemoteAttachmentsConfiguration::new().with_destination(
                identifier,
                RemoteAttachmentsDestinationConfiguration::s3(
                    RemoteAttachmentsS3Settings::new("test-bucket")
                        .credentials("test-access-key", "test-secret-key")
                        .region("us-east-1"),
                ),
            ),
        )?)?;
    store_users(store, &[("users/1", "John", 3)])?;
    // An hour ahead, so nothing is uploaded.
    let at = Utc::now().trunc_subsecs(0) + chrono::Duration::hours(1);

    let mut session = store.open_session()?;
    session.advanced().attachments().store_with_parameters(
        "users/1",
        StoreAttachmentParameters::new("doc.pdf", vec![4, 5, 6])?
            .content_type("application/pdf")
            .remote_parameters(RemoteAttachmentParameters::new(identifier, at)?),
    )?;
    session.save_changes()?;

    let mut bulk_insert = store.bulk_insert()?;
    bulk_insert
        .attachments_for("users/1")?
        .store("bulk.bin", vec![1, 2, 3])
        .remote_parameters(RemoteAttachmentParameters::new(identifier, at)?)
        .wait()?;
    bulk_insert.finish()?;

    for name in ["doc.pdf", "bulk.bin"] {
        let attachment = store
            .operations()
            .send(GetAttachmentOperation::new("users/1", name))?
            .expect("the attachment");
        let parameters = attachment
            .details
            .remote_parameters
            .as_ref()
            .expect("remote parameters");
        assert_eq!(
            (parameters.identifier.as_str(), parameters.at),
            (identifier, at)
        );
    }
    Ok(())
}
