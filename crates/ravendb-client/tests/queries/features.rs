//! Query features: timings, explanations, highlighting, compare exchange values, `in`,
//! regular expressions, includes, filters, outputs and time series. Ported from the Node.js
//! client's tests (MIT) where they exist; each test names its source.

use crate::common::{TestResult, User, database, store_all, wait_for_indexing};
use chrono::{DateTime, Duration, TimeZone, Utc};
use ravendb_client::documents::conventions::DocumentConventions;
use ravendb_client::documents::indexes::{
    FieldIndexing, FieldStorage, FieldTermVector, IndexCreationTask, IndexDefinition,
    SearchEngineType,
};
use ravendb_client::documents::operations::compare_exchange::PutCompareExchangeValueOperation;
use ravendb_client::documents::operations::time_series::{
    AppendOperation, TimeSeriesBatchOperation, TimeSeriesOperation,
};
use ravendb_client::documents::queries::explanation::{ExplanationOptions, Explanations};
use ravendb_client::documents::queries::highlighting::{HighlightingOptions, Highlightings};
use ravendb_client::documents::queries::time_series::{
    TimeSeriesAggregationResult, TimeSeriesRawResult,
};
use ravendb_client::documents::queries::timings::QueryTimings;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration as StdDuration;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Company {
    #[serde(default)]
    id: Option<String>,
    name: String,
}

#[derive(Default)]
struct CompanyIndex;

impl IndexCreationTask for CompanyIndex {
    fn index_name(&self) -> String {
        "CompanyIndex".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from c in docs.Companies select new { c.Name }")
            .build()
    }
}

// Port of RavenDB_9587.ts "timingsShouldWork" and "queryPlan".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn timings() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_all(
        &store,
        [
            (
                "companies/1".to_owned(),
                Company {
                    id: None,
                    name: "CF".into(),
                },
            ),
            (
                "companies/2".to_owned(),
                Company {
                    id: None,
                    name: "HR".into(),
                },
            ),
        ],
    )
    .await?;
    let mut session = store.open_session()?;
    let mut timings = QueryTimings::default();
    let companies = session
        .query_collection::<Company>("companies")
        .timings(&mut timings)
        .where_not_equals("Name", "HR")
        .await?;
    assert_eq!(companies.len(), 1);
    assert!(timings.duration_in_ms > 0);
    assert!(timings.timings.as_ref().is_some_and(|t| !t.is_empty()));

    CompanyIndex.execute(&store).await?;
    wait_for_indexing(&store).await?;
    let mut timings = QueryTimings::default();
    session
        .query_index_type::<CompanyIndex, Company>()
        .timings(&mut timings)
        .where_not_equals("Name", "HR")
        .await?;
    assert!(timings.duration_in_ms >= 0);
    assert!(timings.query_plan.is_some());
    Ok(())
}

/// Explanations come from Lucene: Corax, the default engine of RavenDB 7, has none.
#[derive(Default)]
struct CompaniesSearchIndex;

impl IndexCreationTask for CompaniesSearchIndex {
    fn index_name(&self) -> String {
        "CompaniesSearchIndex".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from c in docs.Companies select new { c.Name }")
            .index("Name", FieldIndexing::Search)
            .search_engine_type(SearchEngineType::Lucene)
            .build()
    }
}

#[derive(Default)]
struct CompaniesByNameIndex;

impl IndexCreationTask for CompaniesByNameIndex {
    fn index_name(&self) -> String {
        "CompaniesByNameIndex".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from c in docs.Companies select new { Key = c.Name, Count = 1 }")
            .reduce("from r in results group r by r.Key into g select new { Key = g.Key, Count = g.Sum(x => x.Count) }")
            .store("Key", FieldStorage::Yes)
            .search_engine_type(SearchEngineType::Lucene)
            .build()
    }

