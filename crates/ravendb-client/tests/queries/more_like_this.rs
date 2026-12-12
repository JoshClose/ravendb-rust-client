//! More-like-this query tests: ported from the Node.js client's
//! `test/Ported/MoreLikeThis/MoreLikeThisTest.ts` and `MoreLikeThisTokenAliasTest.ts` (MIT).

use crate::common::{TestResult, database, wait_for_indexing};
use ravendb_client::documents::conventions::DocumentConventions;
use ravendb_client::documents::indexes::{
    FieldIndexing, FieldStorage, FieldTermVector, IndexCreationTask, IndexDefinition,
    SearchEngineType,
};
use ravendb_client::documents::queries::QueryData;
use ravendb_client::documents::queries::more_like_this::{
    MoreLikeThisBase, MoreLikeThisOptions, MoreLikeThisStopWords,
};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `Data` of `MoreLikeThisTest.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "Data")]
struct Data {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    whitespace_analyzer_field: Option<String>,
}

impl Data {
    fn new(body: &str) -> Self {
        Self {
            body: Some(body.to_owned()),
            ..Self::default()
        }
    }

    fn with_whitespace_field(value: &str) -> Self {
        Self {
            whitespace_analyzer_field: Some(value.to_owned()),
            ..Self::default()
        }
    }
}

/// `DataIndex` of `MoreLikeThisTest.ts`: term vectors and/or stored fields.
struct DataIndex {
    term_vector: bool,
    store: bool,
}

impl Default for DataIndex {
    fn default() -> Self {
        Self {
            term_vector: true,
            store: false,
        }
    }
}

impl IndexCreationTask for DataIndex {
    fn index_name(&self) -> String {
        "DataIndex".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        let mut builder = IndexDefinition::builder(self.index_name())
            .map("from doc in docs.Data select new { doc.Body, doc.WhitespaceAnalyzerField }")
            .analyze("Body", "Lucene.Net.Analysis.Standard.StandardAnalyzer")
            .analyze(
                "WhitespaceAnalyzerField",
                "Lucene.Net.Analysis.WhitespaceAnalyzer",
            );
        if self.store {
            builder = builder
                .store("Body", FieldStorage::Yes)
                .store("WhitespaceAnalyzerField", FieldStorage::Yes);
        }
        if self.term_vector {
            builder = builder
                .term_vector("Body", FieldTermVector::Yes)
                .term_vector("WhitespaceAnalyzerField", FieldTermVector::Yes);
        }
        // The Node.js tests ran on Lucene; Corax in RavenDB 6.2 has no boosting inside more
        // like this.
        builder.search_engine_type(SearchEngineType::Lucene).build()
    }
}

/// `getDataList` of `MoreLikeThisTest.ts`.
fn data_list() -> Vec<Data> {
    [
        "This is a test. Isn't it great? I hope I pass my test!",
        "I have a test tomorrow. I hate having a test",
        "Cake is great.",
        "This document has the word test only once",
        "test",
        "test",
        "test",
        "test",
    ]
    .into_iter()
    .map(Data::new)
    .collect()
}

/// Stores `entities` in one session and returns the id of the first.
async fn store_each<T: Document>(store: &DocumentStore, entities: Vec<T>) -> Result<String> {
    let mut session = store.open_session()?;
    let mut first = None;
    for entity in entities {
        let doc = session.store(entity).await?;
        first.get_or_insert_with(|| doc.id());
    }
    session.save_changes().await?;
    Ok(first.flatten().unwrap_or_default())
}

/// `assertMoreLikeThisHasMatchesFor`.
async fn assert_more_like_this_has_matches_for(store: &DocumentStore, id: &str) -> TestResult {
    let mut session = store.open_session()?;
    let id = id.to_owned();
    let list = session
        .query_index::<Data>("DataIndex")
        .more_like_this(|b| {
            b.using_document(move |q| q.where_equals("id()", id))
                .with_options(MoreLikeThisOptions::new().fields(["Body"]));
        })
        .await?;
    assert!(!list.is_empty());
    Ok(())
}

async fn can_get_results_using(index: DataIndex) -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    index.execute(&store).await?;
    let id = store_each(&store, data_list()).await?;
    wait_for_indexing(&store).await?;
    assert_more_like_this_has_matches_for(&store, &id).await
}

// Port of MoreLikeThisTest.ts "can get results using term vectors" and "can get results using
// term vectors with document query"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_results_using_term_vectors() -> TestResult {
    can_get_results_using(DataIndex {
        term_vector: true,
        store: false,
    })
    .await
}

// Port of MoreLikeThisTest.ts "can get results using storage"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_results_using_storage() -> TestResult {
    can_get_results_using(DataIndex {
        term_vector: false,
        store: true,
    })
    .await
}

// Port of MoreLikeThisTest.ts "can get results using term vectors and storage"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_results_using_term_vectors_and_storage() -> TestResult {
    can_get_results_using(DataIndex {
        term_vector: true,
        store: true,
    })
    .await
}

// Port of MoreLikeThisTest.ts "can use whereEquals after moreLikeThis"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_where_equals_after_more_like_this() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    DataIndex::default().execute(&store).await?;
    let data = (0..3)
        .map(|i| Data {
            body: Some(format!("Body{i}")),
            whitespace_analyzer_field: Some("test test".into()),
            ..Data::default()
        })
        .collect();
    let id = store_each(&store, data).await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let query = session
        .query_index::<Data>("DataIndex")
        .more_like_this(|b| {
            b.using_document(move |q| q.where_equals("id()", id));
        })
        .where_equals("Body", "Body2");
    assert_eq!(
        query.to_string(),
        "from index 'DataIndex' where moreLikeThis(id() = $p0) and Body = $p1"
    );
    let list = query.await?;
    assert!(!list.is_empty());
    Ok(())
}

// Port of MoreLikeThisTest.ts "do not pass field names"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn do_not_pass_field_names() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    DataIndex::default().execute(&store).await?;
    let data = (0..10)
        .map(|i| Data {
            body: Some(format!("Body{i}")),
            whitespace_analyzer_field: Some("test test".into()),
            ..Data::default()
        })
        .collect();
    let id = store_each(&store, data).await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let list = session
        .query_index::<Data>("DataIndex")
        .more_like_this(|b| {
            b.using_document(move |q| q.where_equals("id()", id));
        })
        .await?;
    assert!(!list.is_empty());
    Ok(())
}

// Port of MoreLikeThisTest.ts "each field should use correct analyzer"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn each_field_should_use_correct_analyzer() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    DataIndex::default().execute(&store).await?;
    let data = (0..10)
        .map(|_| Data::with_whitespace_field("bob@hotmail.com hotmail"))
        .collect();
    let first = store_each(&store, data).await?;
    wait_for_indexing(&store).await?;
    {
        let mut session = store.open_session()?;
        let list = session
            .query_index::<Data>("DataIndex")
            .more_like_this(|b| {
                b.using_document(move |q| q.where_equals("id()", first))
                    .with_options(
                        MoreLikeThisOptions::new()
                            .minimum_term_frequency(2)
                            .minimum_document_frequency(5),
                    );
            })
            .await?;
        assert!(list.is_empty());
    }

    let data = (0..10)
        .map(|_| Data::with_whitespace_field("bob@hotmail.com bob@hotmail.com"))
        .collect();
    let second = store_each(&store, data).await?;
    wait_for_indexing(&store).await?;
    let mut session = store.open_session()?;
    let list = session
        .query_index::<Data>("DataIndex")
        .more_like_this(|b| {
            b.using_document(move |q| q.where_equals("id()", second));
        })
        .await?;
    assert!(!list.is_empty());
    Ok(())
}

// Port of MoreLikeThisTest.ts "can use min doc freq param"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_min_doc_freq_param() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    DataIndex::default().execute(&store).await?;
    let id = store_each(
        &store,
        vec![
            Data::new("This is a test. Isn't it great? I hope I pass my test!"),
            Data::new("I have a test tomorrow. I hate having a test"),
            Data::new("Cake is great."),
            Data::new("This document has the word test only once"),
        ],
    )
    .await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let list = session
        .query_index::<Data>("DataIndex")
        .more_like_this(|b| {
            b.using_document(move |q| q.where_equals("id()", id))
                .with_options(
                    MoreLikeThisOptions::new()
                        .fields(["Body"])
                        .minimum_document_frequency(2),
                );
        })
        .await?;
    assert!(!list.is_empty());
    Ok(())
}

// Port of MoreLikeThisTest.ts "can use boost param"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_boost_param() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    DataIndex::default().execute(&store).await?;
    let id = store_each(
        &store,
        vec![
            Data::new("This is a test. Isn't it great? I hope I pass my test!"),
            Data::new("Cake is great."),
            Data::new("I have a test tomorrow."),
        ],
    )
    .await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let list = session
        .query_index::<Data>("DataIndex")
        .more_like_this(|b| {
            b.using_document(move |q| q.where_equals("id()", id))
                .with_options(
                    MoreLikeThisOptions::new()
                        .fields(["Body"])
                        .minimum_word_length(3)
                        .minimum_document_frequency(1)
                        .minimum_term_frequency(2)
                        .boost(true),
                );
        })
        .await?;
    assert!(!list.is_empty());
    assert_eq!(
        list[0].read().body.as_deref(),
        Some("I have a test tomorrow.")
    );
    Ok(())
}

// Port of MoreLikeThisTest.ts "can use stop words"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_stop_words() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    DataIndex::default().execute(&store).await?;
    let id = {
        let mut session = store.open_session()?;
        let mut first = None;
        for body in [
            "This is a test. Isn't it great? I hope I pass my test!",
            "I should not hit this document. I hope",
            "Cake is great.",
            "This document has the word test only once",
            "test",
            "test",
            "test",
            "test",
        ] {
            let doc = session.store(Data::new(body)).await?;
            first.get_or_insert_with(|| doc.id());
        }
        session.store_with_id(
            MoreLikeThisStopWords::new(["I", "A", "Be"]),
            "Config/Stopwords",
        )?;
        session.save_changes().await?;
        first.flatten().unwrap_or_default()
    };
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let list = session
        .query_index::<Data>("DataIndex")
        .more_like_this(|b| {
            b.using_document(move |q| q.where_equals("id()", id))
                .with_options(
                    MoreLikeThisOptions::new()
                        .minimum_term_frequency(2)
                        .minimum_document_frequency(1)
                        .stop_words_document_id("Config/Stopwords"),
                );
        })
        .await?;
    assert_eq!(list.len(), 5);
    Ok(())
}

// Port of MoreLikeThisTest.ts "can make dynamic document queries"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_make_dynamic_document_queries() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    DataIndex::default().execute(&store).await?;
    store_each(&store, data_list()).await?;
    wait_for_indexing(&store).await?;

    let options = MoreLikeThisOptions::new()
        .fields(["Body"])
        .minimum_term_frequency(1)
        .minimum_document_frequency(1);
    let mut session = store.open_session()?;
    let list = session
        .query_index::<Data>("DataIndex")
        .more_like_this(|b| {
            b.using_document_json(r#"{"Body": "A test"}"#)
                .with_options(options.clone());
        })
        .await?;
    assert_eq!(list.len(), 7);

    // The same through `MoreLikeThisBase`.
    let list = session
        .query_index::<Data>("DataIndex")
        .more_like_this_base(
            MoreLikeThisBase::using_document(r#"{"Body": "A test"}"#).with_options(options),
        )
        .await?;
    assert_eq!(list.len(), 7);
    Ok(())
}

/// `ComplexData` of `MoreLikeThisTest.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct ComplexData {
    #[serde(default)]
    id: Option<String>,
    property: ComplexProperty,
}

