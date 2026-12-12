//! Entity types and helpers shared by the session tests.

use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::documents::conventions::DocumentConventionsBuilder;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// At most this many test databases are created at once: a freshly started server times out
/// (`408`) on dozens of simultaneous database creations.
static CREATING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// A fresh database from `ravendb_test_driver::database()`, created a few at a time and
/// retried when the server times out.
pub async fn database() -> ravendb_test_driver::Result<ravendb_test_driver::TestDatabase> {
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
}

/// The model of the session-model spike's scenarios (`spikes/session-model/src/model.rs`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct User {
    /// Not stored in the body: the session strips it and fills it from `@metadata.@id`.
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub company_id: Option<String>,
    #[serde(default)]
    pub visits: u32,
    #[serde(default)]
    pub score: f64,
    #[serde(default)]
    pub last_modified_by: Option<String>,
    #[serde(default)]
    pub address: Address,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl User {
    pub fn new(name: &str) -> Self {
        User {
            name: name.to_owned(),
            email: format!("{}@example.com", name.to_lowercase()),
            ..User::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Address {
    pub street: String,
    pub city: String,
    pub zip: String,
}

/// The Node.js client's test `User` (`test/Assets/Entities.ts`), for the ported Node tests:
/// nullable strings and two numbers, stored in `Users`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "Users")]
pub struct Person {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub last_name: Option<String>,
    #[serde(default)]
    pub address_id: Option<String>,
    #[serde(default)]
    pub count: i32,
    #[serde(default)]
    pub age: i32,
}

impl Person {
    pub fn named(name: &str) -> Self {
        Person {
            name: Some(name.to_owned()),
            ..Person::default()
        }
    }

    pub fn with_id(id: &str, name: &str) -> Self {
        Person {
            id: Some(id.to_owned()),
            ..Person::named(name)
        }
    }
}

/// A store for the test database with conventions changed by `configure`.
pub fn store_with(
    db: &ravendb_test_driver::TestDatabase,
    configure: impl FnOnce(DocumentConventionsBuilder) -> DocumentConventionsBuilder,
) -> std::result::Result<DocumentStore, Box<dyn std::error::Error>> {
    let conventions = configure(DocumentConventions::builder()).build()?;
    Ok(db.store_builder()?.conventions(conventions).initialize()?)
}

/// Whether the store's HTTP cache holds the response to the request a session loads `id`
/// with (`GET /databases/{db}/docs?&id={id}`).
pub fn is_cached(store: &DocumentStore, id: &str) -> ravendb_client::Result<bool> {
    let executor = store.request_executor(None)?;
    let Some(nodes) = executor.topology_nodes() else {
        return Ok(false);
    };
    let id = id.replace('/', "%2F");
    Ok(nodes.iter().any(|node| {
        let url = format!("{}/databases/{}/docs?&id={id}", node.url, node.database);
        executor.cache().get(&url).payload().is_some()
    }))
}

/// A type with no id field: the handle knows its id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct Company {
    pub name: String,
    #[serde(default)]
    pub employees: u32,
}

/// Writes a document with raw commands, as another client would.
pub async fn put_raw(
    store: &DocumentStore,
    id: &str,
    collection: &str,
    mut body: Value,
) -> ravendb_client::Result<()> {
    body["@metadata"] = json!({ "@collection": collection });
    let mut put = PutDocumentCommand::new(id, None, &body)?;
    store.request_executor(None)?.execute(&mut put, None).await
}

/// The document as stored on the server (with `@metadata`), read with raw commands.
pub async fn raw(store: &DocumentStore, id: &str) -> ravendb_client::Result<Option<Value>> {
    let mut get = GetDocumentsCommand::new(id);
    store
        .request_executor(None)?
        .execute(&mut get, None)
        .await?;
    Ok(get
        .into_result()
        .and_then(|result| result.results.into_iter().next())
        .filter(|document| !document.is_null()))
}

/// The change vector of the stored document.
pub async fn change_vector(store: &DocumentStore, id: &str) -> ravendb_client::Result<String> {
    let document = raw(store, id).await?.expect("the document exists");
    Ok(document["@metadata"]["@change-vector"]
        .as_str()
        .expect("a change vector")
        .to_owned())
}

/// users/1 (Alice, works at companies/1), users/2 (Bob), companies/1 (Acme): the spike's
/// fixture.
pub async fn seed(store: &DocumentStore) -> ravendb_client::Result<()> {
    put_raw(
        store,
        "users/1",
        "Users",
        json!({ "Name": "Alice", "Email": "alice@example.com", "CompanyId": "companies/1",
                "Address": { "Street": "1 Main St", "City": "Hadera", "Zip": "38000" },
                "Tags": ["admin"] }),
    )
    .await?;
    put_raw(
        store,
        "users/2",
        "Users",
        json!({ "Name": "Bob", "Email": "bob@example.com" }),
    )
    .await?;
    put_raw(
        store,
        "companies/1",
        "Companies",
        json!({ "Name": "Acme", "Employees": 10 }),
    )
    .await
}
