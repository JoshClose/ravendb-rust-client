//! Index definitions, index creation and the index operations against a live server.
//!
//! Ported from the Node.js client's tests (MIT): `test/Documents/Operations/
//! IndexesOperationsTests.ts`, `test/Ported/Indexing/IndexesFromClientTest.ts` and
//! `StaticIndexesFromClient.ts`, and, for the index kinds, `test/Ported/Indexing/
//! JavaScriptIndexTest.ts`, `Counters/BasicCountersIndexes_*Test.ts` and
//! `TimeSeries/BasicTimeSeriesIndexes_*Test.ts`. These tests predate the session and the
//! query builder, so results are checked through index statistics, terms and output
//! documents, and documents are written with raw commands; queries against indexes are
//! tested in `tests/queries`.

use ravendb_client::constants::documents::indexing::SIDE_BY_SIDE_INDEX_NAME_PREFIX;
use ravendb_client::documents::commands::GetDocumentsCommand;
use ravendb_client::documents::commands::batches::{
    CommandData, CountersBatchCommandData, PutCommandData, SingleNodeBatchCommand,
    TimeSeriesBatchCommandData,
};
use ravendb_client::documents::indexes::{
    FieldIndexing, FieldStorage, IndexCreation, IndexCreationTask, IndexDefinition,
    IndexDefinitionBuilder, IndexDeploymentMode, IndexLockMode, IndexPriority, IndexResetMode,
    IndexRunningStatus, IndexSourceType, IndexState, IndexType, SearchEngineType, counters,
    time_series,
};
use ravendb_client::documents::operations::GetStatisticsOperation;
use ravendb_client::documents::operations::counters::CounterOperation;
use ravendb_client::documents::operations::indexes::{
    DeleteIndexErrorsOperation, DeleteIndexOperation, DisableIndexOperation, EnableIndexOperation,
    GetIndexErrorsOperation, GetIndexNamesOperation, GetIndexOperation,
    GetIndexPerformanceStatisticsOperation, GetIndexStatisticsOperation, GetIndexesOperation,
    GetIndexesStatisticsOperation, GetIndexingStatusOperation, GetTermsOperation,
    IndexHasChangedOperation, PutIndexesOperation, ResetIndexOperation, SetIndexesLockOperation,
    SetIndexesPriorityOperation, StartIndexOperation, StartIndexingOperation, StopIndexOperation,
    StopIndexingOperation,
};
use ravendb_client::documents::operations::time_series::AppendOperation;
use ravendb_client::prelude::*;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

async fn put_documents(store: &DocumentStore, documents: Vec<(&str, Value)>) -> Result<()> {
    let commands: Vec<Box<dyn CommandData>> = documents
        .into_iter()
        .map(|(id, document)| -> Box<dyn CommandData> {
            Box::new(PutCommandData::new(id, None, &document).expect("a JSON document"))
        })
        .collect();
    let mut batch = SingleNodeBatchCommand::new(store.conventions(), commands);
    store
        .request_executor(None)?
        .execute(&mut batch, None)
        .await
}

fn user(name: &str, last_name: &str, age: i64) -> Value {
    json!({
        "Name": name,
        "LastName": last_name,
        "Age": age,
        "@metadata": { "@collection": "Users" }
    })
}

async fn put_users(store: &DocumentStore) -> Result<()> {
    put_documents(
        store,
        vec![
            ("users/1", user("Fitzchak", "Doe", 30)),
            ("users/2", user("Arek", "Doe", 25)),
        ],
    )
    .await
}

/// Port of the Node test driver's `waitForIndexing`: polls the database statistics until no
/// enabled index is stale or waiting to replace another (side by side), failing if an index
/// errored.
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
            panic!("index {} is in the error state", errored.name);
        }
        if indexes
            .iter()
            .all(|i| !i.is_stale && !i.name.starts_with(SIDE_BY_SIDE_INDEX_NAME_PREFIX))
        {
            return Ok(());
        }
        assert!(Instant::now() < deadline, "indexes still stale after 60s");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Polls `check` until it returns true.
