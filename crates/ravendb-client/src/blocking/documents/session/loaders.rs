//! The blocking load builders: [`LoadBuilder`], [`LoadManyBuilder`],
//! [`MultiLoaderWithInclude`] and [`LoadStartingWithBuilder`]. Finish them with `wait()`.

use crate::blocking::forward_builder;
use crate::blocking::runtime::Runtime;
use crate::documents::operations::time_series::TimeSeriesRangeType;
use crate::documents::session::{
    Doc, Document, IncludeBuilder, LoadBuilder as AsyncLoadBuilder,
    LoadManyBuilder as AsyncLoadManyBuilder,
    LoadStartingWithBuilder as AsyncLoadStartingWithBuilder,
    MultiLoaderWithInclude as AsyncMultiLoaderWithInclude,
};
use crate::exceptions::Result;
use crate::util::TimeValue;
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::fmt;

/// The include methods `LoadBuilder` and `LoadManyBuilder` share.
macro_rules! forward_includes {
    ($async:ident) => {
        forward_builder!($async {
            fn include(path: impl Into<String>);
            fn with_includes(builder: IncludeBuilder);
            fn include_counter(name: impl Into<String>);
            fn include_counters<I, S>(names: I)
                where [I: IntoIterator<Item = S>, S: Into<String>];
            fn include_all_counters();
            fn include_time_series(name: impl Into<String>);
            fn include_time_series_range(
                name: impl Into<String>,
                from: Option<DateTime<Utc>>,
                to: Option<DateTime<Utc>>,
            );
            fn include_time_series_by_time(
                name: impl Into<String>,
                range_type: TimeSeriesRangeType,
                time: TimeValue,
            );
            fn include_time_series_by_count(
                name: impl Into<String>,
                range_type: TimeSeriesRangeType,
                count: i32,
            );
            fn include_all_time_series(from: Option<DateTime<Utc>>, to: Option<DateTime<Utc>>);
            fn include_compare_exchange_value(path: impl Into<String>);
            fn include_revisions(path: impl Into<String>);
            fn include_revisions_before(before: DateTime<Utc>);
        });
    };
}

/// The blocking form of [`crate::documents::session::LoadBuilder`]: a load by id, from
/// [`DocumentSession::load`](super::DocumentSession::load); [`wait`](Self::wait) runs it.
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String>, name: String }
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let user = session.load::<User>("users/1").wait()?;
/// # Ok(()) }
/// ```
#[must_use = "a load does nothing until it is waited for"]
pub struct LoadBuilder<'s, T> {
    inner: AsyncLoadBuilder<'s, T>,
    runtime: &'s Runtime,
}

impl<T> fmt::Debug for LoadBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<'s, T: Document> LoadBuilder<'s, T> {
    pub(crate) fn new(inner: AsyncLoadBuilder<'s, T>, runtime: &'s Runtime) -> Self {
        Self { inner, runtime }
    }

    forward_includes!(AsyncLoadBuilder);

    /// Runs the load (awaiting the async builder): the document, or `None` if it doesn't
    /// exist.
    pub fn wait(self) -> Result<Option<Doc<T>>> {
        self.runtime.block_on(self.inner)
    }
}

/// The blocking form of [`crate::documents::session::LoadManyBuilder`]: a load of several
/// ids, from [`DocumentSession::load_many`](super::DocumentSession::load_many);
/// [`wait`](Self::wait) runs it.
#[must_use = "a load does nothing until it is waited for"]
pub struct LoadManyBuilder<'s, T> {
    inner: AsyncLoadManyBuilder<'s, T>,
    runtime: &'s Runtime,
}

impl<T> fmt::Debug for LoadManyBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<'s, T: Document> LoadManyBuilder<'s, T> {
    pub(crate) fn new(inner: AsyncLoadManyBuilder<'s, T>, runtime: &'s Runtime) -> Self {
        Self { inner, runtime }
    }

    forward_includes!(AsyncLoadManyBuilder);

    /// Runs the load (awaiting the async builder): every id asked for, with `None` for the
    /// documents that don't exist.
    pub fn wait(self) -> Result<HashMap<String, Option<Doc<T>>>> {
        self.runtime.block_on(self.inner)
    }
}

/// The blocking form of [`crate::documents::session::MultiLoaderWithInclude`]: from
/// [`DocumentSession::include`](super::DocumentSession::include); the documents it names are
/// loaded with the next `load`.
#[must_use = "an include does nothing until a load runs"]
pub struct MultiLoaderWithInclude<'s> {
    inner: AsyncMultiLoaderWithInclude<'s>,
    runtime: &'s Runtime,
}

impl fmt::Debug for MultiLoaderWithInclude<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<'s> MultiLoaderWithInclude<'s> {
    pub(crate) fn new(inner: AsyncMultiLoaderWithInclude<'s>, runtime: &'s Runtime) -> Self {
        Self { inner, runtime }
    }

    forward_builder!(AsyncMultiLoaderWithInclude {
        fn include(path: impl Into<String>);
    });

    /// Same as [`load`](AsyncMultiLoaderWithInclude::load) in the async API.
    pub fn load<T: Document>(self, id: impl Into<String>) -> LoadBuilder<'s, T> {
        LoadBuilder::new(self.inner.load(id), self.runtime)
    }

    /// Same as [`load_many`](AsyncMultiLoaderWithInclude::load_many) in the async API.
    pub fn load_many<T, I, S>(self, ids: I) -> LoadManyBuilder<'s, T>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        LoadManyBuilder::new(self.inner.load_many(ids), self.runtime)
    }
}

/// The blocking form of [`crate::documents::session::LoadStartingWithBuilder`]: a load by id
/// prefix, from
/// [`AdvancedSessionOperations::load_starting_with`](super::AdvancedSessionOperations::load_starting_with);
/// [`wait`](Self::wait) runs it.
#[must_use = "a load does nothing until it is waited for"]
pub struct LoadStartingWithBuilder<'s, T> {
    inner: AsyncLoadStartingWithBuilder<'s, T>,
    runtime: &'s Runtime,
}

impl<T> fmt::Debug for LoadStartingWithBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<'s, T: Document> LoadStartingWithBuilder<'s, T> {
    pub(crate) fn new(inner: AsyncLoadStartingWithBuilder<'s, T>, runtime: &'s Runtime) -> Self {
        Self { inner, runtime }
    }

    forward_builder!(AsyncLoadStartingWithBuilder {
        fn matches(matches: impl Into<String>);
        fn exclude(exclude: impl Into<String>);
        fn start(start: i32);
        fn page_size(page_size: i32);
        fn start_after(start_after: impl Into<String>);
    });

    /// Runs the load (awaiting the async builder).
    pub fn wait(self) -> Result<Vec<Doc<T>>> {
        self.runtime.block_on(self.inner)
    }
}
