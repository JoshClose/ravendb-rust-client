//! Samples for the "Querying" page (`book/src/querying/querying.md`).

// ANCHOR: model
use ravendb_client::documents::conventions::DocumentConventions;
use ravendb_client::documents::indexes::{IndexCreationTask, IndexDefinition};
use ravendb_client::documents::queries::highlighting::Highlightings;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct Employee {
    #[serde(default)]
    pub id: Option<String>,
    pub first_name: String,
    pub last_name: String,
    pub title: String,
    pub age: i32,
    #[serde(default)]
    pub manager_id: Option<String>,
    #[serde(default)]
    pub address: Address,
    #[serde(default)]
    pub hired_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Address {
    pub city: String,
}
// ANCHOR_END: model

// ANCHOR: first_query
/// The employees older than `age` in a city, oldest first.
pub async fn older_than(store: &DocumentStore, city: &str, age: i32) -> Result<Vec<Doc<Employee>>> {
    let mut session = store.open_session()?;
    session
        .query::<Employee>()
        .where_equals("Address.City", city)
        .and_also()
        .where_greater_than("Age", age)
        .order_by_descending_with("Age", OrderingType::Long)
        .take(10)
        .await
}
// ANCHOR_END: first_query

// ANCHOR: rql
/// The RQL a query sends, without running it.
pub fn rql_of(session: &mut DocumentSession) -> String {
    session
        .query::<Employee>()
        .where_starts_with("LastName", "Da")
        .or_else()
        .open_subclause()
        .search("Title", "sales manager")
        .and_also()
        .not()
        .where_equals("Address.City", "London")
        .close_subclause()
        .to_string()
    // from 'Employees' where startsWith(LastName, $p0) or (search(Title, $p1) and Address.City != $p2)
}
// ANCHOR_END: rql

// ANCHOR: terminals
/// The ways to run a query.
pub async fn terminals(store: &DocumentStore) -> Result<()> {
    let mut session = store.open_session()?;
    let all: Vec<Doc<Employee>> = session.query::<Employee>().to_list().await?;
    let first: Doc<Employee> = session
        .query::<Employee>()
        .order_by("LastName")
        .first()
        .await?;
    let maybe: Option<Doc<Employee>> = session
        .query::<Employee>()
        .where_equals("LastName", "Nobody")
        .first_or_none()
        .await?;
    let count: i32 = session.query::<Employee>().count().await?;
    let any_in_paris: bool = session
        .query::<Employee>()
        .where_equals("Address.City", "Paris")
        .any()
        .await?;
    assert_eq!(all.len(), usize::try_from(count).unwrap_or_default());
    assert!(first.id().is_some() && maybe.is_none() && !any_in_paris);
    Ok(())
}
// ANCHOR_END: terminals

// ANCHOR: projections
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct EmployeeName {
    pub id: String,
    pub first_name: String,
    pub last_name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct NameAndCity {
    pub name: String,
    pub city: String,
}

pub async fn projections(store: &DocumentStore) -> Result<()> {
    let mut session = store.open_session()?;

    // The fields of `EmployeeName`, read from its `Deserialize` implementation. `Id` selects
    // the document id.
    let names = session
        .query::<Employee>()
        .project_into::<EmployeeName>()
        .await?;

    // Fields by name: each is projected under its own name.
    let titles = session
        .query::<Employee>()
        .select_fields::<String>(["Title"])
        .distinct()
        .await?;

    // Fields under other names, and a JavaScript projection.
    let cities = session
        .query::<Employee>()
        .select_fields_with::<NameAndCity>(QueryData::new(
            ["FirstName", "Address.City"],
            ["Name", "City"],
        ))
        .await?;
    let full_names = session
        .query::<Employee>()
        .select_fields_with::<NameAndCity>(QueryData::custom_function(
            "e",
            "{ Name: e.FirstName + ' ' + e.LastName, City: e.Address.City }",
        ))
        .await?;

    assert_eq!(names.len(), cities.len());
    assert!(!titles.is_empty() && full_names.len() == names.len());
    Ok(())
}
// ANCHOR_END: projections

// ANCHOR: includes
/// Loads the employees of a city with their managers, in one request.
pub async fn with_managers(store: &DocumentStore, city: &str) -> Result<Vec<String>> {
    let mut session = store.open_session()?;
    let employees = session
        .query::<Employee>()
        .where_equals("Address.City", city)
        .include("ManagerId")
        .await?;
    let mut managers = Vec::new();
    for employee in employees {
        let manager_id = employee.read().manager_id.clone();
        if let Some(manager_id) = manager_id {
            // Already in the session: no request.
            if let Some(manager) = session.load::<Employee>(manager_id).await? {
                managers.push(manager.read().last_name.clone());
            }
        }
    }
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(managers)
}
// ANCHOR_END: includes

// ANCHOR: query_includes
use ravendb_client::documents::session::IncludeBuilder;

/// The employees of a city with their managers and their "Likes" counters, in one request.
pub async fn with_managers_and_likes(store: &DocumentStore, city: &str) -> Result<i64> {
    let mut session = store.open_session()?;
    let employees = session
        .query::<Employee>()
        .where_equals("Address.City", city)
        .with_includes(
            IncludeBuilder::new()
                .include_documents("ManagerId")
                .include_counter("Likes"),
        )
        .await?;
    let mut likes = 0;
    for employee in &employees {
        let id = employee.read().id.clone().unwrap_or_default();
        // Included: no request.
        likes += session
            .counters_for(id)
            .get("Likes")
            .await?
            .unwrap_or_default();
    }
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(likes)
}
// ANCHOR_END: query_includes

// ANCHOR: statistics
/// A page of employees and the total number of matches.
pub async fn page_with_total(
    store: &DocumentStore,
    page: i64,
) -> Result<(Vec<Doc<Employee>>, i64)> {
    let mut session = store.open_session()?;
    let mut stats = QueryStatistics::default();
    let employees = session
        .query::<Employee>()
        .statistics(&mut stats)
        .order_by("LastName")
        .skip(page * 10)
        .take(10)
        .await?;
    // `stats` is filled in once the query has run.
    Ok((employees, stats.total_results))
}
// ANCHOR_END: statistics

// ANCHOR: ordering_7_2
use ravendb_client::documents::session::{MethodCall, NullsOrdering, OrderingType};

/// Employees hired before today, by manager (those without one first), tagged so the
/// server's logs and traffic watch show where the query came from (RavenDB 7.2).
pub async fn by_manager(store: &DocumentStore) -> Result<Vec<Doc<Employee>>> {
    let mut session = store.open_session()?;
    session
        .query::<Employee>()
        // where HiredAt < today(), evaluated by the server
        .where_less_than_method("HiredAt", MethodCall::today())
        // order by ManagerId nulls first, Age as long desc
        .order_by("ManagerId")
        .nulls(NullsOrdering::First)
        .order_by_descending_with("Age", OrderingType::Long)
        .with_tag("org-chart")
        .await
}
// ANCHOR_END: ordering_7_2

// ANCHOR: vector_search
use ravendb_client::documents::queries::vector::{
    VectorSearchOptions, VectorTextField, VectorTextValue,
};

/// Employees whose title means something close to `wording`, and the ones whose title is
/// closest to `employee_id`'s (RavenDB 7.2).
pub async fn similar_titles(
    store: &DocumentStore,
    wording: &str,
    employee_id: &str,
) -> Result<(Vec<Doc<Employee>>, Vec<Doc<Employee>>)> {
    let mut session = store.open_session()?;
    // The server's built-in model turns the titles and `wording` into embeddings.
    let by_text = session
        .query::<Employee>()
        .vector_search_with(
            VectorTextField::new("Title"),
            wording,
            VectorSearchOptions::new().minimum_similarity(0.5),
        )
        .await?;
    let by_document = session
        .query::<Employee>()
        .vector_search(
            VectorTextField::new("Title"),
            VectorTextValue::for_document(employee_id),
        )
        .await?;
    Ok((by_text, by_document))
}
// ANCHOR_END: vector_search

// ANCHOR: raven_vector
use ravendb_client::documents::RavenVector;
use ravendb_client::documents::queries::vector::VectorEmbeddingField;

#[derive(Debug, Clone, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct Article {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
    /// Stored as the server's vector type: `{"@vector": [...]}`.
    pub embedding: RavenVector<f32>,
}

/// Stores articles with embeddings your model made, and finds the closest to `query`.
pub async fn closest_article(
    store: &DocumentStore,
    articles: Vec<(&str, Vec<f32>)>,
    query: Vec<f32>,
) -> Result<Option<String>> {
    let mut session = store.open_session()?;
    for (title, embedding) in articles {
        session
            .store(Article {
                id: None,
                title: title.to_owned(),
                embedding: RavenVector::from(embedding),
            })
            .await?;
    }
    session.save_changes().await?;

    let found = session
        .query::<Article>()
        .vector_search(
            VectorEmbeddingField::new("Embedding"),
            RavenVector::from(query),
        )
        .wait_for_non_stale_results(None)
        .await?;
    Ok(found.first().map(|article| article.read().title.clone()))
}
// ANCHOR_END: raven_vector

// ANCHOR: group_by
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct CountByTitle {
    pub title: String,
    pub count: i32,
}

pub async fn count_by_title(store: &DocumentStore) -> Result<Vec<CountByTitle>> {
    let mut session = store.open_session()?;
    session
        .query::<Employee>()
        .group_by(["Title"])
        .select_key("Title")
        .select_count()
        .order_by_descending_with("Count", OrderingType::Long)
        .as_projection::<CountByTitle>()
        .await
}
// ANCHOR_END: group_by

// ANCHOR: index
/// A static index on the employees' names.
#[derive(Default)]
pub struct EmployeesByName;

impl IndexCreationTask for EmployeesByName {
    fn index_name(&self) -> String {
        "Employees/ByName".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from e in docs.Employees select new { e.FirstName, e.LastName, Name = e.FirstName + ' ' + e.LastName }")
            .index("Name", ravendb_client::documents::indexes::FieldIndexing::Search)
            .store("Name", ravendb_client::documents::indexes::FieldStorage::Yes)
            .build()
    }
}

pub async fn search_names(store: &DocumentStore, terms: &str) -> Result<Vec<String>> {
    let mut session = store.open_session()?;
    let mut highlightings = Highlightings::default();
    let employees = session
        .query_index_type::<EmployeesByName, Employee>()
        .wait_for_non_stale_results(None)
        .search("Name", terms)
        .highlight("Name", 128, 1, &mut highlightings)
        .await?;
    let mut fragments = Vec::new();
    for employee in &employees {
        let id = employee.id().unwrap_or_default();
        fragments.extend(highlightings.fragments(&id).iter().cloned());
    }
    Ok(fragments)
}
// ANCHOR_END: index

// ANCHOR: raw
pub async fn raw(store: &DocumentStore) -> Result<Vec<Doc<Employee>>> {
    let mut session = store.open_session()?;
    session
        .raw_query::<Employee>("from Employees where Age between $min and $max order by LastName")
        .add_parameter("min", 30)
        .add_parameter("max", 40)
        .await
}
// ANCHOR_END: raw

// ANCHOR: filter
/// Employees of an index query, filtered after the index (`filter`), scanning at most 100
/// index results.
pub async fn filtered(store: &DocumentStore) -> Result<Vec<Doc<Employee>>> {
    let mut session = store.open_session()?;
    session
        .query::<Employee>()
        .where_equals("Address.City", "London")
        .filter_with_limit(100, |f| {
            f.greater_than("Age", 30)
                .and_also()
                .not()
                .equals("Title", "Intern");
        })
        .await
}
// ANCHOR_END: filter

// ANCHOR: facets
/// The fields to aggregate on. Facet queries need a static index (RavenDB 7 also accepts
/// collection queries).
#[derive(Default)]
pub struct EmployeesForFacets;

impl IndexCreationTask for EmployeesForFacets {
    fn index_name(&self) -> String {
        "Employees/ForFacets".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        IndexDefinition::builder(self.index_name())
            .map("from e in docs.Employees select new { e.Title, City = e.Address.City, e.Age }")
            .build()
    }
}

/// The number of employees per title, and their average age per city.
pub async fn facets(store: &DocumentStore) -> Result<()> {
    let mut session = store.open_session()?;
    let facets = session
        .query_index_type::<EmployeesForFacets, Employee>()
        .wait_for_non_stale_results(None)
        .aggregate_by(|f| f.by_field("Title"))
        .and_aggregate_by(|f| f.by_field("City").average_on("Age"))
        .await?;
    for value in &facets["Title"].values {
        println!("{:?}: {}", value.range, value.count);
    }
    for value in &facets["City"].values {
        println!("{:?}: {:?}", value.range, value.average);
    }
    Ok(())
}
// ANCHOR_END: facets

// ANCHOR: suggestions
/// "Did you mean …?" for a misspelled last name.
pub async fn did_you_mean(store: &DocumentStore, last_name: &str) -> Result<Vec<String>> {
    let mut session = store.open_session()?;
    let mut results = session
        .query::<Employee>()
        .suggest_using(|b| b.by_field("LastName", last_name))
        .await?;
    Ok(results
        .remove("LastName")
        .map(|r| r.suggestions)
        .unwrap_or_default())
}
// ANCHOR_END: suggestions

// ANCHOR: lazy
/// Three queries in one request: the queries run when the first value is read.
pub async fn dashboard(store: &DocumentStore) -> Result<(usize, i32, usize)> {
    let mut session = store.open_session()?;
    let managers = session
        .query::<Employee>()
        .where_equals("Title", "Sales Manager")
        .lazily();
    let representatives = session
        .query::<Employee>()
        .where_equals("Title", "Sales Representative")
        .count_lazily();
    let titles = session
        .query_index_type::<EmployeesForFacets, Employee>()
        .aggregate_by(|f| f.by_field("Title"))
        .execute_lazy();

    let managers = managers.value(&mut session).await?;
    // Already fetched with the first one.
    let representatives = representatives.value(&mut session).await?;
    let titles = titles.value(&mut session).await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok((
        managers.len(),
        representatives,
        titles["Title"].values.len(),
    ))
}
// ANCHOR_END: lazy

// ANCHOR: sorters
use ravendb_client::documents::operations::sorters::{DeleteSorterOperation, PutSortersOperation};
use ravendb_client::documents::queries::sorting::SorterDefinition;

/// Deploys a custom sorter to the database. `code` is the C# source of a Lucene
/// `FieldComparator` class named like the sorter.
pub async fn deploy_sorter(store: &DocumentStore, name: &str, code: &str) -> Result<()> {
    store
        .maintenance()
        .send(PutSortersOperation::new([SorterDefinition::new(
            name, code,
        )])?)
        .await
}

/// Orders the employees with the sorter. Custom sorters run on Lucene indexes.
pub async fn by_custom_sorter(store: &DocumentStore, sorter: &str) -> Result<Vec<Doc<Employee>>> {
    let mut session = store.open_session()?;
    session
        .query_index::<Employee>("Employees/ByLastName")
        .order_by_sorter("LastName", sorter)
        .await
}

/// Removes the sorter from the database.
pub async fn remove_sorter(store: &DocumentStore, name: &str) -> Result<()> {
    store
        .maintenance()
        .send(DeleteSorterOperation::new(name))
        .await
}
// ANCHOR_END: sorters

// ANCHOR: spatial
/// Shops within 5 km of a point, nearest first, from latitude and longitude fields.
pub async fn shops_near(store: &DocumentStore, latitude: f64, longitude: f64) -> Result<()> {
    let mut session = store.open_session()?;
    let point = DynamicSpatialField::point("Latitude", "Longitude");
    let shops = session
        .query_collection::<serde_json::Value>("Shops")
        .spatial_dynamic(point.clone(), |f| {
            f.within_radius(5.0, latitude, longitude)
                .units(SpatialUnits::Kilometers)
        })
        .order_by_distance_dynamic(point, latitude, longitude)
        .as_projection::<serde_json::Value>()
        .await?;
    println!("{} shops", shops.len());
    Ok(())
}
// ANCHOR_END: spatial

// ANCHOR: more_like_this
/// Articles like `articles/1`, from an index with term vectors on `Body`.
pub async fn similar_articles(store: &DocumentStore) -> Result<Vec<serde_json::Value>> {
    let mut session = store.open_session()?;
    session
        .query_index::<serde_json::Value>("Articles/ByBody")
        .more_like_this(|b| {
            b.using_document(|q| q.where_equals("id()", "articles/1"))
                .with_options(MoreLikeThisOptions::new().fields(["Body"]));
        })
        .as_projection()
        .await
}
// ANCHOR_END: more_like_this

#[cfg(test)]
mod tests {
    use super::*;

    fn offline_store() -> DocumentStore {
        DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .expect("store")
    }

    #[test]
    fn the_rql_matches_the_comment() {
        let store = offline_store();
        let mut session = store.open_session().unwrap();
        assert_eq!(
            rql_of(&mut session),
            "from 'Employees' where startsWith(LastName, $p0) or (search(Title, $p1) and Address.City != $p2)"
        );
    }

    fn employee(
        first: &str,
        last: &str,
        title: &str,
        age: i32,
        city: &str,
        manager: Option<&str>,
    ) -> Employee {
        Employee {
            id: None,
            first_name: first.into(),
            last_name: last.into(),
            title: title.into(),
            age,
            manager_id: manager.map(str::to_owned),
            address: Address { city: city.into() },
            hired_at: Some("2020-01-06T00:00:00.0000000Z".to_owned()),
        }
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        {
            let mut session = store.open_session()?;
            let employees = [
                (
                    "employees/1",
                    employee("Andrew", "Fuller", "Vice President", 52, "Tacoma", None),
                ),
                (
                    "employees/2",
                    employee(
                        "Nancy",
                        "Davolio",
                        "Sales Representative",
                        34,
                        "Seattle",
                        Some("employees/1"),
                    ),
                ),
                (
                    "employees/3",
                    employee(
                        "Janet",
                        "Leverling",
                        "Sales Representative",
                        38,
                        "Kirkland",
                        Some("employees/1"),
                    ),
                ),
                (
                    "employees/4",
                    employee(
                        "Steven",
                        "Buchanan",
                        "Sales Manager",
                        45,
                        "London",
                        Some("employees/1"),
                    ),
                ),
                (
                    "employees/5",
                    employee(
                        "Anne",
                        "Dodsworth",
                        "Sales Representative",
                        31,
                        "London",
                        Some("employees/4"),
                    ),
                ),
            ];
            for (id, employee) in employees {
                session.store_with_id(employee, id)?;
            }
            session.save_changes().await?;
        }

        let found = older_than(&store, "London", 40).await?;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].read().last_name, "Buchanan");
        terminals(&store).await?;
        projections(&store).await?;
        assert_eq!(
            with_managers(&store, "London").await?,
            ["Fuller", "Buchanan"]
        );
        let (page, total) = page_with_total(&store, 0).await?;
        assert_eq!((page.len(), total), (5, 5));
        let by_manager = by_manager(&store).await?;
        assert_eq!(
            by_manager
                .iter()
                .map(|e| e.read().last_name.clone())
                .collect::<Vec<_>>(),
            ["Fuller", "Buchanan", "Leverling", "Davolio", "Dodsworth"]
        );
        let (by_text, by_document) = similar_titles(&store, "sales", "employees/2").await?;
        assert!(!by_text.is_empty());
        assert!(
            by_document
                .iter()
                .any(|e| e.read().title == "Sales Representative")
        );
        let closest = closest_article(
            &store,
            vec![
                ("Rust", vec![0.9, 0.1, 0.0]),
                ("Gardening", vec![0.0, 0.2, 0.9]),
            ],
            vec![0.8, 0.2, 0.1],
        )
        .await?;
        assert_eq!(closest.as_deref(), Some("Rust"));
        let counts = count_by_title(&store).await?;
        assert_eq!(
            (counts[0].title.as_str(), counts[0].count),
            ("Sales Representative", 3)
        );
        EmployeesByName.execute(&store).await?;
        let fragments = search_names(&store, "nancy").await?;
        assert_eq!(
            fragments,
            ["<b style=\"background:yellow\">Nancy</b> Davolio"]
        );
        assert_eq!(raw(&store).await?.len(), 3);
        let london = filtered(&store).await?;
        assert_eq!(london.len(), 2);
        EmployeesForFacets.execute(&store).await?;
        facets(&store).await?;

        {
            let mut session = store.open_session()?;
            session.counters_for("employees/4").increment("Likes", 2)?;
            session.counters_for("employees/5").increment("Likes", 3)?;
            session.save_changes().await?;
        }
        assert_eq!(with_managers_and_likes(&store, "London").await?, 5);

        // Sales Manager, Sales Representative, Vice President.
        assert_eq!(dashboard(&store).await?, (1, 3, 3));

        sorter_sample(&store).await?;
        Ok(())
    }

    /// A sorter that fails on purpose, to show that the query reaches it.
    const FAILING_SORTER: &str = r#"
