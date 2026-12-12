//! The session's load requests (porting guide: overloads become builders that implement
//! `IntoFuture`). Ports `AsyncDocumentSession.Load.cs` (`LoadAsync`, `LoadStartingWithAsync`),
//! `Loaders/AsyncMultiLoaderWithInclude.cs` and the document part of
//! `Loaders/IncludeBuilder.cs`.

use super::document::Document;
use super::operations::load_operation::LoadOperation;
use super::operations::load_starting_with_operation::LoadStartingWithOperation;
use super::{AdvancedSessionOperations, Doc};
use crate::exceptions::Result;
use crate::http::RavenCommand;
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::fmt;
use std::future::IntoFuture;
use std::marker::PhantomData;
use std::sync::Arc;

impl AdvancedSessionOperations {
    /// Port of `LoadAsyncInternal`: runs a load operation (one request at most).
    pub(crate) async fn load_documents(
        &mut self,
        ids: Vec<String>,
        includes: Vec<String>,
    ) -> Result<LoadOperation> {
        let mut operation = LoadOperation::new(self, ids, includes)?;
        if let Some(mut command) = operation.create_request(self)? {
            let executor = Arc::clone(&self.request_executor);
            executor
                .execute(&mut command, Some(&self.session_info))
                .await?;
            operation.set_result(self, command.into_result())?;
        }
        Ok(operation)
    }
}

/// A load of one document: [`DocumentSession::load`](super::DocumentSession::load). Await it for `Option<Doc<T>>`.
#[must_use = "a load does nothing until it is awaited"]
pub struct LoadBuilder<'s, T> {
    session: &'s mut AdvancedSessionOperations,
    id: String,
    includes: Vec<String>,
    _type: PhantomData<fn() -> T>,
}

impl<'s, T: Document> LoadBuilder<'s, T> {
    pub(crate) fn new(
        session: &'s mut AdvancedSessionOperations,
        id: String,
        includes: Vec<String>,
    ) -> Self {
        Self {
            session,
            id,
            includes,
            _type: PhantomData,
        }
    }

    /// Port of `Include(path)`: also loads the documents whose ids the loaded document holds
    /// at `path` (`CompanyId`, `Lines[].ProductId`, `Supplier(suppliers/)`), in the same
    /// request. Loading them afterwards needs no request.
    pub fn include(mut self, path: impl Into<String>) -> Self {
        self.includes.push(path.into());
        self
    }
}

impl<T> fmt::Debug for LoadBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoadBuilder")
            .field("id", &self.id)
            .field("includes", &self.includes)
            .finish_non_exhaustive()
    }
}

impl<'s, T: Document> IntoFuture for LoadBuilder<'s, T> {
    type Output = Result<Option<Doc<T>>>;
    type IntoFuture = BoxFuture<'s, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let LoadBuilder {
                session,
                id,
                includes,
                ..
            } = self;
            if id.trim().is_empty() {
                return Ok(None);
            }
            let operation = session.load_documents(vec![id], includes).await?;
            operation.get_document(session)
        })
    }
}

/// A load of several documents: [`DocumentSession::load_many`](super::DocumentSession::load_many). Await it for a map from
/// each requested id to its entity (`None` for missing documents).
#[must_use = "a load does nothing until it is awaited"]
pub struct LoadManyBuilder<'s, T> {
    session: &'s mut AdvancedSessionOperations,
    ids: Vec<String>,
    includes: Vec<String>,
    _type: PhantomData<fn() -> T>,
}

impl<'s, T: Document> LoadManyBuilder<'s, T> {
    pub(crate) fn new(
        session: &'s mut AdvancedSessionOperations,
        ids: Vec<String>,
        includes: Vec<String>,
    ) -> Self {
        Self {
            session,
            ids,
            includes,
            _type: PhantomData,
        }
    }

    /// Port of `Include(path)`; see [`LoadBuilder::include`].
    pub fn include(mut self, path: impl Into<String>) -> Self {
        self.includes.push(path.into());
        self
    }
}

impl<T> fmt::Debug for LoadManyBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoadManyBuilder")
            .field("ids", &self.ids)
            .field("includes", &self.includes)
            .finish_non_exhaustive()
    }
}

