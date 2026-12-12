//! Revisions in the blocking session: [`RevisionsSessionOperations`].

use super::{AdvancedSessionOperations, Lazy};
use crate::blocking::forward_builder;
use crate::blocking::runtime::Runtime;
use crate::documents::session::{
    Doc, Document, ForceRevisionStrategy, LazyRevisionsOperations as AsyncLazyRevisionsOperations,
    RevisionsForBuilder as AsyncRevisionsForBuilder,
    RevisionsMetadataForBuilder as AsyncRevisionsMetadataForBuilder,
    RevisionsSessionOperations as AsyncRevisionsSessionOperations,
};
use crate::exceptions::Result;
use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fmt;

/// The blocking form of [`crate::documents::session::RevisionsSessionOperations`]: from
/// [`AdvancedSessionOperations::revisions`].
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String>, name: String }
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let revisions = session
///     .advanced()
///     .revisions()
///     .get_for::<User>("users/1")
///     .page_size(10)
///     .wait()?;
/// # Ok(()) }
/// ```
pub struct RevisionsSessionOperations<'s> {
    inner: AsyncRevisionsSessionOperations<'s>,
    runtime: &'s Runtime,
}

impl fmt::Debug for RevisionsSessionOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<'s> RevisionsSessionOperations<'s> {
    /// Same as [`get_for`](AsyncRevisionsSessionOperations::get_for) in the async API: the
    /// revisions of a document, newest first; finish with `wait()`.
    pub fn get_for<T: Document>(self, id: impl Into<String>) -> RevisionsForBuilder<'s, T> {
        RevisionsForBuilder {
            inner: self.inner.get_for(id),
            runtime: self.runtime,
        }
    }

    /// Same as [`get_metadata_for`](AsyncRevisionsSessionOperations::get_metadata_for) in the
    /// async API.
    pub fn get_metadata_for(self, id: impl Into<String>) -> RevisionsMetadataForBuilder<'s> {
        RevisionsMetadataForBuilder {
            inner: self.inner.get_metadata_for(id),
            runtime: self.runtime,
        }
    }

    /// Same as [`get`](AsyncRevisionsSessionOperations::get) in the async API.
    pub fn get<T: Document>(self, change_vector: &str) -> Result<Option<Doc<T>>> {
        self.runtime.block_on(self.inner.get(change_vector))
    }

    /// Same as [`get_many`](AsyncRevisionsSessionOperations::get_many) in the async API.
    pub fn get_many<T, I, S>(self, change_vectors: I) -> Result<HashMap<String, Option<Doc<T>>>>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.runtime.block_on(self.inner.get_many(change_vectors))
    }

    /// Same as [`get_before`](AsyncRevisionsSessionOperations::get_before) in the async API.
    pub fn get_before<T: Document>(self, id: &str, date: DateTime<Utc>) -> Result<Option<Doc<T>>> {
        self.runtime.block_on(self.inner.get_before(id, date))
    }

    /// Same as [`get_count_for`](AsyncRevisionsSessionOperations::get_count_for) in the async
    /// API.
    pub fn get_count_for(self, id: &str) -> Result<i64> {
        self.runtime.block_on(self.inner.get_count_for(id))
    }

    /// Same as
    /// [`force_revision_creation_for`](AsyncRevisionsSessionOperations::force_revision_creation_for)
    /// in the async API.
    pub fn force_revision_creation_for<T>(
        self,
        doc: &Doc<T>,
        strategy: ForceRevisionStrategy,
    ) -> Result<()> {
        self.inner.force_revision_creation_for(doc, strategy)
    }

    /// Same as
    /// [`force_revision_creation_for_id`](AsyncRevisionsSessionOperations::force_revision_creation_for_id)
    /// in the async API.
    pub fn force_revision_creation_for_id(
        self,
        id: &str,
        strategy: ForceRevisionStrategy,
    ) -> Result<()> {
        self.inner.force_revision_creation_for_id(id, strategy)
    }

    /// Same as [`lazily`](AsyncRevisionsSessionOperations::lazily) in the async API.
    pub fn lazily(self) -> LazyRevisionsOperations<'s> {
        LazyRevisionsOperations {
            inner: self.inner.lazily(),
        }
    }
}