async fn wait_until<F, Fut>(mut check: F) -> Result<()>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<bool>>,
{
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check().await? {
        assert!(Instant::now() < deadline, "condition not met after 30s");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

// The Node tests' `Users_ByName` / `UsersIndex`.
struct UsersByName;

impl IndexCreationTask for UsersByName {
    fn index_name(&self) -> String {
        "Users/ByName".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from u in docs.Users select new { u.Name, u.LastName }")
            .index("Name", FieldIndexing::Search)
            .store("Name", FieldStorage::Yes)
            .build()
    }
}

// The Node tests' `UsersIndexWithPascalCasedFields`, as a JavaScript index.
struct UsersByLastNameJs;

impl IndexCreationTask for UsersByLastNameJs {
    fn index_name(&self) -> String {
        "Users/ByLastNameJs".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("map('Users', u => ({ LastName: u.LastName }))")
            .build()
    }
}

// Node IndexesFromClientTest "can create indexes using index creation" and "can execute many
// indexes"; IndexesOperationsTests "can delete index" (which lists the names).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_indexes_using_index_creation() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    IndexCreation::create_indexes(&store, &[&UsersByName, &UsersByLastNameJs]).await?;
    put_users(&store).await?;
    wait_for_indexing(&store).await?;

    let names = store
        .maintenance()
        .send(GetIndexNamesOperation::new(0, 10))
        .await?;
    assert_eq!(names, ["Users/ByLastNameJs", "Users/ByName"]);
    let stats = store
        .maintenance()
        .send(GetIndexStatisticsOperation::new("Users/ByName"))
        .await?;
    assert_eq!(stats.entries_count, 2);
    // IndexCreation sets a Normal priority and state when the task doesn't.
    assert_eq!(stats.priority, IndexPriority::Normal);
    assert_eq!(stats.state, IndexState::Normal);

    store.execute_indexes(&[&UsersByName]).await?;
    UsersByLastNameJs.execute(&store).await?;
    store
        .execute_index(&UsersByName)
        .database(db.name())
        .await?;
    let names = store
        .maintenance()
        .send(GetIndexNamesOperation::new(0, 10))
        .await?;
    assert_eq!(names.len(), 2);

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Since 7.2, IndexCreation sends the indexes in one request and returns the server's error
// for an index that doesn't compile (C# IndexCreation.CreateIndexesAsync; checked here as the
// reference clients have no test).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn index_creation_reports_the_indexes_that_fail_to_compile() -> TestResult {
    struct Broken;

    impl IndexCreationTask for Broken {
        fn index_name(&self) -> String {
            "Users/Broken".into()
        }

        fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
            IndexDefinition::builder(self.index_name())
                .map("from u in docs.Users select new { u.Name")
                .build()
        }
    }

    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let error = IndexCreation::create_indexes(&store, &[&UsersByName, &Broken])
        .await
        .unwrap_err();
    assert!(matches!(error, Error::IndexCompilation { .. }), "{error:?}");
    assert!(error.to_string().contains("Users/Broken"), "{error}");

    // The request failed as a whole: no fallback creates the index that compiles.
    let names = store
        .maintenance()
        .send(GetIndexNamesOperation::new(0, 10))
        .await?;
    assert!(names.is_empty(), "{names:?}");

    // Nothing is sent for no indexes.
    IndexCreation::create_indexes(&store, &[]).await?;
    store.execute_indexes(&[]).await?;

    // A single broken index fails with the compilation error itself.
    let error = Broken.execute(&store).await.unwrap_err();
    assert!(matches!(error, Error::IndexCompilation { .. }), "{error:?}");

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Each kind of static index, checked through its statistics and terms.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_each_kind_of_index() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let now = chrono::Utc::now();

    let mut batch = SingleNodeBatchCommand::new(
        store.conventions(),
        vec![
            Box::new(PutCommandData::new(
                "users/1",
                None,
                &user("Fitzchak", "Doe", 30),
            )?),
            Box::new(PutCommandData::new(
                "users/2",
                None,
                &user("Arek", "Doe", 25),
            )?),
            Box::new(PutCommandData::new(
                "users/3",
                None,
                &user("Oren", "Eini", 40),
            )?),
            Box::new(PutCommandData::new(
                "companies/1",
                None,
                &json!({ "Name": "HR", "@metadata": { "@collection": "Companies" } }),
            )?),
            Box::new(CountersBatchCommandData::new(
                "companies/1",
                vec![
                    CounterOperation::increment("Likes", 7),
                    CounterOperation::increment("Heart Rate", 3),
                ],
            )?),
            Box::new(TimeSeriesBatchCommandData::new(
                "companies/1",
                "HeartRate",
                vec![
                    AppendOperation::new(now, vec![70.0]),
                    AppendOperation::new(now + chrono::Duration::minutes(1), vec![80.0]),
                ],
                Vec::new(),
            )?),
        ],
    );
    store
        .request_executor(None)?
        .execute(&mut batch, None)
        .await?;

    let likes = counters::query_source(Some("Companies"), Some("Likes"))?;
    let heart_rate = counters::query_source(Some("Companies"), Some("Heart Rate"))?;
    let series = time_series::query_source(Some("Companies"), Some("HeartRate"))?;
    let definitions = vec![
        // Map, C# query syntax.
        IndexDefinition::builder("Users/ByName")
            .map("from u in docs.Users select new { u.Name }")
            .build()?,
        // Multi-map, C# method syntax.
        IndexDefinition::builder("People/ByName")
            .map("docs.Users.Select(u => new { Name = u.Name })")
            .map("docs.Companies.Select(c => new { Name = c.Name })")
            .index("Name", FieldIndexing::Search)
            .build()?,
        // Map-reduce writing its results to a collection, with reference documents.
        IndexDefinition::builder("Users/CountByLastName")
            .map("from u in docs.Users select new { u.LastName, Count = 1 }")
            .reduce("from r in results group r by r.LastName into g select new { LastName = g.Key, Count = g.Sum(x => x.Count) }")
            .output_reduce_to_collection("LastNameCounts")
            .pattern_for_output_reduce_to_collection_references("counts/{LastName}")
            .pattern_references_collection_name("LastNameCountReferences")
            .build()?,
        // JavaScript map and map-reduce.
        IndexDefinition::builder("Users/ByNameJs")
            .map("map('Users', u => ({ Name: u.Name }))")
            .build()?,
        IndexDefinition::builder("Users/CountByLastNameJs")
            .map("map('Users', u => ({ LastName: u.LastName, Count: 1 }))")
            .reduce("groupBy(x => x.LastName).aggregate(g => ({ LastName: g.key, Count: g.values.reduce((a, v) => a + v.Count, 0) }))")
            .build()?,
        // Counters, C# and JavaScript, one counter and every counter of a collection.
        IndexDefinitionBuilder::for_counters("Companies/ByLikes")
            .map(format!("from c in {likes} select new {{ Likes = c.Value, Company = c.DocumentId }}"))
            .build()?,
        IndexDefinitionBuilder::for_counters("Companies/ByHeartRateCounter")
            .map(format!("from c in {heart_rate} select new {{ HeartRate = c.Value }}"))
            .build()?,
        IndexDefinitionBuilder::for_counters("Companies/ByCounterJs")
            .map("counters.map('Companies', function (counter) { return { Name: counter.Name, Value: counter.Value }; })")
            .build()?,
        // Time series, C# and JavaScript.
        IndexDefinitionBuilder::for_time_series("Companies/ByHeartRate")
            .map(format!("from ts in {series} from entry in ts.Entries select new {{ HeartBeat = entry.Values[0], Company = ts.DocumentId }}"))
            .build()?,
        IndexDefinitionBuilder::for_time_series("Companies/ByHeartRateJs")
            .map("timeSeries.map('Companies', 'HeartRate', function (ts) { return ts.Entries.map(entry => ({ HeartBeat: entry.Values[0] })); })")
            .build()?,
        // Lucene instead of the default engine.
        IndexDefinition::builder("Users/ByAgeLucene")
            .map("from u in docs.Users select new { u.Age }")
            .search_engine_type(SearchEngineType::Lucene)
            .build()?,
    ];
    let results = store
        .maintenance()
        .send(PutIndexesOperation::new(definitions))
        .await?;
    assert_eq!(results.len(), 11);
    wait_for_indexing(&store).await?;

    let expected = [
        (
            "Users/ByName",
            IndexType::Map,
            IndexSourceType::Documents,
            3,
        ),
        (
            "People/ByName",
            IndexType::Map,
            IndexSourceType::Documents,
            4,
        ),
        (
            "Users/CountByLastName",
            IndexType::MapReduce,
            IndexSourceType::Documents,
            2,
        ),
        (
            "Users/ByNameJs",
            IndexType::JavaScriptMap,
            IndexSourceType::Documents,
            3,
        ),
        (
            "Users/CountByLastNameJs",
            IndexType::JavaScriptMapReduce,
            IndexSourceType::Documents,
            2,
        ),
        (
            "Companies/ByLikes",
            IndexType::Map,
            IndexSourceType::Counters,
            1,
        ),
        (
            "Companies/ByHeartRateCounter",
            IndexType::Map,
            IndexSourceType::Counters,
            1,
        ),
        (
            "Companies/ByCounterJs",
            IndexType::JavaScriptMap,
            IndexSourceType::Counters,
            2,
        ),
        (
            "Companies/ByHeartRate",
            IndexType::Map,
            IndexSourceType::TimeSeries,
            2,
        ),
        (
            "Companies/ByHeartRateJs",
            IndexType::JavaScriptMap,
            IndexSourceType::TimeSeries,
            2,
        ),
        (
            "Users/ByAgeLucene",
            IndexType::Map,
            IndexSourceType::Documents,
            3,
        ),
    ];
    for (name, index_type, source_type, entries) in expected {
        let stats = store
            .maintenance()
            .send(GetIndexStatisticsOperation::new(name))
            .await?;
        assert_eq!(stats.index_type, index_type, "{name}");
        assert_eq!(stats.source_type, source_type, "{name}");
        assert_eq!(stats.entries_count, entries, "{name}");
        assert!(!stats.is_stale, "{name}");
        assert!(!stats.is_invalid_index(), "{name}");
    }
    let lucene = store
        .maintenance()
        .send(GetIndexStatisticsOperation::new("Users/ByAgeLucene"))
        .await?;
    assert_eq!(lucene.search_engine_type, SearchEngineType::Lucene);

    let terms = store
        .maintenance()
        .send(GetTermsOperation::new("People/ByName", "Name"))
        .await?;
    assert_eq!(terms, ["arek", "fitzchak", "hr", "oren"]);
    let terms = store
        .maintenance()
        .send(GetTermsOperation::new(
            "Users/CountByLastNameJs",
            "LastName",
        ))
        .await?;
    assert_eq!(terms, ["doe", "eini"]);
    let terms = store
        .maintenance()
        .send(GetTermsOperation::new("Companies/ByLikes", "Likes"))
        .await?;
    assert_eq!(terms, ["7"]);

    // The map-reduce results are written as documents, with reference documents.
    wait_until(|| async {
        let mut page = GetDocumentsCommand::page(0, 100);
        store
            .request_executor(None)?
            .execute(&mut page, None)
            .await?;
        let documents = page.into_result().map(|r| r.results).unwrap_or_default();
        let collection = |d: &Value| d["@metadata"]["@collection"].as_str().map(str::to_owned);
        let outputs = documents
            .iter()
            .filter(|d| collection(d).as_deref() == Some("LastNameCounts"))
            .count();
        let references = documents
            .iter()
            .filter(|d| collection(d).as_deref() == Some("LastNameCountReferences"))
            .count();
        Ok(outputs == 2 && references == 2)
    })
    .await?;

    // Definitions read back as they were put.
    let definition = store
        .maintenance()
        .send(GetIndexOperation::new("Users/CountByLastName"))
        .await?
        .expect("the index");
    assert_eq!(
        definition
            .pattern_for_output_reduce_to_collection_references
            .as_deref(),
        Some("counts/{LastName}")
    );
    assert_eq!(definition.index_type()?, IndexType::MapReduce);
    let definition = store
        .maintenance()
        .send(GetIndexOperation::new("Companies/ByLikes"))
        .await?
        .expect("the index");
    assert_eq!(definition.source_type()?, IndexSourceType::Counters);

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node StaticIndexesFromClient "can put and replace" and "can put replace and back to
// original"; IndexesOperationsTests "can tell if index changed".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_put_replace_and_tell_if_an_index_changed() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_users(&store).await?;

    let by_name = || {
        IndexDefinition::builder("Users_ByName")
            .map("from user in docs.Users select new { user.Name }")
            .build()
    };
    let by_age = || {
        IndexDefinition::builder("Users_ByName")
            .map("from user in docs.Users select new { user.Age }")
            .build()
    };

    store
        .maintenance()
        .send(PutIndexesOperation::new([by_name()?]))
        .await?;
    let output = store
        .maintenance()
        .send(GetIndexOperation::new("Users_ByName"))
        .await?
        .expect("the index");
    assert_eq!(output, by_name()?);
    assert!(
        !store
            .maintenance()
            .send(IndexHasChangedOperation::new(by_name()?))
            .await?
    );
    assert!(
        store
            .maintenance()
            .send(IndexHasChangedOperation::new(by_age()?))
            .await?
    );

    store
        .maintenance()
        .send(PutIndexesOperation::new([by_age()?]))
        .await?;
    wait_for_indexing(&store).await?;
    let output = store
        .maintenance()
        .send(GetIndexOperation::new("Users_ByName"))
        .await?
        .expect("the index");
    assert_eq!(output.name, "Users_ByName");
    assert_eq!(output, by_age()?);

    // Replace and back to the original while indexing is stopped.
    store
        .maintenance()
        .send(StopIndexingOperation::new())
        .await?;
    store
        .maintenance()
        .send(PutIndexesOperation::new([by_name()?]))
        .await?;
    store
        .maintenance()
        .send(PutIndexesOperation::new([by_age()?]))
        .await?;
    store
        .maintenance()
        .send(StartIndexingOperation::new())
        .await?;
    wait_for_indexing(&store).await?;
    let output = store
        .maintenance()
        .send(GetIndexOperation::new("Users_ByName"))
        .await?
        .expect("the index");
    assert_eq!(output, by_age()?);

    // A name that doesn't exist.
    assert!(
        store
            .maintenance()
            .send(GetIndexOperation::new("Nope"))
            .await?
            .is_none()
    );
    assert!(
        store
            .maintenance()
            .send(IndexHasChangedOperation::new(
                IndexDefinition::builder("Nope")
                    .map("from u in docs.Users select u")
                    .build()?
            ))
            .await?
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node IndexesFromClientTest "can stop and start"; IndexesOperationsTests "can disable and
// enable index", "can stop/start indexing" and "can stop/start index".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_stop_start_disable_and_enable() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    UsersByName.execute(&store).await?;
    let maintenance = store.maintenance();

    let status = maintenance.send(GetIndexingStatusOperation::new()).await?;
    assert_eq!(status.status, IndexRunningStatus::Running);
    assert_eq!(status.indexes.len(), 1);
    assert_eq!(status.indexes[0].status, IndexRunningStatus::Running);

    maintenance.send(StopIndexingOperation::new()).await?;
    let status = maintenance.send(GetIndexingStatusOperation::new()).await?;
    assert_eq!(status.status, IndexRunningStatus::Paused);
    assert_eq!(status.indexes[0].status, IndexRunningStatus::Paused);

    maintenance.send(StartIndexingOperation::new()).await?;
    let status = maintenance.send(GetIndexingStatusOperation::new()).await?;
    assert_eq!(status.status, IndexRunningStatus::Running);
    assert_eq!(status.indexes[0].status, IndexRunningStatus::Running);

    maintenance
        .send(StopIndexOperation::new("Users/ByName"))
        .await?;
    let status = maintenance.send(GetIndexingStatusOperation::new()).await?;
    assert_eq!(status.status, IndexRunningStatus::Running);
    assert_eq!(status.indexes[0].status, IndexRunningStatus::Paused);
    maintenance
        .send(StartIndexOperation::new("Users/ByName"))
        .await?;
    let status = maintenance.send(GetIndexingStatusOperation::new()).await?;
    assert_eq!(status.indexes[0].status, IndexRunningStatus::Running);

    maintenance
        .send(DisableIndexOperation::new("Users/ByName"))
        .await?;
    let status = maintenance.send(GetIndexingStatusOperation::new()).await?;
    assert_eq!(status.indexes[0].status, IndexRunningStatus::Disabled);
    maintenance
        .send(EnableIndexOperation::new("Users/ByName"))
        .await?;
    let status = maintenance.send(GetIndexingStatusOperation::new()).await?;
    assert_eq!(status.status, IndexRunningStatus::Running);
    assert_eq!(status.indexes[0].status, IndexRunningStatus::Running);

    // Cluster-wide, the state is stored in the definition.
    maintenance
        .send(DisableIndexOperation::new("Users/ByName").cluster_wide(true))
        .await?;
    wait_until(|| async {
        let stats = maintenance
            .send(GetIndexStatisticsOperation::new("Users/ByName"))
            .await?;
        Ok(stats.state == IndexState::Disabled)
    })
    .await?;
    let definition = maintenance
        .send(GetIndexOperation::new("Users/ByName"))
        .await?
        .expect("the index");
    assert_eq!(definition.state, Some(IndexState::Disabled));
    maintenance
        .send(EnableIndexOperation::new("Users/ByName").cluster_wide(true))
        .await?;
    wait_until(|| async {
        let stats = maintenance
            .send(GetIndexStatisticsOperation::new("Users/ByName"))
            .await?;
        Ok(stats.state == IndexState::Normal)
    })
    .await?;

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node IndexesFromClientTest "can set lock mode and priority"; IndexesOperationsTests "can set
// index lock mode" and "can set index priority" (single and multiple indexes).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_set_lock_mode_and_priority() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let maintenance = store.maintenance();
    UsersByName.execute(&store).await?;
    UsersByLastNameJs.execute(&store).await?;

    let stats = maintenance
        .send(GetIndexStatisticsOperation::new("Users/ByName"))
        .await?;
    assert_eq!(stats.lock_mode, IndexLockMode::Unlock);
    assert_eq!(stats.priority, IndexPriority::Normal);

    maintenance
        .send(SetIndexesLockOperation::new(
            "Users/ByName",
            IndexLockMode::LockedIgnore,
        ))
        .await?;
    maintenance
        .send(SetIndexesPriorityOperation::new(
            "Users/ByName",
            IndexPriority::Low,
        ))
        .await?;
    let stats = maintenance
        .send(GetIndexStatisticsOperation::new("Users/ByName"))
        .await?;
    assert_eq!(stats.lock_mode, IndexLockMode::LockedIgnore);
    assert_eq!(stats.priority, IndexPriority::Low);

    let both = ["Users/ByName", "Users/ByLastNameJs"];
    maintenance
        .send(SetIndexesLockOperation::for_indexes(
            both,
            IndexLockMode::LockedError,
        ))
        .await?;
    maintenance
        .send(SetIndexesPriorityOperation::for_indexes(
            both,
            IndexPriority::High,
        ))
        .await?;
    for name in both {
        let definition = maintenance
            .send(GetIndexOperation::new(name))
            .await?
            .expect("the index");
        assert_eq!(definition.lock_mode, Some(IndexLockMode::LockedError));
        assert_eq!(definition.priority, Some(IndexPriority::High));
    }

    // A locked index refuses changes.
    let changed = IndexDefinition::builder("Users/ByName")
        .map("from u in docs.Users select new { u.Age }")
        .build()?;
    let error = maintenance
        .send(PutIndexesOperation::new([changed]))
        .await
        .unwrap_err();
    assert!(error.is_raven(), "{error:?}");

    // Auto indexes can't be locked.
    let error = maintenance
        .send(SetIndexesLockOperation::new(
            "Auto/Users/ByName",
            IndexLockMode::Unlock,
        ))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }));

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node IndexesOperationsTests "can get indexes", "can get indexes stats", "can get index
// statistics", "can get terms", "can get index with Pascal-cased fields"; IndexesFromClientTest
// "can get terms" and "can get index names".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_indexes_statistics_and_terms() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let maintenance = store.maintenance();
    UsersByName.execute(&store).await?;
    put_users(&store).await?;
    wait_for_indexing(&store).await?;

    let definitions = maintenance.send(GetIndexesOperation::new(0, 10)).await?;
    assert_eq!(definitions.len(), 1);
    assert_eq!(definitions[0].maps.len(), 1);
    assert_eq!(
        definitions[0].fields["Name"].indexing,
        Some(FieldIndexing::Search)
    );
    assert!(!definitions[0].fields.contains_key("name"));

    let all_stats = maintenance
        .send(GetIndexesStatisticsOperation::new())
        .await?;
    assert_eq!(all_stats.len(), 1);
    assert_eq!(all_stats[0].collections.as_ref().map(|c| c.len()), Some(1));

    let stats = maintenance
        .send(GetIndexStatisticsOperation::new("Users/ByName"))
        .await?;
    assert_eq!(stats.entries_count, 2);
    assert_eq!(stats.map_errors, 0);
    assert!(stats.created_timestamp.is_some());
    assert_eq!(stats.collections.as_ref().unwrap()["Users"].document_lag, 0);

    let terms = maintenance
        .send(GetTermsOperation::new("Users/ByName", "Name").page_size(128))
        .await?;
    assert_eq!(terms, ["arek", "fitzchak"]);
    let terms = maintenance
        .send(GetTermsOperation::new("Users/ByName", "Name").from_value("arek"))
        .await?;
    assert_eq!(terms, ["fitzchak"]);

    // A missing index: the server answers 404, which C# reports as an invalid response.
    let error = maintenance
        .send(GetIndexStatisticsOperation::new("Nope"))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidData { .. }), "{error:?}");

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node IndexesFromClientTest "can reset" and "can delete index".
//
// Node compares the index's last indexing time before and after the reset. That only works
// while the server's clock moves forward, and a container's wall clock can step backwards:
// Docker Desktop on Windows corrects its VM's clock that way every 30 seconds, by more than a
// second. A reset replaces the index with a new one, so this test watches the index's creation
// timestamp change instead, which holds whatever the clock does.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_reset_and_delete() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let maintenance = store.maintenance();
    put_users(&store).await?;
    store.execute_index(&UsersByName).await?;
    wait_for_indexing(&store).await?;

    let created = || async {
        let stats = maintenance
            .send(GetIndexStatisticsOperation::new("Users/ByName"))
            .await?;
        Ok::<_, Error>(stats.created_timestamp.expect("created"))
    };
    let mut last_created = created().await?;

    let resets = [
        ResetIndexOperation::new("Users/ByName"),
        ResetIndexOperation::with_mode("Users/ByName", IndexResetMode::InPlace),
        ResetIndexOperation::with_mode("Users/ByName", IndexResetMode::SideBySide),
    ];
    for reset in resets {
        maintenance.send(reset).await?;
        // The new index is there (side by side: it has replaced the old one) ...
        wait_until(|| async {
            let names = maintenance.send(GetIndexNamesOperation::new(0, 10)).await?;
            Ok(names == ["Users/ByName"] && created().await? != last_created)
        })
        .await?;
        last_created = created().await?;
        // ... and it indexes the documents again.
        wait_for_indexing(&store).await?;
        let stats = maintenance
            .send(GetIndexStatisticsOperation::new("Users/ByName"))
            .await?;
        assert_eq!(stats.entries_count, 2);
        // The server commits an indexing batch (its entries and how far it got, which ends the
        // staleness) and only then records the batch's indexing time, in a second transaction.
        // A new index can be up to date for a moment before it has an indexing time.
        wait_until(|| async {
            let stats = maintenance
                .send(GetIndexStatisticsOperation::new("Users/ByName"))
                .await?;
            Ok(stats.last_indexing_time.is_some())
        })
        .await?;
    }

    maintenance
        .send(DeleteIndexOperation::new("Users/ByName"))
        .await?;
    let statistics = maintenance.send(GetStatisticsOperation::new()).await?;
    assert!(statistics.indexes.is_empty());

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node IndexesOperationsTests "can list errors"; clearing them (C# DeleteIndexErrorsOperation).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_list_and_delete_errors() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let maintenance = store.maintenance();
    let failing = IndexDefinition::builder("Users/Failing")
        .map("from u in docs.Users select new { Result = 10 / u.Age }")
        .build()?;
    maintenance
        .send(PutIndexesOperation::new([failing]))
        .await?;
    put_documents(&store, vec![("users/1", user("Zero", "Doe", 0))]).await?;

    // Every attempt failed, so after recording the error the server puts the index in the error
    // state. It changes the state under the index's lock, and while that lock is taken it answers
    // a request for the index's errors, or its statistics, without waiting: with no errors, and
    // with statistics that lack what it reads from storage, such as the error count. Statistics
    // that have both the error state and the error count were read after the change finished.
    wait_until(|| async {
        let stats = maintenance
            .send(GetIndexStatisticsOperation::new("Users/Failing"))
            .await?;
        Ok(stats.state == IndexState::Error && stats.map_errors == 1)
    })
    .await?;
    let errors = maintenance.send(GetIndexErrorsOperation::new()).await?;
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].errors.len(), 1);
    let errors = maintenance
        .send(GetIndexErrorsOperation::for_indexes(["Users/Failing"]))
        .await?;
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].name.as_deref(), Some("Users/Failing"));
    let error = &errors[0].errors[0];
    assert_eq!(error.document.as_deref(), Some("users/1"));
    assert_eq!(error.action.as_deref(), Some("Map"));
    assert!(
        error
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("DivideByZero"),
        "{error}"
    );

    // Errors of a missing index.
    let error = maintenance
        .send(GetIndexErrorsOperation::for_indexes(["Nope"]))
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::IndexDoesNotExist { .. }),
        "{error:?}"
    );

    maintenance
        .send(DeleteIndexErrorsOperation::for_indexes(["Users/Failing"]))
        .await?;
    let errors = maintenance.send(GetIndexErrorsOperation::new()).await?;
    assert!(errors[0].errors.is_empty());
    maintenance.send(DeleteIndexErrorsOperation::new()).await?;

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node IndexesFromClientTest "can get performance statistics" (with static indexes instead
// of the auto indexes of queries).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_performance_statistics() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let maintenance = store.maintenance();
    put_users(&store).await?;
    store
        .execute_indexes(&[&UsersByName, &UsersByLastNameJs])
        .await?;
    wait_for_indexing(&store).await?;

    let mut stats = maintenance
        .send(GetIndexPerformanceStatisticsOperation::new())
        .await?;
    stats.sort_by_key(|s| s.name.clone());
    assert_eq!(stats.len(), 2);
    assert_eq!(stats[0].name.as_deref(), Some("Users/ByLastNameJs"));
    assert_eq!(stats[1].name.as_deref(), Some("Users/ByName"));
    let performance = &stats[1].performance[0];
    assert!(performance.stats.started.is_some());
    assert!(performance.stats.input_count >= 0);
    assert!(
        !performance
            .details
            .as_ref()
            .expect("details")
            .operations
            .is_empty()
    );

    let stats = maintenance
        .send(GetIndexPerformanceStatisticsOperation::for_indexes([
            "Users/ByName",
        ]))
        .await?;
    assert_eq!(stats.len(), 1);
    assert!(!stats[0].performance.is_empty());

    store.close().await;
    db.delete().await?;
    Ok(())
}

