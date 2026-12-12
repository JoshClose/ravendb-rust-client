//! Port of `Raven.Client/Documents/Indexes/AbstractIndexCreationTask.cs`
//! (`IAbstractIndexCreationTask`, `AbstractIndexCreationTaskBase`, `AbstractIndexCreationTask`
//! and `AbstractCommonApiForIndexes`), `AbstractGenericIndexCreationTask.cs`,
//! `AbstractMultiMapIndexCreationTask.cs` and `AbstractJavaScriptIndexCreationTask.cs`, and
//! of `DocumentStoreBase.ExecuteIndex(Async)` and `ExecuteIndexes(Async)`.
//!
//! The C# task classes differ in how they turn LINQ expressions into maps; with string maps
//! (ADR-0003) they are one trait, [`IndexCreationTask`], whose definition usually comes from
//! an [`IndexDefinitionBuilder`](super::IndexDefinitionBuilder).
//!
//! Not ported: the server-side markers (`LoadDocument`, `CreateField`, `MetadataFor`,
//! `Recurse`, and in 7.2 `CreateVector` and `LoadVector`, …), which only exist so LINQ maps
//! compile in C#; write them in the map text. The tasks' `Vector(field, …)` is
//! [`IndexDefinitionBuilder::vector`](super::IndexDefinitionBuilder::vector).

use super::{
    IndexDefinition, IndexDeploymentMode, IndexLockMode, IndexPriority, IndexState,
    SearchEngineType,
};
use crate::constants;
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::data_archival::ArchivedDataProcessingBehavior;
use crate::documents::operations::indexes::PutIndexesOperation;
use crate::exceptions::Result;
use std::future::{Future, IntoFuture};
use std::pin::Pin;

/// A static index defined in code (C#'s `AbstractIndexCreationTask` and its variants).
///
/// Implement [`index_name`](Self::index_name) and
/// [`create_index_definition`](Self::create_index_definition); the other methods are the C#
/// task's optional settings, applied when the index is deployed with
/// [`execute`](Self::execute), [`DocumentStore::execute_index`] or
/// [`IndexCreation::create_indexes`](super::IndexCreation::create_indexes).
///
/// ```no_run
/// use ravendb_client::DocumentConventions;
/// use ravendb_client::documents::indexes::{
///     FieldIndexing, IndexCreationTask, IndexDefinition, IndexPriority,
/// };
///
/// struct UsersByName;
///
/// impl IndexCreationTask for UsersByName {
///     fn index_name(&self) -> String {
///         "Users/ByName".into()
///     }
///
///     fn create_index_definition(
///         &self,
///         _conventions: &DocumentConventions,
///     ) -> ravendb_client::Result<IndexDefinition> {
///         IndexDefinition::builder(self.index_name())
///             .map("from u in docs.Users select new { u.Name }")
///             .index("Name", FieldIndexing::Search)
///             .build()
///     }
///
///     fn priority(&self) -> Option<IndexPriority> {
///         Some(IndexPriority::High)
///     }
/// }
///
/// # async fn example(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// UsersByName.execute(&store).await?;
/// # Ok(())
/// # }
/// ```
pub trait IndexCreationTask: Send + Sync {
    /// Port of `IndexName`. C# derives it from the class name
    /// (`Users_ByName` → `Users/ByName`); see [`index_name_for_type`].
    fn index_name(&self) -> String;

    /// Port of `CreateIndexDefinition`, with C#'s `Conventions` property as an argument
    /// (the store's, unless the caller passes others).
    fn create_index_definition(&self, conventions: &DocumentConventions)
    -> Result<IndexDefinition>;

    /// Port of `Priority`.
    fn priority(&self) -> Option<IndexPriority> {
        None
    }

    /// Port of `State`.
    fn state(&self) -> Option<IndexState> {
        None
    }

    /// Port of `LockMode`.
    fn lock_mode(&self) -> Option<IndexLockMode> {
        None
    }