    fn is_map_reduce(&self) -> bool {
        true
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct KeyAndCount {
    key: String,
    count: i32,
}

// Port of RavenDB_9745.ts "explain". The Node.js test searches the collection (an auto
// index); here a static Lucene index stands in, since RavenDB 7 builds auto indexes with Corax.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn explanations() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    CompaniesByNameIndex.execute(&store).await?;
    CompaniesSearchIndex.execute(&store).await?;
    store_all(
        &store,
        ["Micro", "Microsoft", "Google"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                (
                    format!("companies/{}", i + 1),
                    Company {
                        id: None,
                        name: name.into(),
                    },
                )
            }),
    )
    .await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let mut explanations = Explanations::default();
    let companies = session
        .advanced()
        .document_query::<Company>(Some("CompaniesSearchIndex"), None, false)
        .include_explanations(&mut explanations)
        .search("Name", "Micro*")
        .await?;
    assert_eq!(companies.len(), 2);
    for company in &companies {
        let id = company.id().expect("an id");
        assert!(
            explanations
                .explanations(&id)
                .is_some_and(|e| !e.is_empty())
        );
    }
    assert!(explanations.explanations("companies/404").is_none());

    let mut explanations = Explanations::default();
    let options = ExplanationOptions::new().group_key("Key");
    let results = session
        .query_index_type::<CompaniesByNameIndex, Value>()
        .include_explanations_with(&options, &mut explanations)
        .select_fields::<KeyAndCount>(["Key", "Count"])
        .await?;
    assert_eq!(results.len(), 3);
    for result in &results {
        assert_eq!(result.count, 1);
        assert!(explanations.explanations(&result.key).is_some());
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "camelCase")]
struct EventsItem {
    #[serde(default)]
    id: Option<String>,
    title: String,
    slug: String,
    content: String,
}

#[derive(Default)]
struct ContentSearchIndex;

impl IndexCreationTask for ContentSearchIndex {
    fn index_name(&self) -> String {
        "ContentSearchIndex".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        let mut builder = IndexDefinition::builder(self.index_name()).map(
            "docs.EventsItems.Select(doc => new {\n    doc = doc,\n    slug = Id(doc).ToString().Substring(Id(doc).ToString().IndexOf('/') + 1)\n}).Select(this0 => new {\n    slug = this0.slug,\n    title = this0.doc.title,\n    content = this0.doc.content\n})",
        );
        for field in ["slug", "title", "content"] {
            builder = builder
                .index(field, FieldIndexing::Search)
                .store(field, FieldStorage::Yes)
                .term_vector(field, FieldTermVector::WithPositionsAndOffsets);
        }
        // The fragments below are Lucene's.
        builder.search_engine_type(SearchEngineType::Lucene).build()
    }
}

// Port of HighlightsTest.ts "searchWithHighlights".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn highlighting() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let item = EventsItem {
        id: None,
        slug: "ravendb-indexes-explained".into(),
        title: "RavenDB indexes explained".into(),
        content: "Itamar Syn-Hershko: Afraid of Map/Reduce? In this session, core RavenDB developer Itamar Syn-Hershko will walk through the RavenDB indexing process, grok it and much more.".into(),
    };
    store_all(&store, [("eventsItems/1".to_owned(), item)]).await?;
    ContentSearchIndex.execute(&store).await?;
    wait_for_indexing(&store).await?;

    let options = HighlightingOptions::new()
        .pre_tags(["<span style='background: yellow'>"])
        .post_tags(["</span>"]);
    let mut title = Highlightings::default();
    let mut slug = Highlightings::default();
    let mut content = Highlightings::default();
    let mut session = store.open_session()?;
    let results = session
        .query_index_type::<ContentSearchIndex, EventsItem>()
        .wait_for_non_stale_results(None)
        .highlight_with("title", 128, 2, &options, &mut title)
        .highlight_with("slug", 128, 2, &options, &mut slug)
        .highlight_with("content", 128, 2, &options, &mut content)
        .search("slug", "session")
        .boost(15.0)
        .search("title", "session")
        .boost(12.0)
        .search("content", "session")
        .await?;
    assert!(!results.is_empty());
    assert_eq!(title.field_name(), "title");
    assert!(title.fragments("eventsItems/1").is_empty());
    assert_eq!(slug.field_name(), "slug");
    assert!(slug.fragments("eventsItems/1").is_empty());
    assert_eq!(content.field_name(), "content");
    let fragments = content.fragments("eventsItems/1");
    assert_eq!(fragments.len(), 1);
    assert!(fragments[0].contains("<span style='background: yellow'>session</span>"));
    Ok(())
}

