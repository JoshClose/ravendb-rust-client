//! Port of `Raven.Client/Documents/Identity/AsyncMultiTypeHiLoIdGenerator.cs`.

use super::{HiLoIdGenerator, StoreRef, lock};
use crate::DocumentStore;
use crate::documents::conventions::{DocumentConventions, EntityRef};
use crate::exceptions::Result;
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex};

/// Generates HiLo ids for every collection of one database, with one [`HiLoIdGenerator`] per
/// id prefix (C#'s `AsyncMultiTypeHiLoIdGenerator`). Clones share the generators.
///
/// The collection and prefix of an entity come from the conventions of the database's
/// request executor. When their identity-parts separator changes, the generators are
/// replaced and their unused ranges returned.
#[derive(Clone)]
pub struct MultiTypeHiLoIdGenerator {
    inner: Arc<Inner>,
}

struct Inner {
    store: StoreRef,
    database: Option<String>,
    state: Mutex<State>,
}

struct State {
    identity_parts_separator: char,
    generators: HashMap<String, HiLoIdGenerator>,
}

impl MultiTypeHiLoIdGenerator {
    /// Port of `AsyncMultiTypeHiLoIdGenerator(store, dbName)`: generators for `database` (the
    /// store's database when `None`). Fails if the store has no request executor for it.
    pub fn new(store: &DocumentStore, database: Option<&str>) -> Result<Self> {
        Self::with_store(StoreRef::Strong(store.clone()), database.map(str::to_owned))
    }

    pub(super) fn with_store(store: StoreRef, database: Option<String>) -> Result<Self> {
        let identity_parts_separator = store
            .get()?
            .request_executor(database.as_deref())?
            .conventions()
            .identity_parts_separator();
        Ok(Self {
            inner: Arc::new(Inner {
                store,
                database,
                state: Mutex::new(State {
                    identity_parts_separator,
                    generators: HashMap::new(),
                }),
            }),
        })
    }

    /// The conventions of the database's request executor (C#'s `Conventions`).
    fn conventions(&self) -> Result<DocumentConventions> {
        Ok(self
            .inner
            .store
            .get()?
            .request_executor(self.inner.database.as_deref())?
            .conventions()
            .clone())
    }

    /// Port of `GenerateDocumentIdAsync(object)`: the next id for `entity`'s collection, such
    /// as `users/1-A`. `None` when the entity has no collection.
    #[deprecated(
        note = "use `generate_document_id_for_collection`; RavenDB 8.0 removes the entity overload"
    )]
    pub fn generate_document_id(
        &self,
        entity: EntityRef<'_>,
    ) -> impl Future<Output = Result<Option<String>>> + Send + use<> {
        // Read what the entity decides before the first await, so the future doesn't borrow it.
        let prepared = self.conventions().and_then(|conventions| {
            let collection = conventions.collection_name_for_entity(entity)?;
            Ok((conventions, collection))
        });
        let this = self.clone();
        async move {
            let (conventions, collection) = prepared?;
            this.document_id_for(&conventions, collection.as_deref())
                .await
        }
    }

    /// Port of `GenerateDocumentIdAsync(string collectionName)`: the next id for a collection,
    /// such as `users/1-A` for `Users`. `None` for an empty name.
    pub async fn generate_document_id_for_collection(
        &self,
        collection_name: &str,
    ) -> Result<Option<String>> {
        let conventions = self.conventions()?;
        self.document_id_for(&conventions, Some(collection_name))
            .await
    }

    async fn document_id_for(
        &self,
        conventions: &DocumentConventions,
        collection: Option<&str>,
    ) -> Result<Option<String>> {
        let identity_parts_separator = conventions.identity_parts_separator();
        if lock(&self.inner.state).identity_parts_separator != identity_parts_separator {
            self.maybe_refresh(identity_parts_separator).await;
        }
        // Ignore empty tags.
        let Some(collection) = collection.filter(|c| !c.is_empty()) else {
            return Ok(None);
        };
        let tag = conventions.transform_type_collection_name_to_document_id_prefix(collection);
        self.generator_for(&tag)
            .generate_document_id()
            .await
            .map(Some)
    }

    /// Port of `MaybeRefresh`: replaces the generators after the separator changed and
    /// returns their ranges, ignoring failures.
    async fn maybe_refresh(&self, identity_parts_separator: char) {
        let generators: Vec<HiLoIdGenerator> = {
            let mut state = lock(&self.inner.state);
            if state.identity_parts_separator == identity_parts_separator {
                return;
            }
            state.identity_parts_separator = identity_parts_separator;
            state
                .generators
                .drain()
                .map(|(_, generator)| generator)
                .collect()
        };
        let _ = return_unused_ranges(generators).await;
    }

    /// Port of `GenerateNextIdForAsync(collectionName)`: the next number for a collection.
    pub async fn generate_next_id_for(&self, collection_name: &str) -> Result<i64> {
        let tag = self
            .conventions()?
            .transform_type_collection_name_to_document_id_prefix(collection_name);
        Ok(self.generator_for(&tag).next_id().await?.id)
    }

    /// The generator for a tag, created on first use (C#'s `CreateGeneratorFor`).
    fn generator_for(&self, tag: &str) -> HiLoIdGenerator {
        let mut state = lock(&self.inner.state);
        let identity_parts_separator = state.identity_parts_separator;
        state
            .generators
            .entry(tag.to_owned())
            .or_insert_with(|| {
                HiLoIdGenerator::with_store(
                    tag.to_owned(),
                    self.inner.store.clone(),
                    self.inner.database.clone(),
                    identity_parts_separator,
                )
            })
            .clone()
    }

    /// Port of `ReturnUnusedRange`: returns the unused part of every generator's range. Stops
    /// at the first failure, as C# does.
    pub async fn return_unused_range(&self) -> Result<()> {
        let generators: Vec<HiLoIdGenerator> = lock(&self.inner.state)
            .generators
            .values()
            .cloned()
            .collect();
        return_unused_ranges(generators).await
    }
}

async fn return_unused_ranges(generators: Vec<HiLoIdGenerator>) -> Result<()> {
    for generator in generators {
        generator.return_unused_range().await?;
    }
    Ok(())
}

impl fmt::Debug for MultiTypeHiLoIdGenerator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MultiTypeHiLoIdGenerator")
            .field("database", &self.inner.database)
            .finish_non_exhaustive()
    }
}