// The settings of a task (C# AbstractIndexCreationTask.ExecuteAsync) reach the server.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn task_settings_are_deployed() -> TestResult {
    struct Configured;

    impl IndexCreationTask for Configured {
        fn index_name(&self) -> String {
            "Users/Configured".into()
        }

        fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
            IndexDefinition::builder(self.index_name())
                .map("from u in docs.Users select new { u.Name, u.Age }")
                .store_all_fields(FieldStorage::Yes)
                .configuration("Indexing.MapBatchSize", "128")
                .additional_source("Helper", "namespace Helpers { public static class Helper { public static string Upper(string s) => s?.ToUpper(); } }")
                .build()
        }

        fn priority(&self) -> Option<IndexPriority> {
            Some(IndexPriority::High)
        }

        fn lock_mode(&self) -> Option<IndexLockMode> {
            Some(IndexLockMode::LockedIgnore)
        }

        fn deployment_mode(&self) -> Option<IndexDeploymentMode> {
            Some(IndexDeploymentMode::Rolling)
        }

        fn search_engine_type(&self) -> Option<SearchEngineType> {
            Some(SearchEngineType::Lucene)
        }
    }

    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    Configured.execute(&store).await?;

    let definition = store
        .maintenance()
        .send(GetIndexOperation::new("Users/Configured"))
        .await?
        .expect("the index");
    assert_eq!(definition.priority, Some(IndexPriority::High));
    assert_eq!(definition.lock_mode, Some(IndexLockMode::LockedIgnore));
    assert_eq!(
        definition.deployment_mode,
        Some(IndexDeploymentMode::Rolling)
    );
    assert_eq!(
        definition
            .configuration
            .value("Indexing.Static.SearchEngineType"),
        Some("Lucene")
    );
    assert_eq!(
        definition.configuration.value("Indexing.MapBatchSize"),
        Some("128")
    );
    assert!(definition.additional_sources.contains_key("Helper"));
    assert_eq!(
        definition.fields[ravendb_client::constants::documents::indexing::fields::ALL_FIELDS]
            .storage,
        Some(FieldStorage::Yes)
    );

    let stats = store
        .maintenance()
        .send(GetIndexStatisticsOperation::new("Users/Configured"))
        .await?;
    assert_eq!(stats.search_engine_type, SearchEngineType::Lucene);

    store.close().await;
    db.delete().await?;
    Ok(())
}