impl<'s, T: Document> IntoFuture for LoadManyBuilder<'s, T> {
    type Output = Result<HashMap<String, Option<Doc<T>>>>;
    type IntoFuture = BoxFuture<'s, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let LoadManyBuilder {
                session,
                ids,
                includes,
                ..
            } = self;
            let operation = session.load_documents(ids, includes).await?;
            operation.get_documents(session)
        })
    }
}

/// Port of `AsyncMultiLoaderWithInclude`: [`DocumentSession::include`](super::DocumentSession::include).
#[must_use = "call load or load_many"]
pub struct MultiLoaderWithInclude<'s> {
    session: &'s mut AdvancedSessionOperations,
    includes: Vec<String>,
}

impl<'s> MultiLoaderWithInclude<'s> {
    pub(crate) fn new(session: &'s mut AdvancedSessionOperations, path: String) -> Self {
        Self {
            session,
            includes: vec![path],
        }
    }

    /// Port of `Include(path)`: another path to include.
    pub fn include(mut self, path: impl Into<String>) -> Self {
        self.includes.push(path.into());
        self
    }

    /// Port of `LoadAsync<T>(id)`.
    pub fn load<T: Document>(self, id: impl Into<String>) -> LoadBuilder<'s, T> {
        LoadBuilder::new(self.session, id.into(), self.includes)
    }

    /// Port of `LoadAsync<T>(ids)`.
    pub fn load_many<T, I, S>(self, ids: I) -> LoadManyBuilder<'s, T>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        LoadManyBuilder::new(
            self.session,
            ids.into_iter().map(Into::into).collect(),
            self.includes,
        )
    }
}

impl fmt::Debug for MultiLoaderWithInclude<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MultiLoaderWithInclude")
            .field("includes", &self.includes)
            .finish_non_exhaustive()
    }
}

/// A load by id prefix: [`AdvancedSessionOperations::load_starting_with`]. Await it for the matching
/// entities, in id order.
#[must_use = "a load does nothing until it is awaited"]
pub struct LoadStartingWithBuilder<'s, T> {
    session: &'s mut AdvancedSessionOperations,
    operation: LoadStartingWithOperation,
    _type: PhantomData<fn() -> T>,
}

impl<'s, T: Document> LoadStartingWithBuilder<'s, T> {
    pub(crate) fn new(session: &'s mut AdvancedSessionOperations, id_prefix: String) -> Self {
        Self {
            session,
            operation: LoadStartingWithOperation::new(id_prefix),
            _type: PhantomData,
        }
    }

    /// Port of `matches`: only ids whose part after the prefix matches these `|`-separated
    /// patterns (`*` any characters, `?` one character).
    pub fn matches(mut self, matches: impl Into<String>) -> Self {
        self.operation.matches = Some(matches.into());
        self
    }

    /// Port of `exclude`: leaves out ids matching these `|`-separated patterns.
    pub fn exclude(mut self, exclude: impl Into<String>) -> Self {
        self.operation.exclude = Some(exclude.into());
        self
    }

    /// Port of `start`: how many matching documents to skip (default 0).
    pub fn start(mut self, start: i32) -> Self {
        self.operation.start = start;
        self
    }

    /// Port of `pageSize`: the most documents to return (default 25).
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.operation.page_size = page_size;
        self
    }

    /// Port of `startAfter`: only ids after this one (for paging without `start`).
    pub fn start_after(mut self, start_after: impl Into<String>) -> Self {
        self.operation.start_after = Some(start_after.into());
        self
    }
}

impl<T> fmt::Debug for LoadStartingWithBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoadStartingWithBuilder")
            .field("operation", &self.operation)
            .finish_non_exhaustive()
    }
}

impl<'s, T: Document> IntoFuture for LoadStartingWithBuilder<'s, T> {
    type Output = Result<Vec<Doc<T>>>;
    type IntoFuture = BoxFuture<'s, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let LoadStartingWithBuilder {
                session,
                mut operation,
                ..
            } = self;
            let mut command = operation.create_request(session)?;
            let executor = Arc::clone(&session.request_executor);
            executor
                .execute(&mut command, Some(&session.session_info))
                .await?;
            operation.set_result(session, command.into_result())?;
            operation.get_documents(session)
        })
    }
}
