//! Entity types and helpers shared by the query tests.

#![allow(dead_code)]

use ravendb_client::constants::documents::indexing::SIDE_BY_SIDE_INDEX_NAME_PREFIX;
use ravendb_client::documents::indexes::IndexState;
use ravendb_client::documents::operations::GetStatisticsOperation;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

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

/// Port of the Node.js test driver's `waitForIndexing`: polls the database statistics until
/// no enabled index is stale or waiting to replace another, failing if an index errored.
pub async fn wait_for_indexing(store: &DocumentStore) -> Result<()> {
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

/// The users of the Node.js client's `QueryTest.ts`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct User {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub last_name: Option<String>,
    #[serde(default)]
    pub age: i32,
    #[serde(default)]
    pub address_id: Option<String>,
}

impl User {
    pub fn new(name: &str, age: i32) -> Self {
        User {
            name: name.to_owned(),
            age,
            ..User::default()
        }
    }
}

/// Stores `entities` in one session and saves them.
pub async fn store_all<T: Document + Clone>(
    store: &DocumentStore,
    entities: impl IntoIterator<Item = (String, T)>,
) -> Result<()> {
    let mut session = store.open_session()?;
    for (id, entity) in entities {
        session.store_with_id(entity, id)?;
    }
    session.save_changes().await
}