// 7.2: vector fields. A Corax index with a quantized and a plain vector field, as the Python
// client's test_ravenDB_22076.py (MIT) deploys them; the server's definition reads back with
// the same options, and every document is indexed. (Vector search queries come with Phase 3.)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_deploy_vector_fields() -> TestResult {
    use ravendb_client::documents::indexes::vector::{
        VectorEmbeddingType, VectorOptions, VectorOptionsFactory,
    };

    struct DtosByVector;

    impl IndexCreationTask for DtosByVector {
        fn index_name(&self) -> String {
            "Dtos/ByVector".into()
        }

        fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
            IndexDefinition::builder(self.index_name())
                .map("from d in docs.Dtos select new { Singles = CreateVector(d.Singles), Quantized = CreateVector(d.Singles), Plain = CreateVector(d.Singles) }")
                .vector("Singles", VectorOptionsFactory::new().dimensions(Some(3)))
                .vector(
                    "Quantized",
                    VectorOptionsFactory::new()
                        .destination_embedding(VectorEmbeddingType::Int8)?
                        .number_of_edges(8)
                        .number_of_candidates(16),
                )
                .vector("Plain", VectorOptions::new())
                .build()
        }

        fn search_engine_type(&self) -> Option<SearchEngineType> {
            Some(SearchEngineType::Corax)
        }
    }

    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let dto =
        |singles: [f64; 3]| json!({ "Singles": singles, "@metadata": { "@collection": "Dtos" } });
    put_documents(
        &store,
        vec![
            ("dtos/1", dto([0.5, -1.0, 0.25])),
            ("dtos/2", dto([0.6, -0.9, 0.3])),
            ("dtos/3", dto([-0.5, 1.0, -0.25])),
        ],
    )
    .await?;
    DtosByVector.execute(&store).await?;
    wait_for_indexing(&store).await?;

    let stats = store
        .maintenance()
        .send(GetIndexStatisticsOperation::new("Dtos/ByVector"))
        .await?;
    assert_eq!(stats.entries_count, 3);
    assert_eq!(stats.search_engine_type, SearchEngineType::Corax);

    let deployed = store
        .maintenance()
        .send(GetIndexOperation::new("Dtos/ByVector"))
        .await?
        .expect("the index");
    let quantized = deployed.fields["Quantized"].vector.as_ref().unwrap();
    assert_eq!(
        quantized.destination_embedding_type,
        VectorEmbeddingType::Int8
    );
    assert_eq!(quantized.number_of_edges, Some(8));
    assert_eq!(quantized.number_of_candidates_for_indexing, Some(16));
    assert_eq!(
        deployed.fields["Singles"]
            .vector
            .as_ref()
            .unwrap()
            .dimensions,
        Some(3)
    );
    let local = DtosByVector.create_index_definition(store.conventions())?;
    assert!(
        !deployed.compare(&local).intersects(
            ravendb_client::documents::indexes::IndexDefinitionCompareDifferences::FIELDS
        )
    );

    // Changing a vector option changes the index.
    let mut changed = local.clone();
    changed.fields["Singles"].vector = Some(VectorOptions::new().dimensions(Some(4)));
    assert!(
        store
            .maintenance()
            .send(IndexHasChangedOperation::new(changed))
            .await?
    );

    // Invalid options fail before anything is sent.
    let error = IndexDefinition::builder("Dtos/Invalid")
        .map("from d in docs.Dtos select new { V = CreateVector(d.Singles) }")
        .vector("V", VectorOptions::new().dimensions(Some(0)))
        .build()
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");

    store.close().await;
    db.delete().await?;
    Ok(())
}

