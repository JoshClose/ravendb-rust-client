//! An in-memory stand-in for a RavenDB database: documents as JSON with change vectors, GET
//! with includes, a simple collection query, transactional batches with optimistic
//! concurrency, server-generated ids and HiLo ranges.
//!
//! Every request awaits `tokio::task::yield_now()` first, so session futures have real
//! suspension points, as they will over HTTP. The state lock is a std `Mutex` that is never
//! held across an `.await`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Map, Value, json};

use crate::common::{Error, Metadata, id_key, meta};

/// A batch command (`ICommandData`).
#[derive(Debug, Clone)]
pub enum Command {
    Put {
        id: String,
        change_vector: Option<String>,
        document: Value,
    },
    Delete {
        id: String,
        change_vector: Option<String>,
    },
    /// A stand-in for `PatchCommandData`: sets top-level fields.
    Patch {
        id: String,
        change_vector: Option<String>,
        set: Map<String, Value>,
    },
}

impl Command {
    pub fn id(&self) -> &str {
        match self {
            Command::Put { id, .. } | Command::Delete { id, .. } | Command::Patch { id, .. } => id,
        }
    }

    fn change_vector(&self) -> Option<&str> {
        match self {
            Command::Put { change_vector, .. }
            | Command::Delete { change_vector, .. }
            | Command::Patch { change_vector, .. } => change_vector.as_deref(),
        }
    }

    pub fn summary(&self) -> String {
        let kind = match self {
            Command::Put { .. } => "PUT",
            Command::Delete { .. } => "DELETE",
            Command::Patch { .. } => "PATCH",
        };
        format!("{kind} {}", self.id())
    }
}

#[derive(Debug, Default)]
pub struct GetResult {
    pub results: Vec<Option<Value>>,
    /// id → document, or `null` for an include that doesn't exist
    pub includes: Map<String, Value>,
}

#[derive(Debug, Default)]
pub struct QueryResult {
    pub results: Vec<Value>,
    pub includes: Map<String, Value>,
}

struct StoredDoc {
    id: String,
    body: Map<String, Value>,
    metadata: Metadata,
    change_vector: String,
    last_modified: String,
}

impl StoredDoc {
    fn to_json(&self) -> Value {
        let mut metadata = self.metadata.clone();
        metadata.insert(meta::ID.into(), self.id.clone().into());
        metadata.insert(
            meta::CHANGE_VECTOR.into(),
            self.change_vector.clone().into(),
        );
        metadata.insert(
            meta::LAST_MODIFIED.into(),
            self.last_modified.clone().into(),
        );
        let mut doc = self.body.clone();
        doc.insert(meta::KEY.into(), Value::Object(metadata));
        Value::Object(doc)
    }

    fn collection(&self) -> &str {
        self.metadata
            .get(meta::COLLECTION)
            .and_then(Value::as_str)
            .unwrap_or("@empty")
    }
}

#[derive(Default)]
struct State {
    docs: HashMap<String, StoredDoc>,
    etag: u64,
    hilo: HashMap<String, u64>,
    identities: HashMap<String, u64>,
    requests: u64,
    batches: Vec<Vec<String>>,
}

impl State {
    fn next_etag(&mut self) -> (String, String) {
        self.etag += 1;
        let cv = format!("A:{}-spike", self.etag);
        let last_modified = format!(
            "2026-12-11T00:{:02}:{:02}.0000000Z",
            (self.etag / 60) % 60,
            self.etag % 60
        );
        (cv, last_modified)
    }

    fn put(&mut self, id: &str, document: &Value) -> (String, String, String, String) {
        let mut body = match document {
            Value::Object(m) => m.clone(),
            _ => Map::new(),
        };
        let mut metadata = match body.remove(meta::KEY) {
            Some(Value::Object(m)) => m,
            _ => Metadata::new(),
        };
        for reserved in [meta::ID, meta::CHANGE_VECTOR, meta::LAST_MODIFIED] {
            metadata.remove(reserved);
        }
        let id = if id.ends_with('/') || id.is_empty() {
            format!("{id}{:019}-A", self.etag + 1)
        } else if let Some(prefix) = id.strip_suffix('|') {
            let n = self.identities.entry(id_key(prefix)).or_insert(0);
            *n += 1;
            format!("{prefix}/{n}")
        } else {
            id.to_owned()
        };
        let key = id_key(&id);
        if !metadata.contains_key(meta::COLLECTION) {
            let existing = self.docs.get(&key).map(|d| d.collection().to_owned());
            metadata.insert(
                meta::COLLECTION.into(),
                existing.unwrap_or_else(|| "@empty".into()).into(),
            );
        }
        let collection = metadata[meta::COLLECTION]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let (cv, last_modified) = self.next_etag();
        self.docs.insert(
            key,
            StoredDoc {
                id: id.clone(),
                body,
                metadata,
                change_vector: cv.clone(),
                last_modified: last_modified.clone(),
            },
        );
        (id, cv, collection, last_modified)
    }

    fn includes(&self, docs: &[&StoredDoc], paths: &[String]) -> Map<String, Value> {
        let mut includes = Map::new();
        for doc in docs {
            for path in paths {
                let Some(id) = doc.body.get(path).and_then(Value::as_str) else {
                    continue;
                };
                let included = self
                    .docs
                    .get(&id_key(id))
                    .map_or(Value::Null, StoredDoc::to_json);
                includes.insert(id.to_owned(), included);
            }
        }
        includes
    }
}