// Port of QueriesWithCustomFunctionsTests.ts "query cmpxchg where".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn compare_exchange_values_in_where() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    for (key, value) in [
        ("Hera", "Zeus"),
        ("Gaya", "Uranus"),
        ("Jerry@gmail.com", "users/2"),
        ("Zeus@gmail.com", "users/1"),
    ] {
        store
            .operations()
            .send(PutCompareExchangeValueOperation::new(
                key,
                value.to_owned(),
                0,
            ))
            .await?;
    }
    let mut zeus = User::new("Zeus", 0);
    zeus.last_name = Some("Jerry".into());
    store_all(
        &store,
        [
            ("users/2".to_owned(), User::new("Jerry", 0)),
            ("users/1".to_owned(), zeus),
        ],
    )
    .await?;

    let mut session = store.open_session()?;
    let query = session
        .query::<User>()
        .where_equals_method("Name", CmpXchg::value("Hera"))
        .where_equals_method("LastName", CmpXchg::value("Tom"));
    assert_eq!(
        query.index_query()?.query,
        "from 'Users' where Name = cmpxchg($p0) and LastName = cmpxchg($p1)"
    );
    drop(query);
    // RavenDB 7.2 matches nothing against a missing compare exchange value ("Tom"), where the
    // Node.js test expects Zeus, so only the first condition runs.
    let users = session
        .query::<User>()
        .where_equals_method("Name", CmpXchg::value("Hera"))
        .await?;
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].read().name, "Zeus");

    let users = session
        .query::<User>()
        .where_not_equals_method("Name", CmpXchg::value("Hera"))
        .await?;
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].read().name, "Jerry");

    let users = session
        .raw_query::<User>("from Users where Name = cmpxchg(\"Hera\")")
        .await?;
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].read().name, "Zeus");
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "camelCase")]
struct Foo {
    #[serde(default)]
    id: Option<String>,
    name: Option<String>,
    number: Option<i32>,
}

fn foo(name: Option<&str>, number: Option<i32>) -> Foo {
    Foo {
        id: None,
        name: name.map(str::to_owned),
        number,
    }
}

// Port of InQuery.ts "querying using in should yield distinct results", "can query null
// using in query" and "in query use analyzer during query building phase".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn in_queries() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    // Unlike the Node.js test's document, this one writes `number`, so it must not be null.
    store_all(&store, [("Foos/1".to_owned(), foo(Some("Bar"), Some(2)))]).await?;
    let mut session = store.open_session()?;
    session
        .query::<Foo>()
        // `Foo` is camelCase: its identity property is `id`, which selects `id()`.
        .where_in("id", ["Foos/1", "Foos/1", "Foos/1", "Foos/1"])
        .single()
        .await?;

    store_all(
        &store,
        [
            ("Foos/2".to_owned(), foo(None, None)),
            ("Foos/3".to_owned(), foo(Some(""), Some(1))),
        ],
    )
    .await?;
    for rql in [
        "from Foos where name in (0, null)",
        "from Foos where name in (null, 0)",
    ] {
        let found = session
            .raw_query::<Foo>(rql)
            .wait_for_non_stale_results(None)
            .no_tracking()
            .await?;
        assert_eq!(found.len(), 1, "{rql}");
    }
    let found = session
        .query::<Foo>()
        .where_in("name", [Some("0"), None])
        .no_tracking()
        .wait_for_non_stale_results(None)
        .await?;
    assert_eq!(found.len(), 1);
    let found = session
        .query::<Foo>()
        .where_in("name", [None, Some("0")])
        .no_tracking()
        .wait_for_non_stale_results(None)
        .await?;
    assert_eq!(found.len(), 1);
    let found = session
        .query::<Foo>()
        .where_in("number", [Some(0), None])
        .no_tracking()
        .wait_for_non_stale_results(None)
        .await?;
    assert_eq!(found.len(), 1);

    store_all(
        &store,
        [
            ("Foos/4".to_owned(), foo(Some("MaCiEj"), None)),
            ("Foos/5".to_owned(), foo(Some("Gracjan"), None)),
        ],
    )
    .await?;
    let found = session
        .query::<Foo>()
        .where_in("name", [Some("MACIEJ"), None])
        .wait_for_non_stale_results(None)
        .no_tracking()
        .await?;
    // Foos/2 (null name) and Foos/4.
    assert_eq!(found.len(), 2);
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "camelCase")]
struct RegexMe {
    #[serde(default)]
    id: Option<String>,
    text: String,
}

