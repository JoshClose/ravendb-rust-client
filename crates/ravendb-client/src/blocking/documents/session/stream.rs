//! Streaming in the blocking session: [`StreamResults`] as an [`Iterator`], the stream
//! builders, and the adapter that lets the async API write to a [`std::io::Write`].

use super::AdvancedSessionOperations;
use crate::blocking::forward_builder;
use crate::blocking::runtime::Runtime;
use crate::documents::commands::StreamResult;
use crate::documents::queries::IndexQuery;
use crate::documents::session::{
    Document, StreamQueryBuilder as AsyncStreamQueryBuilder, StreamQueryStatistics,
    StreamResults as AsyncStreamResults, StreamStartsWithBuilder as AsyncStreamStartsWithBuilder,
};
use crate::exceptions::Result;
use futures_util::StreamExt;
use serde::Serialize;
use std::fmt;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::AsyncWrite;

/// Lets the async API write to a [`std::io::Write`]. Blocking writes are fine here: the
/// facade's futures are polled on the caller's thread (`block_on`), not on a runtime worker.
pub(crate) struct SyncWriter<'a, W: ?Sized> {
    inner: &'a mut W,
}

impl<'a, W: ?Sized> SyncWriter<'a, W> {
    pub(crate) fn new(inner: &'a mut W) -> Self {
        Self { inner }
    }
}

impl<W: io::Write + ?Sized> AsyncWrite for SyncWriter<'_, W> {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Poll::Ready(self.get_mut().inner.write(buf))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(self.get_mut().inner.flush())
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(self.get_mut().inner.flush())
    }
}

/// The blocking form of [`crate::documents::session::StreamResults`]: streamed results as an
/// [`Iterator`] of `Result<StreamResult<T>>`, read while the response arrives.
///
/// `next()` blocks until the next result arrives. The iterator ends after the last result,
/// or after the first error reading the response; a result that doesn't deserialize as `T` is
/// an error item, and the iteration goes on after it. The response holds an HTTP connection
/// until the iterator is read to the end or dropped. It doesn't borrow the session.
pub struct StreamResults<T> {
    inner: AsyncStreamResults<T>,
    runtime: Runtime,
}

impl<T> StreamResults<T> {
    pub(crate) fn new(inner: AsyncStreamResults<T>, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// Same as [`statistics`](AsyncStreamResults::statistics) in the async API: the query's
    /// statistics, read before the first result (`None` for document streams).
    pub fn statistics(&self) -> Option<&StreamQueryStatistics> {
        self.inner.statistics()
    }
}

impl<T> Iterator for StreamResults<T> {
    type Item = Result<StreamResult<T>>;

    fn next(&mut self) -> Option<Self::Item> {
        self.runtime.block_on(self.inner.next())
    }
}

impl<T> fmt::Debug for StreamResults<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

/// The blocking form of [`crate::documents::session::StreamStartsWithBuilder`]: from
/// [`AdvancedSessionOperations::stream_starts_with`]; [`wait`](Self::wait) starts the stream.
#[must_use = "a stream does nothing until it is waited for"]
pub struct StreamStartsWithBuilder<'s, T> {
    inner: AsyncStreamStartsWithBuilder<'s, T>,
    runtime: &'s Runtime,
}

impl<T> fmt::Debug for StreamStartsWithBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T: Document> StreamStartsWithBuilder<'_, T> {
    forward_builder!(AsyncStreamStartsWithBuilder {
        fn matches(matches: impl Into<String>);
        fn start(start: i32);
        fn page_size(page_size: i32);
        fn start_after(start_after: impl Into<String>);
    });

    /// Starts the stream (awaiting the async builder) and returns its results.
    pub fn wait(self) -> Result<StreamResults<T>> {
        let results = self.runtime.block_on(self.inner)?;
        Ok(StreamResults::new(results, self.runtime.clone()))
    }
}

/// The blocking form of [`crate::documents::session::StreamQueryBuilder`]: from
/// [`AdvancedSessionOperations::stream_query`] and
/// [`stream_raw_query`](AdvancedSessionOperations::stream_raw_query); [`wait`](Self::wait)
/// starts the stream.
#[must_use = "a stream does nothing until it is waited for"]
pub struct StreamQueryBuilder<'s, T> {
    inner: AsyncStreamQueryBuilder<'s, T>,
    runtime: &'s Runtime,
}

