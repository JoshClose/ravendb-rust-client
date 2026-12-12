//! Deploying indexes with the blocking API: [`IndexCreation`], [`CreateIndexes`],
//! [`ExecuteIndex`] and [`ExecuteIndexes`].
//!
//! Index definitions and [`IndexCreationTask`] are the async API's, from
//! [`crate::documents::indexes`].

use crate::blocking::DocumentStore;
use crate::blocking::forward_builder;
use crate::blocking::runtime::Runtime;
use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::{
    CreateIndexes as AsyncCreateIndexes, ExecuteIndex as AsyncExecuteIndex,
    ExecuteIndexes as AsyncExecuteIndexes, IndexCreation as AsyncIndexCreation, IndexCreationTask,
    IndexDefinition,
};
use crate::exceptions::Result;
use std::fmt;

/// The blocking form of [`crate::documents::indexes::IndexCreation`]: deploys index
/// creation tasks.
///
/// ```no_run
/// # use ravendb_client::documents::indexes::IndexCreationTask;
/// # fn demo(
/// #     store: ravendb_client::blocking::DocumentStore,
/// #     users_by_name: &dyn IndexCreationTask,
/// #     orders_by_company: &dyn IndexCreationTask,
/// # ) -> ravendb_client::Result<()> {
/// use ravendb_client::blocking::documents::indexes::IndexCreation;
///
/// IndexCreation::create_indexes(&store, &[users_by_name, orders_by_company]).wait()?;
/// # Ok(()) }
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub struct IndexCreation;

impl IndexCreation {
    /// Same as [`create_indexes`](AsyncIndexCreation::create_indexes) in the async API:
    /// deploys every task in one request (one by one if the server refuses the batch);
    /// finish with `wait()`.
    pub fn create_indexes<'a>(
        store: &'a DocumentStore,
        tasks: &'a [&'a dyn IndexCreationTask],
    ) -> CreateIndexes<'a> {
        CreateIndexes {
            inner: AsyncIndexCreation::create_indexes(store.as_async(), tasks),
            runtime: store.runtime(),
        }
    }

    /// Same as [`create_indexes_to_add`](AsyncIndexCreation::create_indexes_to_add) in the
    /// async API: the definitions the tasks create.
    pub fn create_indexes_to_add(
        tasks: &[&dyn IndexCreationTask],
        conventions: &DocumentConventions,
    ) -> Result<Vec<IndexDefinition>> {
        AsyncIndexCreation::create_indexes_to_add(tasks, conventions)
    }
}

/// The blocking form of [`crate::documents::indexes::CreateIndexes`]; finish it with
/// [`wait`](Self::wait).
#[must_use = "the indexes are not deployed until it is waited for"]
pub struct CreateIndexes<'a> {
    inner: AsyncCreateIndexes<'a>,
    runtime: &'a Runtime,
}

impl fmt::Debug for CreateIndexes<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<'a> CreateIndexes<'a> {
    forward_builder!(AsyncCreateIndexes {
        fn conventions(conventions: &'a DocumentConventions);
        fn database(database: impl Into<String>);
    });

    /// Deploys the indexes (awaiting the async builder).
    pub fn wait(self) -> Result<()> {
        self.runtime.block_on(self.inner)
    }
}

/// The blocking form of [`crate::documents::indexes::ExecuteIndex`]: from
/// [`DocumentStore::execute_index`]; finish it with [`wait`](Self::wait).
#[must_use = "the index is not deployed until it is waited for"]
pub struct ExecuteIndex<'a> {
    inner: AsyncExecuteIndex<'a>,
    runtime: &'a Runtime,
}

impl fmt::Debug for ExecuteIndex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<'a> ExecuteIndex<'a> {
    pub(crate) fn new(inner: AsyncExecuteIndex<'a>, runtime: &'a Runtime) -> Self {
        Self { inner, runtime }
    }

    forward_builder!(AsyncExecuteIndex {
        fn conventions(conventions: &'a DocumentConventions);
        fn database(database: impl Into<String>);
    });

    /// Deploys the index (awaiting the async builder).
    pub fn wait(self) -> Result<()> {
        self.runtime.block_on(self.inner)
    }
}

/// The blocking form of [`crate::documents::indexes::ExecuteIndexes`]: from
/// [`DocumentStore::execute_indexes`]; finish it with [`wait`](Self::wait).
#[must_use = "the indexes are not deployed until it is waited for"]
pub struct ExecuteIndexes<'a> {
    inner: AsyncExecuteIndexes<'a>,
    runtime: &'a Runtime,
}

impl fmt::Debug for ExecuteIndexes<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<'a> ExecuteIndexes<'a> {
    pub(crate) fn new(inner: AsyncExecuteIndexes<'a>, runtime: &'a Runtime) -> Self {
        Self { inner, runtime }
    }

    forward_builder!(AsyncExecuteIndexes {
        fn database(database: impl Into<String>);
    });

    /// Deploys the indexes (awaiting the async builder).
    pub fn wait(self) -> Result<()> {
        self.runtime.block_on(self.inner)
    }
}