// Port of RegexQueryTest.ts "can do queries with regex from documentQuery", "queries with
// regex should work" and "queries with regex and escaped chars should work".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn regular_expressions() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let texts = [
        "I love dogs and cats",
        "I love cats",
        "I love dogs",
        "I love bats",
        "dogs love me",
        "cats love me",
    ];
    store_all(
        &store,
        texts.into_iter().enumerate().map(|(i, text)| {
            (
                format!("regexMes/{}", i + 1),
                RegexMe {
                    id: None,
                    text: text.into(),
                },
            )
        }),
    )
    .await?;
    let mut session = store.open_session()?;
    let query = session
        .query::<RegexMe>()
        .where_regex("text", "^[a-z ]{2,4}love");
    let index_query = query.index_query()?;
    assert_eq!(index_query.query, "from 'RegexMes' where regex(text, $p0)");
    assert_eq!(
        index_query
            .query_parameters
            .as_ref()
            .and_then(|p| p.iter().find(|(k, _)| k == "p0"))
            .map(|(_, v)| v.clone()),
        Some(Value::from("^[a-z ]{2,4}love"))
    );
    assert_eq!(query.await?.len(), 4);

    let found = session
        .raw_query::<RegexMe>("from RegexMes as r where Regex(r.text,\"^[a-z ]{2,4}love\")")
        .wait_for_non_stale_results(Some(StdDuration::from_secs(180)))
        .await?;
    assert_eq!(found.len(), 4);
    let found = session
        .raw_query::<RegexMe>(
            "from RegexMes as r where Regex(r.text,\"^(\\\\w+\\\\s+){4}\\\\w+$\")",
        )
        .wait_for_non_stale_results(Some(StdDuration::from_secs(180)))
        .await?;
    assert_eq!(found.len(), 1);
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Address {
    #[serde(default)]
    id: Option<String>,
    city: String,
}

// Includes in queries (C# AbstractDocumentQuery.Include, QueryOperation.Complete): the
// included documents land in the session, so loading them makes no request; a no-tracking
// session refuses includes.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn includes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            Address {
                id: None,
                city: "Torun".into(),
            },
            "addresses/1",
        )?;
        let mut user = User::new("John", 30);
        user.address_id = Some("addresses/1".into());
        session.store_with_id(user, "users/1")?;
        session.store_with_id(User::new("Jane", 31), "users/2")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let users = session
        .query::<User>()
        .include("AddressId")
        .order_by("Name")
        .await?;
    assert_eq!(users.len(), 2);
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert!(session.advanced().is_loaded("addresses/1"));
    let address = session
        .load::<Address>("addresses/1")
        .await?
        .expect("included");
    assert_eq!(address.read().city, "Torun");
    assert_eq!(session.advanced().number_of_requests(), 1);

    let mut session = store.open_session_with(SessionOptions::new().no_tracking(true))?;
    let error = session
        .query::<User>()
        .include("AddressId")
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    Ok(())
}

