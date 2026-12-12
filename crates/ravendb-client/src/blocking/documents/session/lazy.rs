//! Lazy operations in the blocking session: [`Lazy`], [`LazySessionOperations`] and
//! [`EagerSessionOperations`].

use super::AdvancedSessionOperations;
use crate::blocking::runtime::Runtime;
use crate::documents::session::{
    ConditionalLoadResult, Doc, Document, EagerSessionOperations as AsyncEagerSessionOperations,
    Lazy as AsyncLazy, LazyLoadStartingWithBuilder as AsyncLazyLoadStartingWithBuilder,
    LazyMultiLoaderWithInclude as AsyncLazyMultiLoaderWithInclude,
    LazySessionOperations as AsyncLazySessionOperations, ResponseTimeInformation,
};
use crate::exceptions::Result;
use std::collections::HashMap;
use std::fmt;

/// The blocking form of [`crate::documents::session::Lazy`]: a value a lazy operation will
/// produce. [`value`](Self::value) runs every pending lazy operation of the session in one
/// request (if they haven't run yet) and returns this one's result.
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String>, name: String }
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let user = session.advanced().lazily().load::<User>("users/1");
/// let count = session.query::<User>().count_lazily();
/// // One request for both:
/// let user = user.value(&mut session)?;
/// let count = count.value(&mut session)?;
/// # Ok(()) }
/// ```
#[must_use = "a lazy value does nothing until its value is read"]
pub struct Lazy<T> {
    inner: AsyncLazy<T>,
}

impl<T> fmt::Debug for Lazy<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T> Lazy<T> {
    pub(crate) fn new(inner: AsyncLazy<T>) -> Self {
        Self { inner }
    }

    /// Same as [`is_value_created`](AsyncLazy::is_value_created) in the async API: whether
    /// the operation already ran.
    pub fn is_value_created(&self) -> bool {
        self.inner.is_value_created()
    }

    /// The async form of this lazy value, to read with an async session.
    pub fn into_async(self) -> AsyncLazy<T> {
        self.inner
    }
}

impl<T: Send + 'static> Lazy<T> {
    /// Same as [`value`](AsyncLazy::value) in the async API: the value, running the
    /// session's pending lazy operations first if they haven't run.
    ///
    /// `session` must be the session that created the lazy value (a
    /// [`DocumentSession`](super::DocumentSession) or its [`AdvancedSessionOperations`]);
    /// another session fails with [`Error::InvalidOperation`](crate::Error::InvalidOperation).
    pub fn value<S>(self, session: &mut S) -> Result<T>
    where
        S: AsMut<AdvancedSessionOperations> + ?Sized,
    {
        let (inner, runtime) = session.as_mut().parts();
        runtime.block_on(self.inner.value(inner))
    }
}

/// The blocking form of [`crate::documents::session::LazySessionOperations`]: from
/// [`AdvancedSessionOperations::lazily`]. Each method registers a lazy operation and
/// returns its [`Lazy`] value.
pub struct LazySessionOperations<'s> {
    inner: AsyncLazySessionOperations<'s>,
}

impl fmt::Debug for LazySessionOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<'s> LazySessionOperations<'s> {
    /// Same as [`load`](AsyncLazySessionOperations::load) in the async API.
    pub fn load<T: Document>(self, id: impl Into<String>) -> Lazy<Option<Doc<T>>> {
        Lazy::new(self.inner.load(id))
    }

    /// Same as [`load_with`](AsyncLazySessionOperations::load_with) in the async API.
    pub fn load_with<T, F>(self, id: impl Into<String>, on_eval: F) -> Lazy<Option<Doc<T>>>
    where
        T: Document,
        F: FnOnce(&Option<Doc<T>>) + Send + 'static,
    {
        Lazy::new(self.inner.load_with(id, on_eval))
    }

    /// Same as [`load_many`](AsyncLazySessionOperations::load_many) in the async API.
    pub fn load_many<T, I, S>(self, ids: I) -> Lazy<HashMap<String, Option<Doc<T>>>>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Lazy::new(self.inner.load_many(ids))
    }

    /// Same as [`load_many_with`](AsyncLazySessionOperations::load_many_with) in the async
    /// API.
    pub fn load_many_with<T, I, S, F>(
        self,
        ids: I,
        on_eval: F,
    ) -> Lazy<HashMap<String, Option<Doc<T>>>>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
        F: FnOnce(&HashMap<String, Option<Doc<T>>>) + Send + 'static,
    {
        Lazy::new(self.inner.load_many_with(ids, on_eval))
    }

    /// Same as [`include`](AsyncLazySessionOperations::include) in the async API.
    pub fn include(self, path: impl Into<String>) -> LazyMultiLoaderWithInclude<'s> {
        LazyMultiLoaderWithInclude {
            inner: self.inner.include(path),
        }
    }

    /// Same as [`load_starting_with`](AsyncLazySessionOperations::load_starting_with) in the
    /// async API.
    pub fn load_starting_with<T: Document>(
        self,
        id_prefix: impl Into<String>,
    ) -> LazyLoadStartingWithBuilder<'s, T> {
        LazyLoadStartingWithBuilder {
            inner: self.inner.load_starting_with(id_prefix),
        }
    }

    /// Same as [`conditional_load`](AsyncLazySessionOperations::conditional_load) in the async
    /// API.
    pub fn conditional_load<T: Document>(
        self,
        id: impl Into<String>,
        change_vector: impl Into<String>,
    ) -> Lazy<ConditionalLoadResult<T>> {
        Lazy::new(self.inner.conditional_load(id, change_vector))
    }
}