using System;
using System.Collections.Generic;
using Lucene.Net.Index;
using Lucene.Net.Search;
using Lucene.Net.Store;

namespace Samples
{
    public class MySorter : FieldComparator
    {
        public MySorter(string fieldName, int numHits, int sortPos, bool reversed, List<string> diagnostics)
        {
        }

        public override int Compare(int slot1, int slot2) => throw new InvalidOperationException("MySorter ran");
        public override void SetBottom(int slot) => throw new InvalidOperationException("MySorter ran");
        public override int CompareBottom(int doc, IState state) => throw new InvalidOperationException("MySorter ran");
        public override void Copy(int slot, int doc, IState state) => throw new InvalidOperationException("MySorter ran");
        public override void SetNextReader(IndexReader reader, int docBase, IState state) => throw new InvalidOperationException("MySorter ran");
        public override IComparable this[int slot] => throw new InvalidOperationException("MySorter ran");
    }
}
"#;

    async fn sorter_sample(
        store: &DocumentStore,
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        use ravendb_client::documents::indexes::SearchEngineType;
        use ravendb_client::documents::operations::indexes::PutIndexesOperation;
        store
            .maintenance()
            .send(PutIndexesOperation::new([IndexDefinition::builder(
                "Employees/ByLastName",
            )
            .map("from e in docs.Employees select new { e.LastName }")
            .search_engine_type(SearchEngineType::Lucene)
            .build()?]))
            .await?;
        deploy_sorter(store, "MySorter", FAILING_SORTER).await?;
        let mut session = store.open_session()?;
        session
            .query_index::<Employee>("Employees/ByLastName")
            .wait_for_non_stale_results(None)
            .await?;
        let error = by_custom_sorter(store, "MySorter").await.unwrap_err();
        assert!(error.to_string().contains("MySorter ran"), "{error}");
        remove_sorter(store, "MySorter").await?;
        let error = by_custom_sorter(store, "MySorter").await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("There is no sorter with 'MySorter' name"),
            "{error}"
        );
        Ok(())
    }
}