/// The blocking form of [`crate::documents::session::RevisionsForBuilder`]; finish it with
/// [`wait`](Self::wait).
#[must_use = "a load does nothing until it is waited for"]
pub struct RevisionsForBuilder<'s, T> {
    inner: AsyncRevisionsForBuilder<'s, T>,
    runtime: &'s Runtime,
}

impl<T> fmt::Debug for RevisionsForBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T: Document> RevisionsForBuilder<'_, T> {
    forward_builder!(AsyncRevisionsForBuilder {
        fn start(start: i32);
        fn page_size(page_size: i32);
    });

    /// Loads the revisions (awaiting the async builder).
    pub fn wait(self) -> Result<Vec<Doc<T>>> {
        self.runtime.block_on(self.inner)
    }
}

/// The blocking form of [`crate::documents::session::RevisionsMetadataForBuilder`]; finish
/// it with [`wait`](Self::wait).
#[must_use = "a load does nothing until it is waited for"]
pub struct RevisionsMetadataForBuilder<'s> {
    inner: AsyncRevisionsMetadataForBuilder<'s>,
    runtime: &'s Runtime,
}

impl fmt::Debug for RevisionsMetadataForBuilder<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl RevisionsMetadataForBuilder<'_> {
    forward_builder!(AsyncRevisionsMetadataForBuilder {
        fn start(start: i32);
        fn page_size(page_size: i32);
    });

    /// Loads the revisions' metadata (awaiting the async builder).
    pub fn wait(self) -> Result<Vec<Map<String, Value>>> {
        self.runtime.block_on(self.inner)
    }
}

/// The blocking form of [`crate::documents::session::LazyRevisionsOperations`].
pub struct LazyRevisionsOperations<'s> {
    inner: AsyncLazyRevisionsOperations<'s>,
}

impl fmt::Debug for LazyRevisionsOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl LazyRevisionsOperations<'_> {
    /// Same as [`get_for`](AsyncLazyRevisionsOperations::get_for) in the async API.
    pub fn get_for<T: Document>(self, id: &str) -> Lazy<Vec<Doc<T>>> {
        Lazy::new(self.inner.get_for(id))
    }

    /// Same as [`get_for_page`](AsyncLazyRevisionsOperations::get_for_page) in the async API.
    pub fn get_for_page<T: Document>(
        self,
        id: &str,
        start: i32,
        page_size: i32,
    ) -> Lazy<Vec<Doc<T>>> {
        Lazy::new(self.inner.get_for_page(id, start, page_size))
    }

    /// Same as [`get_metadata_for`](AsyncLazyRevisionsOperations::get_metadata_for) in the
    /// async API.
    pub fn get_metadata_for(self, id: &str) -> Lazy<Vec<Map<String, Value>>> {
        Lazy::new(self.inner.get_metadata_for(id))
    }

    /// Same as [`get_metadata_for_page`](AsyncLazyRevisionsOperations::get_metadata_for_page)
    /// in the async API.
    pub fn get_metadata_for_page(
        self,
        id: &str,
        start: i32,
        page_size: i32,
    ) -> Lazy<Vec<Map<String, Value>>> {
        Lazy::new(self.inner.get_metadata_for_page(id, start, page_size))
    }

    /// Same as [`get`](AsyncLazyRevisionsOperations::get) in the async API.
    pub fn get<T: Document>(self, change_vector: &str) -> Lazy<Option<Doc<T>>> {
        Lazy::new(self.inner.get(change_vector))
    }

    /// Same as [`get_many`](AsyncLazyRevisionsOperations::get_many) in the async API.
    pub fn get_many<T, I, S>(self, change_vectors: I) -> Lazy<HashMap<String, Option<Doc<T>>>>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Lazy::new(self.inner.get_many(change_vectors))
    }

    /// Same as [`get_before`](AsyncLazyRevisionsOperations::get_before) in the async API.
    pub fn get_before<T: Document>(self, id: &str, date: DateTime<Utc>) -> Lazy<Option<Doc<T>>> {
        Lazy::new(self.inner.get_before(id, date))
    }
}

/// Revisions.
impl AdvancedSessionOperations {
    /// Same as [`revisions`](crate::documents::session::AdvancedSessionOperations::revisions)
    /// in the async API.
    pub fn revisions(&mut self) -> RevisionsSessionOperations<'_> {
        let (inner, runtime) = self.parts();
        RevisionsSessionOperations {
            inner: inner.advanced().revisions(),
            runtime,
        }
    }
}