#[derive(Clone, Default)]
pub struct FakeServer {
    state: Arc<Mutex<State>>,
}

impl FakeServer {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Stands in for the HTTP round trip.
    async fn network(&self) {
        tokio::task::yield_now().await;
    }

    /// `GetDocumentsCommand`
    pub async fn get(&self, ids: &[String], includes: &[String]) -> GetResult {
        self.network().await;
        let mut state = self.lock();
        state.requests += 1;
        let found: Vec<Option<&StoredDoc>> =
            ids.iter().map(|id| state.docs.get(&id_key(id))).collect();
        let present: Vec<&StoredDoc> = found.iter().flatten().copied().collect();
        GetResult {
            includes: state.includes(&present, includes),
            results: found.iter().map(|d| d.map(StoredDoc::to_json)).collect(),
        }
    }

    /// A collection query with an optional equality filter on a top-level field.
    pub async fn query(
        &self,
        collection: &str,
        filter: Option<(&str, &Value)>,
        includes: &[String],
    ) -> QueryResult {
        self.network().await;
        let mut state = self.lock();
        state.requests += 1;
        let mut matches: Vec<&StoredDoc> = state
            .docs
            .values()
            .filter(|d| d.collection().eq_ignore_ascii_case(collection))
            .filter(|d| filter.is_none_or(|(field, value)| d.body.get(field) == Some(value)))
            .collect();
        matches.sort_by(|a, b| a.id.cmp(&b.id));
        QueryResult {
            includes: state.includes(&matches, includes),
            results: matches.iter().map(|d| d.to_json()).collect(),
        }
    }

    /// `SingleNodeBatchCommand`: all or nothing, with optimistic concurrency.
    pub async fn batch(&self, commands: &[Command]) -> Result<Vec<Value>, Error> {
        self.network().await;
        let mut state = self.lock();
        state.requests += 1;
        state
            .batches
            .push(commands.iter().map(Command::summary).collect());

        // Validate every change vector before applying anything (the batch is a transaction).
        for command in commands {
            let Some(expected) = command.change_vector() else {
                continue;
            };
            let actual = state
                .docs
                .get(&id_key(command.id()))
                .map(|d| d.change_vector.clone());
            let ok = match &actual {
                // An empty change vector means "the document must not exist".
                None => expected.is_empty(),
                Some(actual) => actual == expected,
            };
            if !ok {
                return Err(Error::Concurrency {
                    id: command.id().to_owned(),
                    expected: Some(expected.to_owned()),
                    actual,
                });
            }
        }

        let mut results = Vec::with_capacity(commands.len());
        for command in commands {
            let result = match command {
                Command::Put { id, document, .. } => {
                    let (id, cv, collection, last_modified) = state.put(id, document);
                    json!({
                        "Type": "PUT",
                        meta::ID: id,
                        meta::CHANGE_VECTOR: cv,
                        meta::COLLECTION: collection,
                        meta::LAST_MODIFIED: last_modified,
                    })
                }
                Command::Delete { id, .. } => {
                    let deleted = state.docs.remove(&id_key(id)).is_some();
                    json!({ "Type": "DELETE", meta::ID: id, "Deleted": deleted })
                }
                Command::Patch { id, set, .. } => {
                    let (cv, last_modified) = state.next_etag();
                    match state.docs.get_mut(&id_key(id)) {
                        None => {
                            json!({ "Type": "PATCH", "Id": id, "PatchStatus": "DocumentDoesNotExist" })
                        }
                        Some(doc) => {
                            for (k, v) in set {
                                doc.body.insert(k.clone(), v.clone());
                            }
                            doc.change_vector = cv.clone();
                            doc.last_modified = last_modified.clone();
                            json!({
                                "Type": "PATCH",
                                "Id": doc.id,
                                "ChangeVector": cv,
                                "LastModified": last_modified,
                                "PatchStatus": "Patched",
                                "ModifiedDocument": doc.to_json(),
                            })
                        }
                    }
                }
            };
            results.push(result);
        }
        Ok(results)
    }

    /// `NextHiLoCommand`: reserves 32 ids.
    pub async fn next_hilo_range(&self, collection: &str) -> (u64, u64) {
        self.network().await;
        let mut state = self.lock();
        state.requests += 1;
        let last = state.hilo.entry(id_key(collection)).or_insert(0);
        let low = *last + 1;
        *last += 32;
        (low, *last)
    }

    // --- test helpers: they don't count as requests -------------------------------------------

    /// Number of requests served so far.
    pub fn request_count(&self) -> u64 {
        self.lock().requests
    }

    /// Summaries ("PUT users/1-A") of the commands in the last batch.
    pub fn last_batch(&self) -> Vec<String> {
        self.lock().batches.last().cloned().unwrap_or_default()
    }

    pub fn batch_count(&self) -> usize {
        self.lock().batches.len()
    }

    /// The stored document with its metadata.
    pub fn raw(&self, id: &str) -> Option<Value> {
        self.lock().docs.get(&id_key(id)).map(StoredDoc::to_json)
    }

    /// Writes a document directly, as another client would.
    pub fn put_raw(&self, id: &str, collection: &str, mut body: Value) -> String {
        if let Value::Object(m) = &mut body {
            m.insert(meta::KEY.into(), json!({ meta::COLLECTION: collection }));
        }
        let mut state = self.lock();
        state.put(id, &body).1
    }

    pub fn len(&self) -> usize {
        self.lock().docs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
