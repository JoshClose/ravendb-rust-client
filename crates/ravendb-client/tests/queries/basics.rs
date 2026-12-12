//! The basic query tests: ported from the Node.js client's `test/Ported/QueryTest.ts` (MIT).

use crate::common::{TestResult, User, database, store_all, wait_for_indexing};
use ravendb_client::documents::conventions::DocumentConventions;
use ravendb_client::documents::indexes::{IndexCreationTask, IndexDefinition, SearchEngineType};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The Node.js test's `UsersByName`: a map-reduce index counting users by name.
#[derive(Default)]
struct UsersByName;

impl IndexCreationTask for UsersByName {
    fn index_name(&self) -> String {
        "UsersByName".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from u in docs.Users select new { u.Name, Count = 1 }")
            .reduce(
                "from r in results group r by r.Name into g select new { Name = g.Key, Count = g.Sum(x => x.Count) }",
            )
            .build()
    }

    fn is_map_reduce(&self) -> bool {
        true
    }
}

/// The users' names on Lucene, for `lucene()` and score ordering with boosts. The Node.js
/// test queries the collection, but RavenDB 7 builds auto indexes with Corax, which has no
/// `lucene()` and scores boosted terms differently.
#[derive(Default)]
struct UsersOnLucene;

impl IndexCreationTask for UsersOnLucene {
    fn index_name(&self) -> String {
        "UsersOnLucene".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from u in docs.Users select new { u.Name }")
            .search_engine_type(SearchEngineType::Lucene)
            .build()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ReduceResult {
    #[serde(default)]
    count: i32,
    name: String,
    #[serde(default)]
    age: i32,
}

/// `addUsers`: John (3), John (5) and Tarzan (2), and the `UsersByName` index.
async fn add_users(store: &DocumentStore) -> Result<()> {
    store_all(
        store,
        [
            ("users/1".to_owned(), User::new("John", 3)),
            ("users/2".to_owned(), User::new("John", 5)),
            ("users/3".to_owned(), User::new("Tarzan", 2)),
        ],
    )
    .await?;
    UsersByName.execute(store).await?;
    UsersOnLucene.execute(store).await?;
    wait_for_indexing(store).await
}

fn names(users: &[Doc<User>]) -> Vec<String> {
    users.iter().map(|u| u.read().name.clone()).collect()
}

// QueryTest "query simple", "query with where clause" and "query count".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn simple_and_where_clauses() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_all(
        &store,
        [
            ("users/1".to_owned(), User::new("John", 0)),
            ("users/2".to_owned(), User::new("Jane", 0)),
            ("users/3".to_owned(), User::new("Tarzan", 0)),
        ],
    )
    .await?;

    let mut session = store.open_session()?;
    let all = session
        .advanced()
        .document_query::<User>(None, Some("users"), false)
        .await?;
    assert_eq!(all.len(), 3);
    let mut all_names = names(&all);
    all_names.sort();
    assert_eq!(all_names, ["Jane", "John", "Tarzan"]);

    let starts_with = session
        .query_collection::<User>("users")
        .where_starts_with("Name", "J")
        .await?;
    let equals = session
        .query_collection::<User>("users")
        .where_equals("Name", "Tarzan")
        .await?;
    let ends_with = session
        .query_collection::<User>("users")
        .where_ends_with("Name", "n")
        .await?;
    assert_eq!(starts_with.len(), 2);
    assert_eq!(equals.len(), 1);
    assert_eq!(ends_with.len(), 2);

    // The results are the entities loaded before: one identity map.
    let tarzan = session.load::<User>("users/3").await?.expect("users/3");
    assert!(tarzan.ptr_eq(&equals[0]));

    assert_eq!(session.query_collection::<User>("Users").count().await?, 3);
    Ok(())
}