// 7.2: schema definitions. An index validates documents against a JSON schema with
// Schema.GetErrorsFor (behavior as in RavenDB's schema validation indexing tests, which the
// reference clients don't port yet).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_deploy_schema_definitions() -> TestResult {
    use ravendb_client::documents::indexes::IndexSchemaDefinitions;

    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_users(&store).await?;

    let mut definition = IndexDefinition::builder("Users/SchemaErrors")
        .map("from u in docs.Users select new { Errors = Schema.GetErrorsFor(u) }")
        .store("Errors", FieldStorage::Yes)
        .build()?;
    definition.schema_definitions = Some(IndexSchemaDefinitions::from([(
        "Users",
        r#"{"properties":{"Name":{"maxLength":5}}}"#,
    )]));
    store
        .maintenance()
        .send(PutIndexesOperation::new([definition.clone()]))
        .await?;
    wait_for_indexing(&store).await?;

    let deployed = store
        .maintenance()
        .send(GetIndexOperation::new("Users/SchemaErrors"))
        .await?
        .expect("the index");
    assert_eq!(deployed.schema_definitions, definition.schema_definitions);
    assert!(!deployed.compare(&definition).intersects(
        ravendb_client::documents::indexes::IndexDefinitionCompareDifferences::SCHEMA_VALIDATION_CONFIGURATION
    ));

    // "Fitzchak" is longer than 5 characters: its errors are indexed, "Arek" has none.
    let terms = store
        .maintenance()
        .send(GetTermsOperation::new("Users/SchemaErrors", "Errors"))
        .await?;
    assert!(!terms.is_empty(), "{terms:?}");

    // Another schema changes the index.
    let mut changed = definition.clone();
    changed.schema_definitions = Some(IndexSchemaDefinitions::from([(
        "Users",
        r#"{"properties":{"Name":{"maxLength":50}}}"#,
    )]));
    assert!(
        store
            .maintenance()
            .send(IndexHasChangedOperation::new(changed))
            .await?
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}