impl<T> fmt::Debug for StreamQueryBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T: Document> StreamQueryBuilder<'_, T> {
    forward_builder!(AsyncStreamQueryBuilder {
        fn index_name(index_name: impl Into<String>);
        fn add_parameter(name: impl Into<String>, value: impl Serialize);
    });

    /// Starts the stream (awaiting the async builder) and returns its results.
    pub fn wait(self) -> Result<StreamResults<T>> {
        let results = self.runtime.block_on(self.inner)?;
        Ok(StreamResults::new(results, self.runtime.clone()))
    }
}

/// The blocking form of [`crate::documents::session::StreamIntoBuilder`]: a query stream
/// written to a [`std::io::Write`], from [`AdvancedSessionOperations::stream_into`];
/// [`wait`](Self::wait) runs it.
#[must_use = "a stream does nothing until it is waited for"]
pub struct StreamIntoBuilder<'a, W: ?Sized> {
    session: &'a mut AdvancedSessionOperations,
    query: IndexQuery,
    index_name: Option<String>,
    output: &'a mut W,
}

impl<W: ?Sized> fmt::Debug for StreamIntoBuilder<'_, W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamIntoBuilder")
            .field("query", &self.query)
            .field("index_name", &self.index_name)
            .finish_non_exhaustive()
    }
}

impl<W: io::Write + Send + ?Sized> StreamIntoBuilder<'_, W> {
    /// Same as [`index_name`](crate::documents::session::StreamIntoBuilder::index_name) in
    /// the async API.
    pub fn index_name(mut self, index_name: impl Into<String>) -> Self {
        self.index_name = Some(index_name.into());
        self
    }

    /// Runs the query and writes the server's response (JSON) to the output while it
    /// arrives.
    pub fn wait(self) -> Result<()> {
        let Self {
            session,
            query,
            index_name,
            output,
        } = self;
        let mut output = SyncWriter::new(output);
        let (inner, runtime) = session.parts();
        let mut builder = inner.advanced().stream_into(query, &mut output);
        if let Some(index_name) = index_name {
            builder = builder.index_name(index_name);
        }
        runtime.block_on(builder)
    }
}

/// The blocking form of [`crate::documents::session::LoadStartingWithIntoStreamBuilder`]: a
/// load by id prefix written to a [`std::io::Write`], from
/// [`AdvancedSessionOperations::load_starting_with_into_stream`]; [`wait`](Self::wait) runs
/// it.
#[must_use = "a load does nothing until it is waited for"]
pub struct LoadStartingWithIntoStreamBuilder<'a, W: ?Sized> {
    session: &'a mut AdvancedSessionOperations,
    prefix: String,
    matches: Option<String>,
    exclude: Option<String>,
    start: Option<i32>,
    page_size: Option<i32>,
    start_after: Option<String>,
    output: &'a mut W,
}

impl<W: ?Sized> fmt::Debug for LoadStartingWithIntoStreamBuilder<'_, W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoadStartingWithIntoStreamBuilder")
            .field("prefix", &self.prefix)
            .field("matches", &self.matches)
            .field("exclude", &self.exclude)
            .field("start", &self.start)
            .field("page_size", &self.page_size)
            .field("start_after", &self.start_after)
            .finish_non_exhaustive()
    }
}