// Filters (C# Filter/IFilterFactory, RavenDB 5.4): conditions applied after the index
// query, with an optional scan limit.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn filters() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_all(
        &store,
        (1..=10).map(|i| {
            (
                format!("users/{i}"),
                User::new(if i % 2 == 0 { "Even" } else { "Odd" }, i),
            )
        }),
    )
    .await?;
    let mut session = store.open_session()?;
    let mut stats = QueryStatistics::default();
    let users = session
        .query::<User>()
        .statistics(&mut stats)
        .filter(|f| {
            f.equals("Name", "Even").and_also().greater_than("Age", 4);
        })
        .await?;
    let mut ages: Vec<i32> = users.iter().map(|u| u.read().age).collect();
    ages.sort_unstable();
    assert_eq!(ages, [6, 8, 10]);
    assert_eq!(stats.scanned_results, Some(10));

    let users = session
        .query::<User>()
        .order_by_with("Age", OrderingType::Long)
        .filter_with_limit(4, |f| {
            f.equals("Name", "Odd");
        })
        .await?;
    let ages: Vec<i32> = users.iter().map(|u| u.read().age).collect();
    assert_eq!(ages, [1, 3]);

    let raw = session
        .raw_query::<User>("from Users filter Age < $max")
        .add_parameter("max", 3)
        .await?;
    assert_eq!(raw.len(), 2);
    Ok(())
}

// Waiting for non-stale results, projections behavior and the query result (C#
// WaitForNonStaleResults, Projection, GetQueryResultAsync).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn wait_projection_behavior_and_query_result() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    CompanyIndex.execute(&store).await?;
    store_all(
        &store,
        [(
            "companies/1".to_owned(),
            Company {
                id: None,
                name: "CF".into(),
            },
        )],
    )
    .await?;
    let mut session = store.open_session()?;
    let mut stats = QueryStatistics::default();
    let companies = session
        .query_index_type::<CompanyIndex, Company>()
        .wait_for_non_stale_results(Some(StdDuration::from_secs(30)))
        .statistics(&mut stats)
        .await?;
    assert_eq!(companies.len(), 1);
    assert!(!stats.is_stale);
    assert_eq!(stats.index_name.as_deref(), Some("CompanyIndex"));

    // The index doesn't store Name: FromIndexOrThrow fails, FromDocument reads the document.
    let error = session
        .query_index_type::<CompanyIndex, Company>()
        .select_fields::<String>(["Name"])
        .projection(ProjectionBehavior::FromIndexOrThrow)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Name"), "{error}");
    let names = session
        .query_index_type::<CompanyIndex, Company>()
        .select_fields::<String>(["Name"])
        .projection(ProjectionBehavior::FromDocument)
        .await?;
    assert_eq!(names, ["CF"]);

    let result = session.query::<Company>().query_result().await?;
    assert_eq!(result.total_results, 1);
    assert_eq!(result.results.len(), 1);
    // A query without conditions reads the collection, not an index.
    assert!(result.index_name.is_some());
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Person {
    #[serde(default)]
    id: Option<String>,
    name: String,
    age: i32,
}

fn utc_today() -> DateTime<Utc> {
    let now = Utc::now();
    Utc.from_utc_datetime(&now.date_naive().and_hms_opt(0, 0, 0).expect("midnight"))
}

/// Port of the data of TimeSeriesDocumentQuery.ts: heart rates of `users/ayende` over two
/// months.
async fn heart_rates(store: &DocumentStore) -> Result<DateTime<Utc>> {
    let base = utc_today();
    store_all(
        store,
        [(
            "users/ayende".to_owned(),
            Person {
                id: None,
                name: "Oren".into(),
                age: 35,
            },
        )],
    )
    .await?;
    let next_month = |at: DateTime<Utc>| {
        at.checked_add_months(chrono::Months::new(1))
            .expect("a date")
    };
    let mut operation = TimeSeriesOperation::new("Heartrate");
    for (at, value, tag) in [
        (base + Duration::minutes(61), 59.0, "watches/fitbit"),
        (base + Duration::minutes(62), 79.0, "watches/apple"),
        (base + Duration::minutes(63), 69.0, "watches/fitbit"),
        (
            next_month(base + Duration::minutes(61)),
            159.0,
            "watches/apple",
        ),
        (
            next_month(base + Duration::minutes(62)),
            179.0,
            "watches/apple",
        ),
        (
            next_month(base + Duration::minutes(63)),
            169.0,
            "watches/fitbit",
        ),
    ] {
        operation.append(AppendOperation::new(at, [value]).with_tag(tag));
    }
    store
        .operations()
        .send(TimeSeriesBatchOperation::new("users/ayende", operation))
        .await?;
    Ok(base)
}