    /// Port of `DeploymentMode`.
    fn deployment_mode(&self) -> Option<IndexDeploymentMode> {
        None
    }

    /// Port of `SearchEngineType`: sets `Indexing.Static.SearchEngineType` in the
    /// definition's configuration.
    fn search_engine_type(&self) -> Option<SearchEngineType> {
        None
    }

    /// Port of `ArchivedDataProcessingBehavior`.
    fn archived_data_processing_behavior(&self) -> Option<ArchivedDataProcessingBehavior> {
        None
    }

    /// Port of `IsMapReduce`: whether the index has a reduce. C# works it out from the
    /// task's `Reduce`; override it for map-reduce indexes.
    fn is_map_reduce(&self) -> bool {
        false
    }

    /// Port of `Execute(Async)`: creates or updates the index in the store's database. Set
    /// another database or other conventions on the returned builder before awaiting it.
    fn execute<'a>(&'a self, store: &'a DocumentStore) -> ExecuteIndex<'a>
    where
        Self: Sized,
    {
        ExecuteIndex::new(store, self)
    }
}

/// Port of `AbstractCommonApiForIndexes.IndexName`'s rule: a C# class name with `_` replaced
/// by `/`, so `Users_ByName` names the index `Users/ByName`.
///
/// ```
/// use ravendb_client::documents::indexes::index_name_for_type;
///
/// assert_eq!(index_name_for_type("Users_ByName"), "Users/ByName");
/// ```
pub fn index_name_for_type(type_name: &str) -> String {
    type_name.replace('_', "/")
}

/// The definition a task deploys: its own, with the name and the task's settings applied.
///
/// C#'s `ExecuteAsync` applies the lock mode, priority, state, archived-data behavior and
/// deployment mode when they are set (the C# definition builders already applied them and
/// the search engine). Here the task's definition is user code, so the search engine type is
/// applied too, as C#'s builders do.
pub(crate) fn definition_for_task(
    task: &dyn IndexCreationTask,
    conventions: &DocumentConventions,
) -> Result<IndexDefinition> {
    let mut definition = task.create_index_definition(conventions)?;
    definition.name = task.index_name();
    if let Some(lock_mode) = task.lock_mode() {
        definition.lock_mode = Some(lock_mode);
    }
    if let Some(priority) = task.priority() {
        definition.priority = Some(priority);
    }
    if let Some(state) = task.state() {
        definition.state = Some(state);
    }
    if let Some(behavior) = task.archived_data_processing_behavior() {
        definition.archived_data_processing_behavior = Some(behavior);
    }
    if let Some(deployment_mode) = task.deployment_mode() {
        definition.deployment_mode = Some(deployment_mode);
    }
    if let Some(search_engine_type) = task.search_engine_type() {
        definition.configuration.insert(
            constants::configuration::indexes::INDEXING_STATIC_SEARCH_ENGINE_TYPE.to_owned(),
            search_engine_type.as_str().to_owned(),
        );
    }
    Ok(definition)
}

/// Deploys one index; from [`IndexCreationTask::execute`] or
/// [`DocumentStore::execute_index`]. Await it to send the definition.
#[must_use = "the index is deployed only when the builder is awaited"]
pub struct ExecuteIndex<'a> {
    store: &'a DocumentStore,
    task: &'a dyn IndexCreationTask,
    conventions: Option<&'a DocumentConventions>,
    database: Option<String>,
}

impl<'a> ExecuteIndex<'a> {
    pub(crate) fn new(store: &'a DocumentStore, task: &'a dyn IndexCreationTask) -> Self {
        Self {
            store,
            task,
            conventions: None,
            database: None,
        }
    }

    /// Port of the `conventions` argument: the conventions passed to
    /// [`create_index_definition`](IndexCreationTask::create_index_definition) (by default
    /// those of the database's request executor).
    pub fn conventions(mut self, conventions: &'a DocumentConventions) -> Self {
        self.conventions = Some(conventions);
        self
    }