impl<W: io::Write + Send + ?Sized> LoadStartingWithIntoStreamBuilder<'_, W> {
    /// Same as
    /// [`matches`](crate::documents::session::LoadStartingWithIntoStreamBuilder::matches) in
    /// the async API.
    pub fn matches(mut self, matches: impl Into<String>) -> Self {
        self.matches = Some(matches.into());
        self
    }

    /// Same as
    /// [`exclude`](crate::documents::session::LoadStartingWithIntoStreamBuilder::exclude) in
    /// the async API.
    pub fn exclude(mut self, exclude: impl Into<String>) -> Self {
        self.exclude = Some(exclude.into());
        self
    }

    /// Same as [`start`](crate::documents::session::LoadStartingWithIntoStreamBuilder::start)
    /// in the async API.
    pub fn start(mut self, start: i32) -> Self {
        self.start = Some(start);
        self
    }

    /// Same as
    /// [`page_size`](crate::documents::session::LoadStartingWithIntoStreamBuilder::page_size)
    /// in the async API.
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.page_size = Some(page_size);
        self
    }

    /// Same as
    /// [`start_after`](crate::documents::session::LoadStartingWithIntoStreamBuilder::start_after)
    /// in the async API.
    pub fn start_after(mut self, start_after: impl Into<String>) -> Self {
        self.start_after = Some(start_after.into());
        self
    }

    /// Loads the documents and writes the server's response (JSON) to the output.
    pub fn wait(self) -> Result<()> {
        let Self {
            session,
            prefix,
            matches,
            exclude,
            start,
            page_size,
            start_after,
            output,
        } = self;
        let mut output = SyncWriter::new(output);
        let (inner, runtime) = session.parts();
        let mut builder = inner
            .advanced()
            .load_starting_with_into_stream(prefix, &mut output);
        if let Some(matches) = matches {
            builder = builder.matches(matches);
        }
        if let Some(exclude) = exclude {
            builder = builder.exclude(exclude);
        }
        if let Some(start) = start {
            builder = builder.start(start);
        }
        if let Some(page_size) = page_size {
            builder = builder.page_size(page_size);
        }
        if let Some(start_after) = start_after {
            builder = builder.start_after(start_after);
        }
        runtime.block_on(builder)
    }
}

/// Streaming.
impl AdvancedSessionOperations {
    /// Same as [`stream_starts_with`](crate::documents::session::AdvancedSessionOperations::stream_starts_with)
    /// in the async API: streams the documents whose ids start with `prefix`; finish it with
    /// `wait()` for an [`Iterator`].
    pub fn stream_starts_with<T: Document>(
        &mut self,
        prefix: impl Into<String>,
    ) -> StreamStartsWithBuilder<'_, T> {
        let (inner, runtime) = self.parts();
        StreamStartsWithBuilder {
            inner: inner.advanced().stream_starts_with(prefix),
            runtime,
        }
    }

    /// Same as [`stream_query`](crate::documents::session::AdvancedSessionOperations::stream_query)
    /// in the async API.
    pub fn stream_query<T: Document>(&mut self, query: IndexQuery) -> StreamQueryBuilder<'_, T> {
        let (inner, runtime) = self.parts();
        StreamQueryBuilder {
            inner: inner.advanced().stream_query(query),
            runtime,
        }
    }

    /// Same as
    /// [`stream_raw_query`](crate::documents::session::AdvancedSessionOperations::stream_raw_query)
    /// in the async API.
    pub fn stream_raw_query<T: Document>(
        &mut self,
        query: impl Into<String>,
    ) -> StreamQueryBuilder<'_, T> {
        let (inner, runtime) = self.parts();
        StreamQueryBuilder {
            inner: inner.advanced().stream_raw_query(query),
            runtime,
        }
    }

    /// Same as [`stream_into`](crate::documents::session::AdvancedSessionOperations::stream_into)
    /// in the async API, writing to a [`std::io::Write`].
    pub fn stream_into<'a, W>(
        &'a mut self,
        query: IndexQuery,
        output: &'a mut W,
    ) -> StreamIntoBuilder<'a, W>
    where
        W: io::Write + Send + ?Sized,
    {
        StreamIntoBuilder {
            session: self,
            query,
            index_name: None,
            output,
        }
    }

    /// Same as
    /// [`load_into_stream`](crate::documents::session::AdvancedSessionOperations::load_into_stream)
    /// in the async API: writes the server's response for these ids (JSON) to `output`.
    pub fn load_into_stream<I, S, W>(&mut self, ids: I, output: &mut W) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
        W: io::Write + Send + ?Sized,
    {
        let mut output = SyncWriter::new(output);
        let (inner, runtime) = self.parts();
        runtime.block_on(inner.advanced().load_into_stream(ids, &mut output))
    }

    /// Same as
    /// [`load_starting_with_into_stream`](crate::documents::session::AdvancedSessionOperations::load_starting_with_into_stream)
    /// in the async API, writing to a [`std::io::Write`].
    pub fn load_starting_with_into_stream<'a, W>(
        &'a mut self,
        prefix: impl Into<String>,
        output: &'a mut W,
    ) -> LoadStartingWithIntoStreamBuilder<'a, W>
    where
        W: io::Write + Send + ?Sized,
    {
        LoadStartingWithIntoStreamBuilder {
            session: self,
            prefix: prefix.into(),
            matches: None,
            exclude: None,
            start: None,
            page_size: None,
            start_after: None,
            output,
        }
    }
}
