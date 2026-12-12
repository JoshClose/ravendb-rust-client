//! Entity types and fixtures shared by the scenarios, the proofs and the measurements.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::common::{Document, Store};
use crate::server::FakeServer;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Address {
    pub street: String,
    pub city: String,
    pub zip: String,
}

impl Document for User {
    const COLLECTION: &'static str = "Users";
    const ID_FIELD: Option<&'static str> = Some("Id");

    fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    fn set_id(&mut self, id: &str) {
        self.id = Some(id.to_owned());
    }
}

/// A type with no id field. Design (a) doesn't need one (the handle knows its id); design (b)
/// needs the id passed separately on every store.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Company {
    pub name: String,
    #[serde(default)]
    pub employees: u32,
}

impl Document for Company {
    const COLLECTION: &'static str = "Companies";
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

/// users/1 (Alice, works at companies/1), users/2 (Bob), companies/1 (Acme).
pub fn seeded() -> (FakeServer, Store) {
    let server = FakeServer::new();
    server.put_raw(
        "users/1",
        "Users",
        json!({ "Name": "Alice", "Email": "alice@example.com", "CompanyId": "companies/1",
                "Address": { "Street": "1 Main St", "City": "Hadera", "Zip": "38000" },
                "Tags": ["admin"] }),
    );
    server.put_raw(
        "users/2",
        "Users",
        json!({ "Name": "Bob", "Email": "bob@example.com" }),
    );
    server.put_raw(
        "companies/1",
        "Companies",
        json!({ "Name": "Acme", "Employees": 10 }),
    );
    let store = Store::new(server.clone());
    (server, store)
}

/// A server with `n` users, ids `users/0` .. `users/{n-1}`.
pub fn seeded_with_users(n: usize) -> (FakeServer, Store) {
    let server = FakeServer::new();
    for i in 0..n {
        server.put_raw(
            &format!("users/{i}"),
            "Users",
            json!({
                "Name": format!("User {i}"),
                "Email": format!("user{i}@example.com"),
                "CompanyId": format!("companies/{}", i % 50),
                "Visits": i % 7,
                "Score": (i as f64) / 3.0,
                // Every model field is present: a missing one would be written as a
                // NewField by the first full diff (see scenario s21).
                "LastModifiedBy": null,
                "Address": { "Street": format!("{i} Main St"), "City": "Hadera", "Zip": "38000" },
                "Tags": ["a", "b", "c"],
            }),
        );
    }
    let store = Store::new(server.clone());
    (server, store)
}