    /// Port of the `database` argument: deploys to `database` instead of the store's.
    pub fn database(mut self, database: impl Into<String>) -> Self {
        self.database = Some(database.into());
        self
    }

    async fn run(self) -> Result<()> {
        let database = self
            .store
            .get_database(self.database.as_deref())?
            .to_owned();
        let executor;
        let conventions = match self.conventions {
            Some(conventions) => conventions,
            None => {
                executor = self.store.request_executor(Some(&database))?;
                executor.conventions()
            }
        };
        let definition = definition_for_task(self.task, conventions)?;
        self.store
            .maintenance()
            .for_database(&database)
            .send(PutIndexesOperation::new([definition]))
            .await?;
        Ok(())
    }
}

impl<'a> IntoFuture for ExecuteIndex<'a> {
    type Output = Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.run())
    }
}

impl std::fmt::Debug for ExecuteIndex<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExecuteIndex")
            .field("index", &self.task.index_name())
            .field("database", &self.database)
            .finish_non_exhaustive()
    }
}

/// Port of `DocumentStoreBase.ExecuteIndex(Async)` and `ExecuteIndexes(Async)`.
impl DocumentStore {
    /// Port of `ExecuteIndexAsync`: deploys one index, as
    /// [`IndexCreationTask::execute`] does.
    pub fn execute_index<'a>(&'a self, task: &'a dyn IndexCreationTask) -> ExecuteIndex<'a> {
        // C# passes the store's conventions.
        ExecuteIndex::new(self, task).conventions(self.conventions())
    }

    /// Port of `ExecuteIndexesAsync`: deploys several indexes in one request (none for an
    /// empty list), as
    /// [`IndexCreation::create_indexes`](super::IndexCreation::create_indexes) does. Set
    /// other conventions or another database on the returned builder.
    pub fn execute_indexes<'a>(
        &'a self,
        tasks: &'a [&'a dyn IndexCreationTask],
    ) -> super::ExecuteIndexes<'a> {
        super::ExecuteIndexes::new(self, tasks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn derives_names_like_csharp() {
        let helpers: Value =
            serde_json::from_str(include_str!("../../../tests/fixtures/indexes/helpers.json"))
                .unwrap();
        for (type_name, index_name) in helpers["index_names"].as_object().unwrap() {
            assert_eq!(index_name_for_type(type_name), index_name.as_str().unwrap());
        }
    }

    struct Task;

    impl IndexCreationTask for Task {
        fn index_name(&self) -> String {
            "Users/ByName".into()
        }

        fn create_index_definition(
            &self,
            _conventions: &DocumentConventions,
        ) -> Result<IndexDefinition> {
            IndexDefinition::builder("ignored")
                .map("from u in docs.Users select new { u.Name }")
                .priority(IndexPriority::Low)
                .build()
        }

        fn priority(&self) -> Option<IndexPriority> {
            Some(IndexPriority::High)
        }

        fn deployment_mode(&self) -> Option<IndexDeploymentMode> {
            Some(IndexDeploymentMode::Rolling)
        }

        fn search_engine_type(&self) -> Option<SearchEngineType> {
            Some(SearchEngineType::Lucene)
        }
    }

    #[test]
    fn applies_the_task_settings() {
        let definition = definition_for_task(&Task, &DocumentConventions::default()).unwrap();
        assert_eq!(definition.name, "Users/ByName");
        assert_eq!(definition.priority, Some(IndexPriority::High));
        assert_eq!(
            definition.deployment_mode,
            Some(IndexDeploymentMode::Rolling)
        );
        assert_eq!(definition.state, None);
        assert_eq!(
            definition
                .configuration
                .value("Indexing.Static.SearchEngineType"),
            Some("Lucene")
        );
        assert!(!Task.is_map_reduce());
    }
}