// QueryTest "query map reduce with count", "query map reduce with sum" and "query map reduce
// index".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn map_reduce() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    add_users(&store).await?;
    let mut session = store.open_session()?;

    let results = session
        .query::<User>()
        .group_by(["Name"])
        .select_whole_key()
        .select_count()
        .order_by_descending("Count")
        .as_projection::<ReduceResult>()
        .await?;
    assert_eq!((results[0].count, results[0].name.as_str()), (2, "John"));
    assert_eq!((results[1].count, results[1].name.as_str()), (1, "Tarzan"));

    let results = session
        .query::<User>()
        .group_by(["Name"])
        .select_whole_key()
        .select_sum(["Age"])
        .order_by_descending("Age")
        .as_projection::<ReduceResult>()
        .await?;
    assert_eq!((results[0].age, results[0].name.as_str()), (8, "John"));
    assert_eq!((results[1].age, results[1].name.as_str()), (2, "Tarzan"));

    let results = session
        .query_index_type::<UsersByName, Value>()
        .order_by_descending("Count")
        .as_projection::<ReduceResult>()
        .await?;
    assert_eq!((results[0].count, results[0].name.as_str()), (2, "John"));
    assert_eq!((results[1].count, results[1].name.as_str()), (1, "Tarzan"));
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct UserProjection {
    id: Option<String>,
    name: Option<String>,
}

// QueryTest "query single property", "query with select", "query with projection",
// "query with projection 2" and "query distinct".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn projections() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    add_users(&store).await?;
    let mut session = store.open_session()?;

    let ages: Vec<i32> = session
        .query::<User>()
        .order_by_descending_with("Age", OrderingType::Long)
        .select_fields::<i32>(["Age"])
        .await?;
    assert_eq!(ages, [5, 3, 2]);

    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct AgeAndId {
        age: i32,
        id: String,
    }
    let results = session
        .query::<User>()
        .select_fields::<AgeAndId>(["Age", "Id"])
        .await?;
    assert_eq!(results.len(), 3);
    assert!(results.iter().all(|r| r.age > 0 && !r.id.is_empty()));

    let results = session
        .query::<User>()
        .select_fields::<UserProjection>(["Id", "Name"])
        .await?;
    assert_eq!(results.len(), 3);
    assert!(results.iter().all(|r| r.id.is_some() && r.name.is_some()));

    let results = session
        .query::<User>()
        .select_fields::<UserProjection>(["LastName", "Id"])
        .await?;
    assert_eq!(results.len(), 3);
    assert!(results.iter().all(|r| r.id.is_some() && r.name.is_none()));

    let results = session
        .query::<User>()
        .project_into::<UserProjection>()
        .await?;
    assert_eq!(results.len(), 3);
    assert!(results.iter().all(|r| r.id.is_some() && r.name.is_some()));

    let mut unique: Vec<String> = session
        .query::<User>()
        .select_fields::<String>(["Name"])
        .distinct()
        .await?;
    unique.sort();
    assert_eq!(unique, ["John", "Tarzan"]);
    // Projections aren't tracked.
    assert_eq!(session.advanced().number_of_requests(), 6);
    Ok(())
}

// QueryTest "query with where in", "query with where between", "query with where less than"
// (and the other comparisons), "query search with or", "query lucene", "query where exact",
// "query where not", "query where exists".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn where_operators() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    add_users(&store).await?;
    let mut session = store.open_session()?;

    assert_eq!(
        session
            .query::<User>()
            .where_in("Name", ["Tarzan", "no_such"])
            .await?
            .len(),
        1
    );
    let between = session.query::<User>().where_between("Age", 4, 5).await?;
    assert_eq!(names(&between), ["John"]);
    let less = session.query::<User>().where_less_than("Age", 3).await?;
    assert_eq!(names(&less), ["Tarzan"]);
    assert_eq!(
        session
            .query::<User>()
            .where_less_than_or_equal("Age", 3)
            .await?
            .len(),
        2
    );
    let greater = session.query::<User>().where_greater_than("Age", 3).await?;
    assert_eq!(names(&greater), ["John"]);
    assert_eq!(
        session
            .query::<User>()
            .where_greater_than_or_equal("Age", 3)
            .await?
            .len(),
        2
    );

    let search = session
        .query::<User>()
        .search_with("Name", "Tarzan John", SearchOperator::Or)
        .await?;
    assert_eq!(search.len(), 3);

    let lucene = session
        .query_index_type::<UsersOnLucene, User>()
        .where_lucene("Name", "Tarzan")
        .await?;
    assert_eq!(names(&lucene), ["Tarzan"]);

    assert_eq!(
        session
            .query::<User>()
            .where_equals("Name", "tarzan")
            .await?
            .len(),
        1
    );
    assert_eq!(
        session
            .query::<User>()
            .where_equals_exact("Name", "tarzan")
            .await?
            .len(),
        0
    );
    assert_eq!(
        session
            .query::<User>()
            .where_equals_exact("Name", "Tarzan")
            .await?
            .len(),
        1
    );

    assert_eq!(
        session
            .query::<User>()
            .not()
            .where_equals("Name", "tarzan")
            .await?
            .len(),
        2
    );
    assert_eq!(
        session
            .query::<User>()
            .where_not_equals("Name", "tarzan")
            .await?
            .len(),
        2
    );
    assert_eq!(
        session
            .query::<User>()
            .where_not_equals_exact("Name", "Tarzan")
            .await?
            .len(),
        2
    );

    assert_eq!(session.query::<User>().where_exists("Name").await?.len(), 3);
    let exists = session
        .query::<User>()
        .where_exists("Name")
        .and_also()
        .not()
        .where_exists("no_such_field")
        .await?;
    assert_eq!(exists.len(), 3);
    Ok(())
}