/// The blocking form of [`crate::documents::session::LazyMultiLoaderWithInclude`].
pub struct LazyMultiLoaderWithInclude<'s> {
    inner: AsyncLazyMultiLoaderWithInclude<'s>,
}

impl fmt::Debug for LazyMultiLoaderWithInclude<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl LazyMultiLoaderWithInclude<'_> {
    /// Same as [`include`](AsyncLazyMultiLoaderWithInclude::include) in the async API.
    pub fn include(self, path: impl Into<String>) -> Self {
        Self {
            inner: self.inner.include(path),
        }
    }

    /// Same as [`load`](AsyncLazyMultiLoaderWithInclude::load) in the async API.
    pub fn load<T: Document>(self, id: impl Into<String>) -> Lazy<Option<Doc<T>>> {
        Lazy::new(self.inner.load(id))
    }

    /// Same as [`load_many`](AsyncLazyMultiLoaderWithInclude::load_many) in the async API.
    pub fn load_many<T, I, S>(self, ids: I) -> Lazy<HashMap<String, Option<Doc<T>>>>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Lazy::new(self.inner.load_many(ids))
    }
}

/// The blocking form of [`crate::documents::session::LazyLoadStartingWithBuilder`].
pub struct LazyLoadStartingWithBuilder<'s, T> {
    inner: AsyncLazyLoadStartingWithBuilder<'s, T>,
}

impl<T> fmt::Debug for LazyLoadStartingWithBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T: Document> LazyLoadStartingWithBuilder<'_, T> {
    /// Same as [`matches`](AsyncLazyLoadStartingWithBuilder::matches) in the async API.
    pub fn matches(self, matches: impl Into<String>) -> Self {
        Self {
            inner: self.inner.matches(matches),
        }
    }

    /// Same as [`exclude`](AsyncLazyLoadStartingWithBuilder::exclude) in the async API.
    pub fn exclude(self, exclude: impl Into<String>) -> Self {
        Self {
            inner: self.inner.exclude(exclude),
        }
    }

    /// Same as [`start`](AsyncLazyLoadStartingWithBuilder::start) in the async API.
    pub fn start(self, start: i32) -> Self {
        Self {
            inner: self.inner.start(start),
        }
    }

    /// Same as [`page_size`](AsyncLazyLoadStartingWithBuilder::page_size) in the async API.
    pub fn page_size(self, page_size: i32) -> Self {
        Self {
            inner: self.inner.page_size(page_size),
        }
    }

    /// Same as [`start_after`](AsyncLazyLoadStartingWithBuilder::start_after) in the async
    /// API.
    pub fn start_after(self, start_after: impl Into<String>) -> Self {
        Self {
            inner: self.inner.start_after(start_after),
        }
    }

    /// Same as [`lazily`](AsyncLazyLoadStartingWithBuilder::lazily) in the async API:
    /// registers the load.
    pub fn lazily(self) -> Lazy<HashMap<String, Option<Doc<T>>>> {
        Lazy::new(self.inner.lazily())
    }
}

/// The blocking form of [`crate::documents::session::EagerSessionOperations`]: from
/// [`AdvancedSessionOperations::eagerly`].
pub struct EagerSessionOperations<'s> {
    inner: AsyncEagerSessionOperations<'s>,
    runtime: &'s Runtime,
}

impl fmt::Debug for EagerSessionOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl EagerSessionOperations<'_> {
    /// Same as
    /// [`execute_all_pending_lazy_operations`](AsyncEagerSessionOperations::execute_all_pending_lazy_operations)
    /// in the async API: runs the session's pending lazy operations in one request.
    pub fn execute_all_pending_lazy_operations(self) -> Result<ResponseTimeInformation> {
        self.runtime
            .block_on(self.inner.execute_all_pending_lazy_operations())
    }
}

/// Lazy operations.
impl AdvancedSessionOperations {
    /// Same as [`lazily`](crate::documents::session::AdvancedSessionOperations::lazily) in the
    /// async API: operations that run later, together, in one request.
    pub fn lazily(&mut self) -> LazySessionOperations<'_> {
        LazySessionOperations {
            inner: self.inner.advanced().lazily(),
        }
    }

    /// Same as [`eagerly`](crate::documents::session::AdvancedSessionOperations::eagerly) in the
    /// async API.
    pub fn eagerly(&mut self) -> EagerSessionOperations<'_> {
        let (inner, runtime) = self.parts();
        EagerSessionOperations {
            inner: inner.advanced().eagerly(),
            runtime,
        }
    }
}

impl AsMut<AdvancedSessionOperations> for AdvancedSessionOperations {
    fn as_mut(&mut self) -> &mut AdvancedSessionOperations {
        self
    }
}

impl AsMut<AdvancedSessionOperations> for super::DocumentSession {
    fn as_mut(&mut self) -> &mut AdvancedSessionOperations {
        &mut self.advanced
    }
}