/// `ComplexProperty` of `MoreLikeThisTest.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ComplexProperty {
    body: String,
}

/// `ComplexDataIndex` of `MoreLikeThisTest.ts`.
struct ComplexDataIndex;

impl IndexCreationTask for ComplexDataIndex {
    fn index_name(&self) -> String {
        "ComplexDataIndex".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        // Corax refuses to index the complex `Property` field, so the index asks for Lucene.
        IndexDefinition::builder(self.index_name())
            .map("from doc in docs.ComplexDatas select new { doc.Property, doc.Property.Body }")
            .index("Body", FieldIndexing::Search)
            .search_engine_type(SearchEngineType::Lucene)
            .build()
    }
}

// Port of MoreLikeThisTest.ts "can make dynamic document queries with complex properties"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_make_dynamic_document_queries_with_complex_properties() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    ComplexDataIndex.execute(&store).await?;
    store_each(
        &store,
        vec![ComplexData {
            id: None,
            property: ComplexProperty {
                body: "test".into(),
            },
        }],
    )
    .await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let list = session
        .query_index::<ComplexData>("ComplexDataIndex")
        .more_like_this(|b| {
            b.using_document_json(r#"{ "Property": { "Body": "test" } }"#)
                .with_options(
                    MoreLikeThisOptions::new()
                        .minimum_term_frequency(1)
                        .minimum_document_frequency(1),
                );
        })
        .await?;
    assert_eq!(list.len(), 1);
    Ok(())
}

