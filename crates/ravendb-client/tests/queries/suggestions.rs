//! Suggestion query tests: ported from the Node.js client's
//! `test/Ported/Suggestions/SuggestionsTest.ts`, `test/Issues/RavenDB_9584.ts`,
//! `test/Issues/RDBC-728.ts` and `test/Ported/Issues/RavenDB_12902.ts` (MIT).

use crate::common::{TestResult, database, wait_for_indexing};
use ravendb_client::documents::indexes::{
    FieldIndexing, FieldStorage, IndexDefinition, SearchEngineType,
};
use ravendb_client::documents::operations::indexes::PutIndexesOperation;
use ravendb_client::documents::queries::suggestions::{
    StringDistanceTypes, SuggestionOptions, SuggestionSortMode, SuggestionWithTerm,
};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct User {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    company: Option<String>,
}

fn user(name: &str, company: Option<&str>) -> User {
    User {
        id: None,
        name: name.to_owned(),
        company: company.map(str::to_owned),
    }
}

async fn store_users(store: &DocumentStore, users: impl IntoIterator<Item = User>) -> Result<()> {
    let mut session = store.open_session()?;
    for user in users {
        session.store(user).await?;
    }
    session.save_changes().await?;
    wait_for_indexing(store).await
}

/// The `setup` of `SuggestionsTest.ts` and `RavenDB_9584.ts`: the `test` index (suggestions
/// on `Name` and `Company`) and Ayende, Oren and John Steinbeck.
///
/// The suggestion indexes use Lucene, the engine the Node.js tests ran on: Corax suggests
/// differently (it returns the exact term, and misses `Oern` and one of the multi-term
/// suggestions), so these tests also pass on servers that default to Corax.
async fn setup(store: &DocumentStore) -> Result<()> {
    store
        .maintenance()
        .send(PutIndexesOperation::new([IndexDefinition::builder("test")
            .map("from doc in docs.Users select new { doc.Name, doc.Company }")
            .suggestion("Name")
            .suggestion("Company")
            .search_engine_type(SearchEngineType::Lucene)
            .build()?]))
        .await?;
    store_users(
        store,
        [
            user("Ayende", Some("Hibernating")),
            user("Oren", Some("HR")),
            user("John Steinbeck", Some("Unknown")),
        ],
    )
    .await
}

// Port of SuggestionsTest.ts "field from query is not part of suggestion results"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn exact_term_is_not_suggested() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup(&store).await?;

    let mut session = store.open_session()?;
    let result = session
        .query_index::<User>("test")
        .suggest_using(|b| {
            b.by_field("Name", "Oren")
                .with_options(SuggestionOptions::new().with_page_size(10))
        })
        .await?;
    assert!(result["Name"].suggestions.is_empty());
    Ok(())
}

// Port of SuggestionsTest.ts "can suggest using linq" and "can suggest using linq with options"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn suggest_single_term() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup(&store).await?;

    let mut session = store.open_session()?;
    for term in ["Owen", "Orin"] {
        let result = session
            .query_index::<User>("test")
            .suggest_using(|b| b.by_field("Name", term))
            .execute()
            .await?;
        assert_eq!(result["Name"].suggestions, ["oren"], "{term}");
    }
    Ok(())
}

// Port of SuggestionsTest.ts "can suggest using multiple words"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn suggest_multiple_words() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup(&store).await?;

    let mut session = store.open_session()?;
    let result = session
        .query_index::<User>("test")
        .suggest_using(|b| {
            b.by_field("Name", "John Steinback").with_options(
                SuggestionOptions::new()
                    .with_accuracy(Some(0.4))
                    .with_distance(Some(StringDistanceTypes::Levenshtein)),
            )
        })
        .await?;
    assert_eq!(result["Name"].suggestions, ["john steinbeck"]);
    Ok(())
}

// Port of SuggestionsTest.ts "can suggest with typo"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn suggest_with_typo() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup(&store).await?;

    let mut session = store.open_session()?;
    let result = session
        .query_index::<User>("test")
        .suggest_using(|b| {
            b.by_field("Name", "Oern").with_options(
                SuggestionOptions::new()
                    .with_accuracy(Some(0.2))
                    .with_page_size(10)
                    .with_distance(Some(StringDistanceTypes::Levenshtein)),
            )
        })
        .await?;
    assert_eq!(result["Name"].suggestions, ["oren"]);
    Ok(())
}