// Port of TimeSeriesDocumentQuery.ts "canQueryTimeSeriesUsingDocumentQuery" and
// "canQueryTimeSeriesRawValuesUsingDocumentQuery".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn time_series_projections() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let base = heart_rates(&store).await?;
    let end = base
        .checked_add_months(chrono::Months::new(3))
        .expect("a date");
    let mut session = store.open_session()?;

    let results = session
        .query::<Person>()
        .where_greater_than("Age", 21)
        .select_time_series::<TimeSeriesAggregationResult>(
            "from Heartrate between $start and $end\nwhere Tag = 'watches/fitbit'\ngroup by '1 month'\nselect min(), max(), avg()",
        )
        .add_parameter("start", ravendb_client::serde::format_date_time(&base))
        .add_parameter("end", ravendb_client::serde::format_date_time(&end))
        .await?;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].count, 3);
    let ranges = &results[0].results;
    assert_eq!(ranges.len(), 2);
    assert_eq!(ranges[0].max.as_deref(), Some(&[69.0][..]));
    assert_eq!(ranges[0].min.as_deref(), Some(&[59.0][..]));
    assert_eq!(ranges[0].average.as_deref(), Some(&[64.0][..]));
    assert_eq!(ranges[1].max.as_deref(), Some(&[169.0][..]));
    assert!(ranges[0].from < ranges[0].to);

    let results = session
        .query::<Person>()
        .where_greater_than("Age", 21)
        .select_time_series::<TimeSeriesRawResult>(
            "from Heartrate between $start and $end\nwhere Tag = 'watches/fitbit'",
        )
        .add_parameter("start", ravendb_client::serde::format_date_time(&base))
        .add_parameter("end", ravendb_client::serde::format_date_time(&end))
        .await?;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].count, 3);
    let values: Vec<f64> = results[0].results.iter().map(|e| e.values[0]).collect();
    assert_eq!(values, [59.0, 69.0, 169.0]);
    assert!(
        results[0]
            .results
            .iter()
            .all(|e| e.tag.as_deref() == Some("watches/fitbit"))
    );
    Ok(())
}

// QueryCommand sent directly (C# QueryCommand): the raw query result carries the documents
// and the index name. ExplainQueryCommand: port of IndexesFromClientTest.ts "can explain
// query".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn explain_and_query_commands() -> TestResult {
    use ravendb_client::documents::commands::{ExplainQueryCommand, QueryCommand};
    use ravendb_client::documents::queries::IndexQuery;

    let db = database().await?;
    let store = db.store()?;
    store_all(
        &store,
        [
            ("users/1".to_owned(), User::new("Fitzchak", 30)),
            ("users/2".to_owned(), User::new("Arek", 5)),
        ],
    )
    .await?;
    let executor = store.request_executor(None)?;

    let query = IndexQuery::new("from Users where Name = $name").with_parameter("name", "Arek")?;
    let mut command = QueryCommand::new(query, store.conventions().global_http_client_timeout())?;
    executor.execute(&mut command, None).await?;
    let result = command.into_result().expect("a query result");
    assert_eq!(result.results.len(), 1);
    let index = result.index_name.clone().expect("an index name");
    assert!(index.starts_with("Auto/Users"), "{index}");

    // A second query creates (or extends) the auto index.
    let mut session = store.open_session()?;
    session
        .query::<User>()
        .where_greater_than("Age", 10)
        .await?;

    let mut command = ExplainQueryCommand::new(&IndexQuery::new("from Users"))?;
    executor.execute(&mut command, None).await?;
    let explanations = command.into_result().expect("explanations");
    assert_eq!(explanations.len(), 1, "{explanations:?}");
    assert!(explanations[0].index.is_some());
    assert!(explanations[0].reason.is_some());
    Ok(())
}