// QueryTest "query no tracking", "query skip take", "raw query skip take", "parameters in raw
// query", "query first and single", "query parameters", "query random order", "query with
// boost".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn paging_tracking_and_terminals() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    add_users(&store).await?;
    let mut session = store.open_session()?;

    let users = session.query::<User>().no_tracking().await?;
    assert_eq!(users.len(), 3);
    for user in &users {
        let id = user.id().expect("an id");
        assert!(!session.advanced().is_loaded(&id));
    }

    let page = session
        .query::<User>()
        .order_by("Name")
        .skip(2)
        .take(1)
        .await?;
    assert_eq!(names(&page), ["Tarzan"]);
    let page = session
        .raw_query::<User>("from users order by Name")
        .skip(2)
        .take(1)
        .await?;
    assert_eq!(names(&page), ["Tarzan"]);

    let john = session
        .raw_query::<User>("from users where Age == $p0")
        .add_parameter("p0", 5)
        .await?;
    assert_eq!(names(&john), ["John"]);

    session.query::<User>().first().await?;
    session
        .query::<User>()
        .where_equals("Name", "Tarzan")
        .single()
        .await?;
    let error = session.query::<User>().single().await.unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    assert!(
        session
            .query::<User>()
            .where_equals("Name", "nobody")
            .first_or_none()
            .await?
            .is_none()
    );
    let error = session
        .query::<User>()
        .where_equals("Name", "nobody")
        .first()
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    assert!(session.query::<User>().any().await?);
    assert!(
        !session
            .query::<User>()
            .where_equals("Name", "nobody")
            .any()
            .await?
    );
    assert_eq!(session.query::<User>().long_count().await?, 3);

    let count = session
        .advanced()
        .raw_query::<Value>("from Users where Name = $name")
        .add_parameter("name", "Tarzan")
        .count()
        .await?;
    assert_eq!(count, 1);

    assert_eq!(session.query::<User>().random_ordering().await?.len(), 3);
    assert_eq!(
        session
            .query::<User>()
            .random_ordering_with_seed("123")
            .await?
            .len(),
        3
    );

    let boosted = session
        .query_index_type::<UsersOnLucene, User>()
        .where_equals("Name", "Tarzan")
        .boost(5.0)
        .or_else()
        .where_equals("Name", "John")
        .boost(2.0)
        .order_by_score()
        .await?;
    assert_eq!(names(&boosted), ["Tarzan", "John", "John"]);
    let boosted = session
        .query_index_type::<UsersOnLucene, User>()
        .where_equals("Name", "Tarzan")
        .boost(2.0)
        .or_else()
        .where_equals("Name", "John")
        .boost(5.0)
        .order_by_score()
        .await?;
    assert_eq!(names(&boosted), ["John", "John", "Tarzan"]);
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Dog {
    #[serde(default)]
    id: Option<String>,
    name: String,
    breed: String,
    color: String,
    age: i32,
    vaccinated: bool,
}

#[derive(Default)]
struct DogsIndex;

impl IndexCreationTask for DogsIndex {
    fn index_name(&self) -> String {
        "DogsIndex".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from d in docs.Dogs select new { d.Name, d.Age, d.Vaccinated }")
            .build()
    }
}