// Port of SuggestionsTest.ts "can get suggestions with options"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn suggest_multiple_terms_with_options() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    // IndexesFromClientTest.ts' `Users_ByName` (on Lucene, as `setup` explains).
    store
        .maintenance()
        .send(PutIndexesOperation::new([IndexDefinition::builder(
            "Users/ByName",
        )
        .map("from u in docs.Users select new { u.Name }")
        .index("Name", FieldIndexing::Search)
        .suggestion("Name")
        .store("Name", FieldStorage::Yes)
        .search_engine_type(SearchEngineType::Lucene)
        .build()?]))
        .await?;
    let mut session = store.open_session()?;
    for (id, name) in [
        ("users/1", "John Smith"),
        ("users/2", "Jack Johnson"),
        ("users/3", "Robery Jones"),
        ("users/4", "David Jones"),
    ] {
        session.store_with_id(user(name, None), id)?;
    }
    session.save_changes().await?;
    wait_for_indexing(&store).await?;

    let mut session = store.open_session()?;
    let result = session
        .query_index::<User>("Users/ByName")
        .suggest_using(|b| {
            b.by_field_terms("Name", ["johne", "davi"]).with_options(
                SuggestionOptions::new()
                    .with_accuracy(Some(0.4))
                    .with_page_size(5)
                    .with_distance(Some(StringDistanceTypes::JaroWinkler))
                    .with_sort_mode(SuggestionSortMode::Popularity),
            )
        })
        .await?;
    let suggestions = &result["Name"].suggestions;
    assert_eq!(suggestions.len(), 5);
    for expected in ["john", "jones", "johnson", "david", "jack"] {
        assert!(suggestions.iter().any(|s| s == expected), "{expected}");
    }
    Ok(())
}

// Port of RavenDB_9584.ts "canChainSuggestions"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn chain_suggestions() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup(&store).await?;

    let mut session = store.open_session()?;
    let result = session
        .query_index::<User>("test")
        .suggest_using(|b| b.by_field("Name", "Owen"))
        .and_suggest_using(|b| b.by_field("Company", "Hiberanting"))
        .await?;
    assert_eq!(result["Name"].suggestions, ["oren"]);
    assert_eq!(result["Company"].suggestions, ["hibernating"]);
    Ok(())
}

// Port of RavenDB_9584.ts "canUseAliasInSuggestions" and "canUseSuggestionsWithAutoIndex"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn suggestion_aliases_and_auto_indexes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup(&store).await?;

    let mut session = store.open_session()?;
    let result = session
        .query_index::<User>("test")
        .suggest_using(|b| b.by_field("Name", "Owen").with_display_name("NewName"))
        .await?;
    assert_eq!(result["NewName"].suggestions, ["oren"]);

    let result = session
        .query::<User>()
        .suggest_using_suggestion(
            SuggestionWithTerm::new("Name", "Owen").with_display_field("NewName"),
        )
        .await?;
    assert_eq!(result["NewName"].suggestions, ["oren"]);
    Ok(())
}

// Port of RDBC-728.ts "customizeDisplayNameWithSpaces" and "customizeDisplayNameWithOutSpaces"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn display_names_with_and_without_spaces() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_users(
        &store,
        [
            user("dan", None),
            user("daniel", None),
            user("danielle", None),
        ],
    )
    .await?;

    let mut session = store.open_session()?;
    for display_name in ["Customized name with spaces", "CustomizedName"] {
        let result = session
            .query_collection::<User>("Users")
            .suggest_using(|b| {
                b.by_field("Name", "daniele")
                    .with_display_name(display_name)
            })
            .await?;
        let suggestions = &result[display_name].suggestions;
        assert_eq!(suggestions.len(), 2, "{display_name}");
        assert_eq!(suggestions[0], "danielle");
    }
    Ok(())
}

// Port of RavenDB_12902.ts "afterSuggestionQueryExecutedShouldBeExecutedOnlyOnce" and
// "canGetValidStatisticsInSuggestionQuery"
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn suggestion_runs_callbacks_once() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store
        .maintenance()
        .send(PutIndexesOperation::new([IndexDefinition::builder(
            "UsersByName",
        )
        .map("from u in docs.Users select new { u.Name, u.LastName }")
        .suggestion("Name")
        .build()?]))
        .await?;

    let mut session = store.open_session()?;
    let mut stats = QueryStatistics::default();
    let mut counter = 0;
    let results = session
        .query_index::<User>("UsersByName")
        .statistics(&mut stats)
        .after_query_executed(|_| counter += 1)
        .suggest_using(|b| b.by_field("Name", "Orin"))
        .await?;
    assert_eq!(results.len(), 1);
    assert!(results["Name"].suggestions.is_empty());
    assert_eq!(counter, 1);
    assert_eq!(stats.index_name.as_deref(), Some("UsersByName"));
    Ok(())
}
