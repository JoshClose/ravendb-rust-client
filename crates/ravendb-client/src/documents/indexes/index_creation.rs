//! Port of `Raven.Client/Documents/Indexes/IndexCreation.cs`.
//!
//! Not ported: the overloads that scan an assembly for task classes (Rust has no reflection);
//! list the tasks instead.

use super::index_creation_task::definition_for_task;
use super::{IndexCreationTask, IndexDefinition, IndexPriority, IndexState};
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::indexes::PutIndexesOperation;
use crate::exceptions::Result;
use std::future::{Future, IntoFuture};
use std::pin::Pin;

/// Port of `IndexCreation`: deploys several indexes at once.
///
/// ```no_run
/// # use ravendb_client::documents::indexes::{IndexCreation, IndexCreationTask};
/// # async fn example(
/// #     store: ravendb_client::DocumentStore,
/// #     users_by_name: &dyn IndexCreationTask,
/// #     orders_totals: &dyn IndexCreationTask,
/// # ) -> ravendb_client::Result<()> {
/// IndexCreation::create_indexes(&store, &[users_by_name, orders_totals]).await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct IndexCreation;

impl IndexCreation {
    /// Port of `CreateIndexesAsync(indexes, store, conventions, database)`: puts every index
    /// in one request, as
    /// [`DocumentStore::execute_indexes`](crate::DocumentStore::execute_indexes) does. Since
    /// 7.2 there is no fallback to one index at a time: the server's error (an
    /// [`Error::IndexCompilation`](crate::Error::IndexCompilation) for an index that doesn't
    /// compile) is returned as it is, and no request is sent for an empty list.
    pub fn create_indexes<'a>(
        store: &'a DocumentStore,
        tasks: &'a [&'a dyn IndexCreationTask],
    ) -> CreateIndexes<'a> {
        CreateIndexes {
            store,
            tasks,
            conventions: None,
            database: None,
        }
    }

    /// Port of the internal `CreateIndexesToAdd`: the definitions of `tasks`, with their
    /// names and settings, and a priority and state of `Normal` unless the task sets them.
    pub fn create_indexes_to_add(
        tasks: &[&dyn IndexCreationTask],
        conventions: &DocumentConventions,
    ) -> Result<Vec<IndexDefinition>> {
        tasks
            .iter()
            .map(|task| {
                let mut definition = definition_for_task(*task, conventions)?;
                definition.priority = Some(task.priority().unwrap_or(IndexPriority::Normal));
                definition.state = Some(task.state().unwrap_or(IndexState::Normal));
                Ok(definition)
            })
            .collect()
    }
}

/// Deploys several indexes; from [`IndexCreation::create_indexes`]. Await it to send them.
#[must_use = "the indexes are deployed only when the builder is awaited"]
pub struct CreateIndexes<'a> {
    store: &'a DocumentStore,
    tasks: &'a [&'a dyn IndexCreationTask],
    conventions: Option<&'a DocumentConventions>,
    database: Option<String>,
}

impl<'a> CreateIndexes<'a> {
    /// Port of the `conventions` argument (by default the store's).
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
        // 7.2: store.ExecuteIndexesAsync(indexes, conventions, database).
        let mut execute = ExecuteIndexes::new(self.store, self.tasks);
        if let Some(conventions) = self.conventions {
            execute = execute.conventions(conventions);
        }
        if let Some(database) = self.database {
            execute = execute.database(database);
        }
        execute.await
    }
}

impl<'a> IntoFuture for CreateIndexes<'a> {
    type Output = Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.run())
    }
}

impl std::fmt::Debug for CreateIndexes<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreateIndexes")
            .field("indexes", &self.tasks.len())
            .field("database", &self.database)
            .finish_non_exhaustive()
    }
}

/// Deploys several indexes in one request; from
/// [`DocumentStore::execute_indexes`](crate::DocumentStore::execute_indexes). Await it to
/// send them.
#[must_use = "the indexes are deployed only when the builder is awaited"]
pub struct ExecuteIndexes<'a> {
    store: &'a DocumentStore,
    tasks: &'a [&'a dyn IndexCreationTask],
    conventions: Option<&'a DocumentConventions>,
    database: Option<String>,
}

impl<'a> ExecuteIndexes<'a> {
    pub(crate) fn new(store: &'a DocumentStore, tasks: &'a [&'a dyn IndexCreationTask]) -> Self {
        Self {
            store,
            tasks,
            conventions: None,
            database: None,
        }
    }

    /// Port of the `conventions` argument (7.2): the conventions the definitions are
    /// created with (by default the store's).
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
        let conventions = self.conventions.unwrap_or(self.store.conventions());
        let database = self
            .store
            .get_database(self.database.as_deref())?
            .to_owned();
        let indexes = IndexCreation::create_indexes_to_add(self.tasks, conventions)?;
        // 7.2: nothing to send for no indexes.
        if indexes.is_empty() {
            return Ok(());
        }
        self.store
            .maintenance()
            .for_database(&database)
            .send(PutIndexesOperation::new(indexes))
            .await?;
        Ok(())
    }
}

impl<'a> IntoFuture for ExecuteIndexes<'a> {
    type Output = Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.run())
    }
}

impl std::fmt::Debug for ExecuteIndexes<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExecuteIndexes")
            .field("indexes", &self.tasks.len())
            .field("database", &self.database)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::indexes::test_tasks::{
        DtosByVector, UsersByName, UsersByNameJs, UsersFull, definition_fixture,
    };

    #[test]
    fn creates_the_definitions_csharp_puts() {
        let conventions = DocumentConventions::default();
        let tasks: [&dyn IndexCreationTask; 4] =
            [&UsersByName, &UsersFull, &UsersByNameJs, &DtosByVector];
        let definitions = IndexCreation::create_indexes_to_add(&tasks, &conventions).unwrap();
        for (definition, fixture) in definitions.iter().zip([
            "task_users_by_name_put",
            "task_users_full_put",
            "task_users_by_name_js_put",
            "task_dtos_by_vector_put",
        ]) {
            assert_eq!(
                serde_json::to_string(definition).unwrap(),
                definition_fixture(fixture),
                "{fixture}"
            );
        }
    }

    #[test]
    fn task_settings_match_the_csharp_definitions() {
        // C#'s CreateIndexDefinition already holds the task's settings; with the name and
        // settings applied (but not CreateIndexesToAdd's defaults) the Rust tasks match.
        let conventions = DocumentConventions::default();
        for (task, fixture) in [
            (&UsersByName as &dyn IndexCreationTask, "task_users_by_name"),
            (&UsersFull, "task_users_full"),
            (&UsersByNameJs, "task_users_by_name_js"),
            (&DtosByVector, "task_dtos_by_vector"),
        ] {
            let definition = crate::documents::indexes::index_creation_task::definition_for_task(
                task,
                &conventions,
            )
            .unwrap();
            assert_eq!(
                serde_json::to_string(&definition).unwrap(),
                definition_fixture(fixture),
                "{fixture}"
            );
        }
    }
}
