//! Port of `Raven.Client/Documents/Identity/AsyncMultiDatabaseHiLoIdGenerator.cs` and
//! `IHiLoIdGenerator.cs`.

use super::{MultiTypeHiLoIdGenerator, StoreRef, lock};
use crate::DocumentStore;
use crate::documents::conventions::{EntityRef, EntityType};
use crate::documents::document_store::WeakDocumentStore;
use crate::exceptions::{Error, Result};
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::sync::Mutex;

/// Generates HiLo ids for every database of a store, with one [`MultiTypeHiLoIdGenerator`]
/// per database (C#'s `AsyncMultiDatabaseHiLoIdGenerator` and `IHiLoIdGenerator`).
///
/// The store creates one at initialization, uses it for new documents and returns its unused
/// ranges when it closes; get it with
/// [`DocumentStore::hilo_id_generator`](crate::DocumentStore::hilo_id_generator).
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let next = store.hilo_id_generator()?.generate_next_id_for(None, "Users").await?;
/// let id = format!("users/{next}");
/// # Ok(()) }
/// ```
pub struct MultiDatabaseHiLoIdGenerator {
    store: StoreRef,
    generators: Mutex<HashMap<String, MultiTypeHiLoIdGenerator>>,
}

impl MultiDatabaseHiLoIdGenerator {
    /// Port of `AsyncMultiDatabaseHiLoIdGenerator(store)`.
    pub fn new(store: &DocumentStore) -> Self {
        Self::with_store(StoreRef::Strong(store.clone()))
    }

    /// The store's own generator, which holds the store weakly.
    pub(crate) fn for_store(store: WeakDocumentStore) -> Self {
        Self::with_store(StoreRef::Weak(store))
    }

    fn with_store(store: StoreRef) -> Self {
        Self {
            store,
            generators: Mutex::new(HashMap::new()),
        }
    }

    /// The generator for `database` (the store's database when `None`), created on first
    /// use.
    fn generator_for(&self, database: Option<&str>) -> Result<MultiTypeHiLoIdGenerator> {
        let store = self.store.get()?;
        let database = store.get_database(database)?;
        let mut generators = lock(&self.generators);
        if let Some(generator) = generators.get(database) {
            return Ok(generator.clone());
        }
        let generator =
            MultiTypeHiLoIdGenerator::with_store(self.store.clone(), Some(database.to_owned()))?;
        generators.insert(database.to_owned(), generator.clone());
        Ok(generator)
    }

    /// Port of `GenerateDocumentIdAsync(database, entity)`: the next id for `entity` in
    /// `database` (the store's database when `None`), such as `users/1-A`. `None` when the
    /// entity has no collection.
    pub fn generate_document_id(
        &self,
        database: Option<&str>,
        entity: EntityRef<'_>,
    ) -> impl Future<Output = Result<Option<String>>> + Send + use<> {
        // C# 7.2 keeps calling the obsolete entity overload here until RavenDB 8.0.
        #[allow(deprecated)]
        let future = self
            .generator_for(database)
            .map(|generator| generator.generate_document_id(entity));
        async move { future?.await }
    }

    /// Port of `GenerateDocumentIdAsync(database, Type)`: the next id for the collection of a
    /// type (from the store's conventions). `None` when the type has no collection.
    pub async fn generate_document_id_for_type(
        &self,
        database: Option<&str>,
        entity_type: &EntityType,
    ) -> Result<Option<String>> {
        let collection_name = self
            .store
            .get()?
            .conventions()
            .collection_name(entity_type)?;
        let Some(collection_name) = collection_name else {
            return Ok(None);
        };
        self.generate_document_id_for_collection(database, &collection_name)
            .await
    }

    /// Port of `GenerateDocumentIdAsync(database, collectionName)`: the next id for a
    /// collection in `database` (the store's database when `None`), such as `users/1-A` for
    /// `Users`. `None` for an empty name.
    pub async fn generate_document_id_for_collection(
        &self,
        database: Option<&str>,
        collection_name: &str,
    ) -> Result<Option<String>> {
        let generator = self.generator_for(database)?;
        generator
            .generate_document_id_for_collection(collection_name)
            .await
    }

    /// Port of `GenerateNextIdForAsync(database, collectionName)`: the next number for a
    /// collection, for building ids by hand.
    pub async fn generate_next_id_for(
        &self,
        database: Option<&str>,
        collection_name: &str,
    ) -> Result<i64> {
        let generator = self.generator_for(database)?;
        generator.generate_next_id_for(collection_name).await
    }

    /// Port of `GenerateNextIdForAsync(database, Type)`: the next number for the collection
    /// of a type (from the store's conventions).
    pub async fn generate_next_id_for_type(
        &self,
        database: Option<&str>,
        entity_type: &EntityType,
    ) -> Result<i64> {
        let collection_name = self
            .store
            .get()?
            .conventions()
            .collection_name(entity_type)?;
        self.generate_next_id_for(database, &require_collection(collection_name, entity_type)?)
            .await
    }

    /// Port of `GenerateNextIdForAsync(database, object)`: the next number for the collection
    /// of an entity (from the store's conventions).
    pub async fn generate_next_id_for_entity(
        &self,
        database: Option<&str>,
        entity: EntityRef<'_>,
    ) -> Result<i64> {
        let collection_name = self
            .store
            .get()?
            .conventions()
            .collection_name_for_entity(entity)?;
        let collection_name = require_collection(collection_name, entity.entity_type())?;
        self.generate_next_id_for(database, &collection_name).await
    }

    /// Port of `ReturnUnusedRange`: returns the unused part of every range, database by
    /// database. Stops at the first failure, as C# does.
    pub async fn return_unused_range(&self) -> Result<()> {
        let generators: Vec<MultiTypeHiLoIdGenerator> =
            lock(&self.generators).values().cloned().collect();
        for generator in generators {
            generator.return_unused_range().await?;
        }
        Ok(())
    }
}

/// C# passes a null collection name on and fails with a `NullReferenceException`; this says
/// why instead.
fn require_collection(collection_name: Option<String>, entity_type: &EntityType) -> Result<String> {
    collection_name.ok_or_else(|| {
        Error::invalid_argument(format!(
            "Cannot generate a HiLo id for {}: the type has no collection",
            entity_type.name()
        ))
    })
}

impl fmt::Debug for MultiDatabaseHiLoIdGenerator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MultiDatabaseHiLoIdGenerator")
            .field(
                "databases",
                &lock(&self.generators).keys().collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}