async fn create_dogs(store: &DocumentStore) -> Result<()> {
    let dogs = [
        ("Snoopy", "Beagle", "White", 6, true),
        ("Brian", "Labrador", "White", 12, false),
        ("Django", "Jack Russel", "Black", 3, true),
        ("Beethoven", "St. Bernard", "Brown", 1, false),
        ("Scooby Doo", "Great Dane", "Brown", 0, false),
        ("Old Yeller", "Black Mouth Cur", "White", 2, true),
        ("Benji", "Mixed", "White", 0, false),
        ("Lassie", "Collie", "Brown", 6, true),
    ];
    store_all(
        store,
        dogs.into_iter()
            .enumerate()
            .map(|(i, (name, breed, color, age, vaccinated))| {
                (
                    format!("docs/{}", i + 1),
                    Dog {
                        id: None,
                        name: name.into(),
                        breed: breed.into(),
                        color: color.into(),
                        age,
                        vaccinated,
                    },
                )
            }),
    )
    .await
}

// QueryTest "query with customize" and "query by index".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn index_queries() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    DogsIndex.execute(&store).await?;
    create_dogs(&store).await?;
    wait_for_indexing(&store).await?;
    let mut session = store.open_session()?;

    let dogs = session
        .query_index_type::<DogsIndex, Dog>()
        .wait_for_non_stale_results(None)
        .order_by_with("Name", OrderingType::AlphaNumeric)
        .where_greater_than("Age", 2)
        .await?;
    let names: Vec<String> = dogs.iter().map(|d| d.read().name.clone()).collect();
    assert_eq!(names, ["Brian", "Django", "Lassie", "Snoopy"]);

    let dogs = session
        .query_index::<Dog>("DogsIndex")
        .where_greater_than("Age", 2)
        .and_also()
        .where_equals("Vaccinated", false)
        .await?;
    assert_eq!(dogs.len(), 1);
    assert_eq!(dogs[0].read().name, "Brian");

    let dogs = session
        .query_index_type::<DogsIndex, Dog>()
        .where_less_than_or_equal("Age", 2)
        .and_also()
        .where_equals("Vaccinated", false)
        .await?;
    let mut names: Vec<String> = dogs.iter().map(|d| d.read().name.clone()).collect();
    names.sort();
    assert_eq!(names, ["Beethoven", "Benji", "Scooby Doo"]);
    Ok(())
}

// QueryTest "query long request", "query where between is inclusive" and
// "query_CreateClausesForQueryDynamicallyWhenTheQueryEmpty".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn long_queries_and_inclusive_between() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let long_name = "x".repeat(2048);
    store_all(
        &store,
        [
            ("users/1".to_owned(), User::new(&long_name, 1)),
            ("users/2".to_owned(), User::new("b", 2)),
            ("users/3".to_owned(), User::new("c", 3)),
        ],
    )
    .await?;
    let mut session = store.open_session()?;
    let found = session
        .advanced()
        .document_query::<User>(None, Some("Users"), false)
        .wait_for_non_stale_results(None)
        .where_equals("Name", long_name.as_str())
        .await?;
    assert_eq!(found.len(), 1);

    let between = session
        .query_collection::<User>("users")
        .where_between("Age", 1, 3)
        .await?;
    assert_eq!(between.len(), 3);

    let query = session.query::<User>().and_also_wrapping_previous();
    assert_eq!(query.to_string(), "from 'Users'");
    assert_eq!(query.await?.len(), 3);
    Ok(())
}

// QueryTest "query_CreateClausesForQueryDynamicallyWithOnBeforeQueryEvent", with the query
// changed by a `before_query_executed` callback on the index query (Rust has no
// `beforeQuery` session event that rebuilds the query).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn statistics_and_callbacks() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    add_users(&store).await?;
    let mut session = store.open_session()?;

    let mut stats = QueryStatistics::default();
    let mut seen = 0;
    let users = session
        .query::<User>()
        .where_equals("Name", "John")
        .statistics(&mut stats)
        .before_query_executed(|query| {
            query.query = query
                .query
                .replace("Name = $p0", "Name = $p0 or Name = 'Tarzan'");
        })
        .after_query_executed(|result| seen = result.total_results)
        .await?;
    assert_eq!(users.len(), 3);
    assert_eq!(stats.total_results, 3);
    assert_eq!(seen, 3);
    assert!(!stats.is_stale);
    assert!(
        stats
            .index_name
            .as_deref()
            .is_some_and(|n| n.starts_with("Auto/Users"))
    );
    assert!(stats.result_etag.is_some());
    Ok(())
}