/// `Article` of `MoreLikeThisTokenAliasTest.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Article {
    #[serde(default)]
    id: Option<String>,
    body: String,
}

/// `ArticleIndex` of `MoreLikeThisTokenAliasTest.ts`.
struct ArticleIndex;

impl IndexCreationTask for ArticleIndex {
    fn index_name(&self) -> String {
        "ArticleIndex".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from a in docs.Articles select new { a.Body }")
            .index("Body", FieldIndexing::Search)
            .term_vector("Body", FieldTermVector::Yes)
            .build()
    }
}

/// `ArticleResult` of `MoreLikeThisTokenAliasTest.ts`.
#[derive(Debug, Deserialize)]
struct ArticleResult {
    body: String,
    meta: Option<Value>,
}

// Port of MoreLikeThisTokenAliasTest.ts "moreLikeThis token survives the from-alias when the
// projection is a JS object" (without the LINQ-only `addFromAliasToWhereTokens` call)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn more_like_this_token_survives_the_from_alias() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_each(
        &store,
        vec![
            Article {
                id: None,
                body: "test test test".into(),
            },
            Article {
                id: None,
                body: "cake is great".into(),
            },
        ],
    )
    .await?;
    ArticleIndex.execute(&store).await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let query = session
        .query_index::<Article>("ArticleIndex")
        .more_like_this(|b| {
            b.using_document_json(r#"{"Body":"test"}"#).with_options(
                MoreLikeThisOptions::new()
                    .minimum_term_frequency(1)
                    .minimum_document_frequency(1)
                    .minimum_word_length(0),
            );
        })
        .select_fields_with::<ArticleResult>(QueryData::custom_function(
            "d",
            "{ id: id(d), body: d.Body, meta: getMetadata(d)['@last-modified'] }",
        ));
    let rql = query.to_string();
    assert!(rql.contains("moreLikeThis("), "{rql}");
    assert!(rql.contains(" as d "), "{rql}");
    assert!(!rql.contains("d.moreLikeThis"), "{rql}");

    let results = query.await?;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].body, "test test test");
    assert!(results[0].meta.is_some());
    Ok(())
}
