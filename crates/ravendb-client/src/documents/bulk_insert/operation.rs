//! Port of `Raven.Client/Documents/BulkInsert/BulkInsertOperation.cs` (with its nested
//! counters, time-series, typed time-series and attachments writers) and `BulkInsertOperationBase.cs`, plus
//! `Raven.Client/Documents/Operations/BulkInsertObserver.cs`.
//!
//! C# serializes the store methods with a semaphore (`_streamLock`) and a concurrency check;
//! here they take `&mut self`, so the compiler rules out concurrent calls, and the semaphore
//! only keeps the heartbeat timer and the store methods apart. Commands are written into a
//! buffer behind a short `std` lock (never held across `.await`), so a time-series writer can
//! end its command when it is dropped, as C#'s `Dispose` does.

use super::command::BulkInsertCommand;
use super::json::{dotnet_ticks, format_double, write_string};
use super::options::{BulkInsertOptions, CompressionLevel};
use super::writer::{BodyClosed, BodySink, MAX_SIZE_IN_BUFFER, body_channel};
use crate::constants::{self, documents::metadata};
use crate::documents::DocumentStore;
use crate::documents::commands::{GetNextOperationIdCommand, KillOperationCommand};
use crate::documents::conventions::{DocumentConventions, EntityRef, EntityType};
use crate::documents::events::{Event, EventRegistration};
use crate::documents::identity::GenerateEntityIdOnTheClient;
use crate::documents::operations::attachments::RemoteAttachmentParameters;
use crate::documents::operations::time_series::{TimeSeriesValues, TypedTimeSeriesEntry};
use crate::documents::operations::{
    BulkInsertProgress, GetOperationStateCommand, OperationProgress, OperationResult,
    OperationStatus,
};
use crate::documents::session::Document;
use crate::exceptions::{Error, Result};
use crate::http::{HttpCompressionAlgorithm, RavenCommand, RequestExecutor, StreamBody};
use bytes::Bytes;
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use futures_util::{FutureExt, StreamExt};
use serde_json::{Map, Value};
use std::future::{Future, IntoFuture};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

/// Port of `StreamWithTimeout.DefaultReadTimeout / 4`: how often the heartbeat timer checks
/// the stream, and how long it may stay idle.
const DEFAULT_HEARTBEAT_CHECK_INTERVAL: Duration = Duration::from_secs(30);

/// Port of `CountersBulkInsertOperation._maxCountersInBatch`.
const MAX_COUNTERS_IN_BATCH: usize = 1024;

/// Port of `BulkInsertOperation`: inserts documents, counters, time series and attachments
/// into a database through one long streaming request, much faster than sessions.
///
/// Open one with [`DocumentStore::bulk_insert`] or [`DocumentStore::bulk_insert_with`], store
/// what you need, then call [`finish`](Self::finish) (C#'s `DisposeAsync`), which sends the
/// end of the stream and reports the server's errors:
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// #[derive(Serialize, Deserialize, Document)]
/// struct User {
///     #[serde(default)]
///     id: Option<String>,
///     name: String,
/// }
///
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut bulk_insert = store.bulk_insert()?;
/// for i in 0..1000 {
///     let id = bulk_insert.store(&User { id: None, name: format!("User {i}") }).await?;
///     bulk_insert.counters_for(&id)?.increment("logins", 1).await?;
/// }
/// bulk_insert.finish().await?;
/// # Ok(()) }
/// ```
///
/// The request starts with the first store. Data is sent as it is written: while the
/// network keeps up, every call sends what it wrote; when it doesn't, up to 1 MiB is
/// buffered, and the calls wait for the network after that (back-pressure). Every 30 seconds
/// without a flush, a heartbeat keeps the server from timing out.
///
/// A failure on the server (a document it can't store, an aborted operation) ends the
/// request: the next call, or `finish`, returns [`Error::BulkInsertAborted`] with the
/// server's error text.
///
/// Dropping the operation without calling `finish` finishes it in the background as a best
/// effort (when a tokio runtime is running), and its errors are lost.
///
/// Canceling a call (dropping its future) never corrupts the stream, but what the call
/// already wrote may still be sent and stored. Canceling the call that starts the request,
/// or one streaming an attachment ([`AttachmentsBulkInsert::store_stream`]), ends the bulk
/// insert: the following calls fail with [`Error::BulkInsertAborted`].
pub struct BulkInsertOperation {
    inner: Arc<Inner>,
    finished: bool,
}

impl std::fmt::Debug for BulkInsertOperation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BulkInsertOperation")
            .field("database", &self.inner.database)
            .field("operation_id", &self.operation_id())
            .finish_non_exhaustive()
    }
}

/// The state shared with the heartbeat timer and the progress subscription.
struct Inner {
    database: String,
    store: DocumentStore,
    executor: Arc<RequestExecutor>,
    conventions: DocumentConventions,
    generate_ids: GenerateEntityIdOnTheClient,
    skip_overwrite_if_unchanged: bool,
    compression: Option<(HttpCompressionAlgorithm, CompressionLevel)>,
    time_series_batch_size: usize,
    heartbeat_interval: Duration,
    /// The buffer of commands not sent yet and the state of the command being written.
    writer: Mutex<CommandWriter>,
    /// Port of `_streamLock`, with what only one caller may touch at a time.
    stream: tokio::sync::Mutex<StreamState>,
    /// Port of `OperationId` and `_nodeTag`, set once by `WaitForId`.
    operation: OnceLock<(i64, Option<String>)>,
    /// Port of `OnProgress`.
    progress: Arc<Event<BulkInsertProgress>>,
    has_progress_handlers: AtomicBool,
    /// Port of `_timer`.
    heartbeat: Mutex<Option<JoinHandle<()>>>,
    heartbeat_started: AtomicBool,
    disposed: AtomicBool,
}

/// What the stream lock protects.
#[derive(Default)]
struct StreamState {
    /// The request body, once `EnsureStreamAsync` ran (`_streamEnsured`).
    sink: Option<BodySink>,
    /// Port of `BulkInsertExecuteTask`.
    execute: Execute,
    /// Port of `_unsubscribeChanges`: the task forwarding the operation's progress.
    progress_task: Option<JoinHandle<()>>,
    /// Set while an attachment is streamed: if that call is canceled, the request body has
    /// a partial attachment and can't continue.
    broken: Option<String>,
}

/// Port of `BulkInsertExecuteTask`.
#[derive(Default)]
enum Execute {
    #[default]
    NotStarted,
    Running(JoinHandle<Result<()>>),
    Succeeded,
    /// The task failed. The error is handed out once; later callers get a
    /// `BulkInsertAborted` with its message (C# rethrows the same exception).
    Failed {
        error: Option<Error>,
        message: String,
    },
}

impl Execute {
    fn from_result(result: std::result::Result<Result<()>, tokio::task::JoinError>) -> Self {
        let error = match result {
            Ok(Ok(())) => return Execute::Succeeded,
            Ok(Err(error)) => error,
            Err(join_error) => Error::BulkInsertAborted {
                message: format!("The bulk insert request task failed: {join_error}"),
            },
        };
        Execute::Failed {
            message: error.to_string(),
            error: Some(error),
        }
    }

    /// Port of `BulkInsertExecuteTask.IsFaulted`.
    fn is_faulted(&mut self) -> bool {
        if let Execute::Running(handle) = self
            && handle.is_finished()
            && let Some(result) = handle.now_or_never()
        {
            *self = Execute::from_result(result);
        }
        matches!(self, Execute::Failed { .. })
    }

    /// Port of `await BulkInsertExecuteTask`: waits for the request; `Ok` if it never started.
    async fn outcome(&mut self) -> Result<()> {
        if let Execute::Running(handle) = self {
            let result = handle.await;
            *self = Execute::from_result(result);
        }
        match self {
            Execute::NotStarted | Execute::Running(_) | Execute::Succeeded => Ok(()),
            Execute::Failed { error, message } => {
                Err(error.take().unwrap_or_else(|| Error::BulkInsertAborted {
                    message: message.clone(),
                }))
            }
        }
    }
}

/// Port of `CommandType` as far as `_inProgressCommand` uses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InProgress {
    None,
    Counters,
    TimeSeries,
}

/// The buffer C#'s `BulkInsertWriter` writes into, and the state of the command in progress
/// (`_first`, `_inProgressCommand`, `CountersBulkInsertOperation`).
#[derive(Debug)]
struct CommandWriter {
    buffer: Vec<u8>,
    first: bool,
    in_progress: InProgress,
    counters: CountersState,
    /// Port of `BulkInsertWriterBase.LastFlushToStream`.
    last_flush: Instant,
}

/// Port of `CountersBulkInsertOperation`'s fields.
#[derive(Debug, Default)]
struct CountersState {
    id: Option<String>,
    first: bool,
    in_batch: usize,
}

/// The fields of C#'s `TimeSeriesBulkInsertBase`.
#[derive(Debug)]
struct TimeSeriesState {
    id: String,
    name: String,
    first: bool,
    in_batch: usize,
}

fn already_running_time_series() -> Error {
    Error::BulkInsertInvalidOperation {
        message: "There is an already running time series operation, did you forget to Dispose it?"
            .to_owned(),
    }
}

impl CommandWriter {
    fn new() -> Self {
        Self {
            buffer: Vec::new(),
            first: true,
            in_progress: InProgress::None,
            counters: CountersState::default(),
            last_flush: Instant::now(),
        }
    }

    fn write(&mut self, text: &str) {
        self.buffer.extend_from_slice(text.as_bytes());
    }

    fn write_comma(&mut self) {
        self.buffer.push(b',');
    }

    /// Port of `EndPreviousCommandIfNeeded`.
    fn end_previous_command_if_needed(&mut self) -> Result<()> {
        match self.in_progress {
            InProgress::Counters => {
                self.end_counters_command();
                Ok(())
            }
            InProgress::TimeSeries => Err(already_running_time_series()),
            InProgress::None => Ok(()),
        }
    }

    /// Port of `CountersBulkInsertOperation.EndPreviousCommandIfNeeded`.
    fn end_counters_command(&mut self) {
        if self.counters.id.take().is_some() {
            self.write("]}}");
        }
    }

    /// Port of `StoreAsync` (after the checks) and `WriteToStreamAsync`: a `PUT` command.
    fn write_put(&mut self, id: &str, document: &[u8]) -> Result<()> {
        self.end_previous_command_if_needed()?;
        if !self.first {
            self.write_comma();
        }
        self.first = false;
        self.in_progress = InProgress::None;
        self.write("{\"Id\":\"");
        write_string(&mut self.buffer, id);
        self.write("\",\"Type\":\"PUT\",\"Document\":");
        self.buffer.extend_from_slice(document);
        self.buffer.push(b'}');
        Ok(())
    }

    /// Port of `CountersBulkInsertOperation.IncrementAsync` (the part inside the lock).
    fn write_counter_increment(&mut self, id: &str, name: &str, delta: i64) -> Result<()> {
        if self.in_progress == InProgress::TimeSeries {
            return Err(already_running_time_series());
        }
        let is_first = self.counters.id.is_none();
        if is_first
            || !self
                .counters
                .id
                .as_deref()
                .is_some_and(|current| eq_ignore_case(current, id))
        {
            if !is_first {
                // End the command for the previous document id.
                self.write("]}},");
            } else if !self.first {
                self.write_comma();
            }
            self.first = false;
            self.counters.id = Some(id.to_owned());
            self.in_progress = InProgress::Counters;
            self.write_counters_prefix();
        }
        if self.counters.in_batch >= MAX_COUNTERS_IN_BATCH {
            self.write("]}},");
            self.write_counters_prefix();
        }
        self.counters.in_batch += 1;
        if !self.counters.first {
            self.write_comma();
        }
        self.counters.first = false;
        self.write("{\"Type\":\"Increment\",\"CounterName\":\"");
        write_string(&mut self.buffer, name);
        self.write("\",\"Delta\":");
        self.write(&delta.to_string());
        self.buffer.push(b'}');
        Ok(())
    }

    /// Port of `CountersBulkInsertOperation.WritePrefixForNewCommand`.
    fn write_counters_prefix(&mut self) {
        self.counters.first = true;
        self.counters.in_batch = 0;
        let id = self.counters.id.clone().unwrap_or_default();
        self.write("{\"Id\":\"");
        write_string(&mut self.buffer, &id);
        self.write("\",\"Type\":\"Counters\",\"Counters\":{\"DocumentId\":\"");
        write_string(&mut self.buffer, &id);
        self.write("\",\"Operations\":[");
    }

    /// Port of the `TimeSeriesBulkInsertBase` constructor.
    fn start_time_series(&mut self) -> Result<()> {
        self.end_previous_command_if_needed()?;
        self.in_progress = InProgress::TimeSeries;
        Ok(())
    }

    /// Port of `TimeSeriesBulkInsertBase.AppendAsyncInternal` (the part inside the lock).
    fn write_time_series_append(
        &mut self,
        series: &mut TimeSeriesState,
        batch_size: usize,
        timestamp: &DateTime<Utc>,
        values: &[f64],
        tag: Option<&str>,
    ) {
        if series.first {
            if !self.first {
                self.write_comma();
            }
            self.write_time_series_prefix(series);
        } else if series.in_batch >= batch_size {
            self.write("]}},");
            self.write_time_series_prefix(series);
        }
        series.in_batch += 1;
        if !series.first {
            self.write_comma();
        }
        series.first = false;

        self.buffer.push(b'[');
        self.write(&dotnet_ticks(timestamp).to_string());
        self.write_comma();
        self.write(&values.len().to_string());
        self.write_comma();
        for (i, value) in values.iter().enumerate() {
            if i > 0 {
                self.write_comma();
            }
            self.write(&format_double(*value));
        }
        if let Some(tag) = tag {
            self.write(",\"");
            write_string(&mut self.buffer, tag);
            self.buffer.push(b'"');
        }
        self.buffer.push(b']');
    }

    /// Port of `TimeSeriesBulkInsertBase.WritePrefixForNewCommand`.
    fn write_time_series_prefix(&mut self, series: &mut TimeSeriesState) {
        series.first = true;
        series.in_batch = 0;
        self.write("{\"Id\":\"");
        write_string(&mut self.buffer, &series.id);
        self.write("\",\"Type\":\"TimeSeriesBulkInsert\",\"TimeSeries\":{\"Name\":\"");
        write_string(&mut self.buffer, &series.name);
        self.write("\",\"Appends\":[");
    }

    /// Port of `TimeSeriesBulkInsertBase.Dispose`.
    fn end_time_series(&mut self, series: &TimeSeriesState) {
        self.in_progress = InProgress::None;
        if !series.first {
            self.write("]}}");
        }
    }

    /// Port of `AttachmentsBulkInsertOperation.StoreAsync` (the command before the content).
    ///
    /// As in C#, this doesn't clear `_first`: a command written after an attachment that
    /// opened the stream has no comma before it, which the server accepts.
    fn write_attachment_header(
        &mut self,
        id: &str,
        name: &str,
        content_type: Option<&str>,
        length: u64,
        remote_parameters: Option<&RemoteAttachmentParameters>,
    ) -> Result<()> {
        if !self.first {
            self.write_comma();
        }
        self.write("{\"Id\":\"");
        write_string(&mut self.buffer, id);
        self.write("\",\"Type\":\"AttachmentPUT\",\"Name\":\"");
        write_string(&mut self.buffer, name);
        if let Some(content_type) = content_type {
            self.write("\",\"ContentType\":\"");
            write_string(&mut self.buffer, content_type);
        }
        self.write("\",\"ContentLength\":");
        self.write(&length.to_string());
        if let Some(remote_parameters) = remote_parameters {
            // 7.2: the server uploads the attachment to remote storage later.
            self.write(",\"RemoteParameters\":");
            serde_json::to_writer(&mut self.buffer, remote_parameters)
                .map_err(|e| Error::serialization("RemoteAttachmentParameters", e))?;
        }
        self.buffer.push(b'}');
        Ok(())
    }

    /// Port of the heartbeat command in `SendHeartBeatAsync`.
    fn write_heartbeat(&mut self) {
        if !self.first {
            self.write_comma();
        }
        self.first = false;
        self.in_progress = InProgress::None;
        self.write("{\"Type\":\"HeartBeat\"}");
    }
}

/// C#'s `StringComparison.OrdinalIgnoreCase`, close enough for document ids.
fn eq_ignore_case(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase()
}

/// Port of `VerifyValidId`.
fn verify_valid_id(id: &str) -> Result<()> {
    if id.is_empty() {
        return Err(Error::BulkInsertInvalidOperation {
            message: "Document id must have a non empty value".to_owned(),
        });
    }
    if id.ends_with('|') {
        return Err(Error::not_supported(format!(
            "Document ids cannot end with '|', but was called with {id}"
        )));
    }
    Ok(())
}

/// Port of `CheckServerVersion`: servers before 6.0.2 (and 5.4 before 5.4.110) don't know
/// the heartbeat command.
fn check_server_version(server_version: Option<&str>) -> bool {
    let Some(version) = server_version.and_then(parse_version) else {
        return false;
    };
    let (major, minor, build) = version;
    // Version 6 only from 6.0.2.
    if major == 6 && minor > 0 {
        return true;
    }
    if major == 6 && minor == 0 && build < 2 {
        return false;
    }
    // 5.4.110 or higher.
    major > 5 || (major == 5 && minor >= 4 && build >= 110)
}

/// Port of `Version.TryParse`: two to four non-negative components; a missing build is -1.
fn parse_version(text: &str) -> Option<(i64, i64, i64)> {
    let parts: Vec<i64> = text
        .split('.')
        .map(|part| part.parse::<i64>().ok().filter(|n| *n >= 0))
        .collect::<Option<_>>()?;
    match parts.as_slice() {
        [major, minor] => Some((*major, *minor, -1)),
        [major, minor, build] | [major, minor, build, _] => Some((*major, *minor, *build)),
        _ => None,
    }
}

/// Port of `ValidateTimeSeriesName`.
fn validate_time_series_name(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(Error::invalid_argument(
            "Time series name cannot be null or empty, (Parameter 'name')",
        ));
    }
    let prefix = constants::headers::INCREMENTAL_TIME_SERIES_PREFIX;
    if name
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        && !name.contains('@')
    {
        return Err(Error::invalid_argument(format!(
            "Time Series name cannot start with {prefix} prefix, (Parameter 'name')"
        )));
    }
    Ok(())
}

fn require_document_id(id: &str) -> Result<()> {
    if id.is_empty() {
        return Err(Error::invalid_argument(
            "Document id cannot be null or empty (Parameter 'id')",
        ));
    }
    Ok(())
}

fn content_encoding(algorithm: HttpCompressionAlgorithm) -> &'static str {
    match algorithm {
        HttpCompressionAlgorithm::Zstd => constants::headers::encodings::ZSTD,
        _ => constants::headers::encodings::GZIP,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Inner {
    fn writer(&self) -> MutexGuard<'_, CommandWriter> {
        lock(&self.writer)
    }

    fn operation_id(&self) -> Option<i64> {
        self.operation.get().map(|(id, _)| *id)
    }

    fn node_tag(&self) -> Option<&str> {
        self.operation.get().and_then(|(_, tag)| tag.as_deref())
    }

    /// Port of `IsHeartbeatIntervalExceeded`.
    fn heartbeat_interval_exceeded(&self) -> bool {
        self.writer().last_flush.elapsed() >= self.heartbeat_interval
    }

    /// Starts the heartbeat timer (C# starts it in the constructor) if a tokio runtime runs
    /// and it isn't running yet.
    fn start_heartbeat(self: &Arc<Self>) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        if self.heartbeat_started.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak = Arc::downgrade(self);
        let interval = self.heartbeat_interval;
        let task = runtime.spawn(async move {
            let mut ticker =
                tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
            loop {
                ticker.tick().await;
                let Some(inner) = weak.upgrade() else {
                    break;
                };
                inner.send_heartbeat().await;
            }
        });
        *lock(&self.heartbeat) = Some(task);
    }

    /// Port of `SendHeartBeatAsync`: when nothing was flushed for a while, writes a heartbeat
    /// and flushes. Skipped while a store method writes. Errors are ignored.
    async fn send_heartbeat(self: &Arc<Self>) {
        if !self.heartbeat_interval_exceeded() {
            return;
        }
        // If locked, a store method is already writing.
        let Ok(mut stream) = self.stream.try_lock() else {
            return;
        };
        if self.disposed.load(Ordering::Acquire) {
            return;
        }
        let _ = async {
            self.execute_before_store(&mut stream).await?;
            {
                let mut writer = self.writer();
                writer.end_previous_command_if_needed()?;
                if !check_server_version(self.executor.last_server_version().as_deref()) {
                    return Ok(());
                }
                writer.write_heartbeat();
            }
            self.flush_if_needed(&mut stream, true)
                .await
                .map_err(|BodyClosed| Error::invalid_operation("the stream is closed"))
        }
        .await;
    }

    /// Port of `ExecuteBeforeStore`: starts the request on first use and reports a request
    /// that failed.
    async fn execute_before_store(self: &Arc<Self>, stream: &mut StreamState) -> Result<()> {
        if let Some(message) = &stream.broken {
            return Err(Error::BulkInsertAborted {
                message: message.clone(),
            });
        }
        if stream.sink.is_none() {
            if !matches!(stream.execute, Execute::NotStarted) {
                // The request failed to start, or starting it was canceled.
                stream.execute.outcome().await?;
                return Err(Error::BulkInsertAborted {
                    message: "The bulk insert request ended before it was ready".to_owned(),
                });
            }
            self.start_heartbeat();
            self.wait_for_id().await?;
            self.ensure_stream(stream).await?;
        }
        if self.has_progress_handlers.load(Ordering::Acquire) && stream.progress_task.is_none() {
            stream.progress_task = self.subscribe_to_progress().await?;
        }
        if stream.execute.is_faulted() {
            let error = match stream.execute.outcome().await {
                Err(error) => error,
                Ok(()) => return Ok(()),
            };
            return Err(self.bulk_insert_aborted(error, None).await);
        }
        Ok(())
    }

    /// Port of `WaitForId`: reserves the operation id on a node.
    async fn wait_for_id(&self) -> Result<()> {
        if self.operation.get().is_some() {
            return Ok(());
        }
        let mut command = GetNextOperationIdCommand::new();
        self.executor.execute(&mut command, None).await?;
        let node_tag = command.node_tag().map(str::to_owned);
        let _ = self.operation.set((command.into_result(), node_tag));
        Ok(())
    }

    /// The `BulkInsertObserver` subscription of `WaitForId`: forwards the operation's
    /// progress to the `on_progress` handlers.
    async fn subscribe_to_progress(&self) -> Result<Option<JoinHandle<()>>> {
        let (Some(id), Some(node_tag)) = (self.operation_id(), self.node_tag()) else {
            return Ok(None);
        };
        let changes = self
            .store
            .changes_for_node(Some(&self.database), node_tag)?;
        let mut changes = changes.for_operation_id(id)?;
        changes.ensure_subscribed_now().await?;
        let progress = self.progress.clone();
        Ok(Some(tokio::spawn(async move {
            while let Some(change) = changes.next().await {
                // Port of BulkInsertObserver.OnNext; errors are ignored (OnError).
                if let Ok(change) = change
                    && change.state.status == OperationStatus::InProgress
                    && let Some(OperationProgress::BulkInsert(value)) = &change.state.progress
                {
                    progress.invoke(value);
                }
            }
        })))
    }

    /// Port of `EnsureStreamAsync` (and the writer's): starts the request in the background
    /// and waits until it reads its body (C#'s `StreamExposer.OutputStream`).
    async fn ensure_stream(&self, stream: &mut StreamState) -> Result<()> {
        let Some(id) = self.operation_id() else {
            return Err(Error::invalid_operation(
                "The bulk insert operation has no id",
            ));
        };
        let (sink, body, started) =
            body_channel(self.compression).map_err(|error| Error::BulkInsertAborted {
                message: format!("Could not start compressing the bulk insert: {error}"),
            })?;
        let mut command = BulkInsertCommand::new(
            id,
            StreamBody::new(body),
            self.node_tag().map(str::to_owned),
            self.skip_overwrite_if_unchanged,
            self.compression
                .map(|(algorithm, _)| content_encoding(algorithm)),
        );
        let executor = self.executor.clone();
        // Recorded at once, so a canceled call leaves a request that the next call reports.
        stream.execute = Execute::Running(tokio::spawn(async move {
            executor.execute(&mut command, None).await
        }));
        // The body is dropped unread when the request fails before sending it.
        if started.await.is_err() {
            return Err(match stream.execute.outcome().await {
                Err(error) => error,
                Ok(()) => {
                    let message =
                        "The bulk insert request ended without reading its body".to_owned();
                    stream.execute = Execute::Failed {
                        message: message.clone(),
                        error: None,
                    };
                    Error::BulkInsertProtocolViolation { message }
                }
            });
        }
        self.writer().buffer.push(b'[');
        stream.sink = Some(sink);
        Ok(())
    }

    /// Port of `FlushIfNeeded` (`BulkInsertOperation`'s and the writer's): sends the buffer
    /// when it is over 1 MiB, when the previous one was taken by the HTTP client, or when
    /// forced (or the heartbeat interval passed).
    async fn flush_if_needed(
        &self,
        stream: &mut StreamState,
        force: bool,
    ) -> std::result::Result<(), BodyClosed> {
        let force = force || self.heartbeat_interval_exceeded();
        let Some(sink) = stream.sink.as_ref() else {
            return Ok(());
        };
        let needed = force || sink.is_idle() || self.writer().buffer.len() > MAX_SIZE_IN_BUFFER;
        if needed {
            self.send_buffer(stream, force).await?;
        }
        Ok(())
    }

    /// Sends what the buffer holds (C# swaps the buffers and writes the full one).
    async fn send_buffer(
        &self,
        stream: &mut StreamState,
        force: bool,
    ) -> std::result::Result<(), BodyClosed> {
        let Some(sink) = stream.sink.as_mut() else {
            return Ok(());
        };
        // Reserve room first, so a canceled call loses nothing.
        let permit = sink.reserve().await?;
        let chunk = std::mem::take(&mut self.writer().buffer);
        let flush = sink.is_initial_write() || force;
        sink.send(permit, chunk, flush)?;
        if flush {
            self.writer().last_flush = Instant::now();
        }
        Ok(())
    }

    /// Port of `GetExceptionFromOperation`: the server's error, if the operation faulted.
    async fn exception_from_operation(&self) -> Result<Option<Error>> {
        let Some(id) = self.operation_id() else {
            return Ok(None);
        };
        let mut command = GetOperationStateCommand::new(id, self.node_tag());
        self.executor.execute(&mut command, None).await?;
        Ok(match command.into_result().and_then(|state| state.result) {
            Some(OperationResult::Exception(error)) => Some(Error::BulkInsertAborted {
                message: error.error.unwrap_or_default(),
            }),
            _ => None,
        })
    }

    /// Port of `ThrowBulkInsertAborted`: "Failed to execute bulk insert", with the server's
    /// error, the error of the final flush and the request's error (C#'s inner
    /// `AggregateException`) on the following lines.
    async fn bulk_insert_aborted(&self, error: Error, flush_error: Option<Error>) -> Error {
        let mut errors = Vec::with_capacity(3);
        match self.exception_from_operation().await {
            Ok(Some(from_server)) => errors.push(from_server),
            Ok(None) => {}
            Err(failure) => errors.push(failure),
        }
        errors.extend(flush_error);
        errors.push(error);
        let mut message = "Failed to execute bulk insert".to_owned();
        for error in &errors {
            message.push('\n');
            message.push_str(&error.to_string());
        }
        Error::BulkInsertAborted { message }
    }

    /// Port of `HandleErrors` for a failed write: the server's error if the operation
    /// faulted, else the request's (`ThrowOnUnavailableStream`).
    async fn handle_errors(&self, stream: &mut StreamState, document_id: &str) -> Error {
        // Errors reading the state are ignored: the server is probably down, and the
        // original error is reported.
        if let Ok(Some(from_server)) = self.exception_from_operation().await {
            return from_server;
        }
        self.throw_on_unavailable_stream(stream, document_id).await
    }

    /// Port of `ThrowOnUnavailableStream`: fails the request body and reports the request's
    /// error.
    async fn throw_on_unavailable_stream(&self, stream: &mut StreamState, id: &str) -> Error {
        let message = format!("Write to stream failed at document with id {id}.");
        if let Some(sink) = &stream.sink {
            sink.fail(message.clone()).await;
        }
        match stream.execute.outcome().await {
            Err(error) => error,
            Ok(()) => Error::BulkInsertAborted { message },
        }
    }

    /// Port of `GetIdAsync`: the entity's id, or a generated one.
    async fn id_for<T: Document>(&self, entity: &T) -> Result<String> {
        if let Some(id) = self.generate_ids.try_get_id_from_instance(entity) {
            return Ok(id);
        }
        let entity_type =
            EntityType::of::<T>().with_document(T::DESCRIPTOR.collection, T::DESCRIPTOR.type_name);
        let id = self
            .conventions
            .generate_document_id(&self.database, EntityRef::with_type(entity, entity_type))
            .await?
            .unwrap_or_default();
        if id.starts_with('/') {
            return Err(Error::invalid_operation(format!(
                "Cannot use value '{id}' as a document id because it begins with a '/'"
            )));
        }
        Ok(id)
    }

    /// The document C# writes with `ToBlittable(entity, metadata)`: the entity without its
    /// identity property, with `@metadata` (adding `@collection` and the type name, as
    /// `StoreAsync` does).
    fn document_json<T: Document>(
        &self,
        entity: &T,
        id: &str,
        mut meta: Map<String, Value>,
    ) -> Result<Vec<u8>> {
        let entity_type =
            EntityType::of::<T>().with_document(T::DESCRIPTOR.collection, T::DESCRIPTOR.type_name);
        if !meta.contains_key(metadata::COLLECTION)
            && let Some(collection) = self
                .conventions
                .collection_name_for_entity(EntityRef::with_type(entity, entity_type))?
        {
            meta.insert(metadata::COLLECTION.to_owned(), Value::String(collection));
        }
        if let Some((key, name)) = self.conventions.type_name_metadata(&entity_type)
            && !meta.contains_key(key)
        {
            meta.insert(key.to_owned(), Value::String(name));
        }
        let type_name = std::any::type_name::<T>();
        let value = serde_json::to_value(entity).map_err(|e| Error::serialization(type_name, e))?;
        let Value::Object(mut body) = value else {
            return Err(Error::invalid_operation(format!(
                "Cannot store '{id}': {type_name} doesn't serialize to a JSON object. Documents are JSON objects; wrap the value in a struct."
            )));
        };
        let removes_identity =
            !T::DESCRIPTOR.dynamic || self.conventions.add_id_field_to_dynamic_objects();
        if removes_identity && let Some(property) = T::DESCRIPTOR.identity_property {
            body.remove(property);
        }
        body.insert(metadata::KEY.to_owned(), Value::Object(meta));
        serde_json::to_vec(&body).map_err(|e| Error::serialization(type_name, e))
    }

    /// Port of `StoreAsync(entity, id, metadata)`.
    async fn store<T: Document>(
        self: &Arc<Self>,
        entity: &T,
        id: &str,
        meta: Map<String, Value>,
    ) -> Result<()> {
        verify_valid_id(id)?;
        // Serialized before anything is written, so a serialization error leaves the stream
        // intact (C# fails the whole bulk insert).
        let document = self.document_json(entity, id, meta)?;
        let mut stream = self.stream.lock().await;
        self.execute_before_store(&mut stream).await?;
        self.writer().write_put(id, &document)?;
        if self.flush_if_needed(&mut stream, false).await.is_err() {
            return Err(self.handle_errors(&mut stream, id).await);
        }
        Ok(())
    }

    /// Port of `CountersBulkInsertOperation.IncrementAsync`.
    async fn increment(self: &Arc<Self>, id: &str, name: &str, delta: i64) -> Result<()> {
        let mut stream = self.stream.lock().await;
        self.execute_before_store(&mut stream).await?;
        self.writer().write_counter_increment(id, name, delta)?;
        if self.flush_if_needed(&mut stream, false).await.is_err() {
            let current = self.writer().counters.id.clone().unwrap_or_default();
            return Err(self.handle_errors(&mut stream, &current).await);
        }
        Ok(())
    }

    /// Port of `TimeSeriesBulkInsertBase.AppendAsyncInternal`.
    async fn append(
        self: &Arc<Self>,
        series: &mut TimeSeriesState,
        timestamp: &DateTime<Utc>,
        values: &[f64],
        tag: Option<&str>,
    ) -> Result<()> {
        let mut stream = self.stream.lock().await;
        self.execute_before_store(&mut stream).await?;
        self.writer().write_time_series_append(
            series,
            self.time_series_batch_size,
            timestamp,
            values,
            tag,
        );
        if self.flush_if_needed(&mut stream, false).await.is_err() {
            return Err(self.handle_errors(&mut stream, &series.id).await);
        }
        Ok(())
    }

    /// Port of `AttachmentsBulkInsertOperation.StoreAsync`.
    async fn store_attachment(
        self: &Arc<Self>,
        id: &str,
        name: &str,
        content: AttachmentContent,
        content_type: Option<&str>,
        remote_parameters: Option<&RemoteAttachmentParameters>,
    ) -> Result<()> {
        // Port of PutAttachmentCommandHelper.TryValidateStream: a stream that was already sent
        // is refused before anything about the attachment is written, so the bulk insert
        // can go on.
        if let AttachmentContent::Stream(body, _) = &content
            && body.is_consumed()
        {
            return Err(crate::documents::operations::attachments::stream_was_already_used());
        }
        let mut stream = self.stream.lock().await;
        self.writer().end_previous_command_if_needed()?;
        self.execute_before_store(&mut stream).await?;
        let length = match &content {
            AttachmentContent::Bytes(bytes) => bytes.len() as u64,
            AttachmentContent::Stream(_, length) => *length,
        };
        self.writer()
            .write_attachment_header(id, name, content_type, length, remote_parameters)?;
        if self.flush_if_needed(&mut stream, false).await.is_err() {
            return Err(self.handle_errors(&mut stream, id).await);
        }
        match content {
            AttachmentContent::Bytes(bytes) => {
                // C# copies the content into the buffer.
                self.writer().buffer.extend_from_slice(&bytes);
            }
            AttachmentContent::Stream(body, length) => {
                // Everything before the content goes first; the content is then streamed.
                if self.send_buffer(&mut stream, false).await.is_err() {
                    return Err(self.handle_errors(&mut stream, id).await);
                }
                self.stream_attachment(&mut stream, id, name, body, length)
                    .await?;
            }
        }
        if self.flush_if_needed(&mut stream, false).await.is_err() {
            return Err(self.handle_errors(&mut stream, id).await);
        }
        Ok(())
    }

    /// Streams exactly `length` bytes of an attachment to the request body.
    async fn stream_attachment(
        &self,
        stream: &mut StreamState,
        id: &str,
        name: &str,
        body: StreamBody,
        length: u64,
    ) -> Result<()> {
        let Some(mut content) = body.take() else {
            // Another request took the stream after `store_attachment` checked it. The
            // attachment's command is already written, so the bulk insert can't go on.
            let message = format!(
                "Write to stream failed at document with id {id}. The stream of the attachment '{name}' was already sent and cannot be sent again."
            );
            if let Some(sink) = &stream.sink {
                sink.fail(message.clone()).await;
            }
            stream.broken = Some(message.clone());
            return Err(Error::BulkInsertAborted { message });
        };
        stream.broken = Some(format!(
            "The bulk insert can't continue: streaming the attachment '{name}' of '{id}' was canceled"
        ));
        let mut remaining = length;
        let mut failure = None;
        while remaining > 0 {
            match content.next().await {
                Some(Ok(chunk)) => {
                    let take = chunk
                        .len()
                        .min(usize::try_from(remaining).unwrap_or(usize::MAX));
                    let Some(sink) = stream.sink.as_mut() else {
                        failure = Some("the request body is gone".to_owned());
                        break;
                    };
                    if sink.write(chunk[..take].to_vec(), false).await.is_err() {
                        stream.broken = None;
                        return Err(self.handle_errors(stream, id).await);
                    }
                    remaining -= take as u64;
                }
                Some(Err(error)) => {
                    failure = Some(format!("{error}"));
                    break;
                }
                None => {
                    failure = Some(format!(
                        "the stream ended after {} of {length} bytes",
                        length - remaining
                    ));
                    break;
                }
            }
        }
        if let Some(failure) = failure {
            let message = format!("Write to stream failed at document with id {id}. {failure}");
            if let Some(sink) = &stream.sink {
                sink.fail(message.clone()).await;
            }
            stream.broken = Some(message.clone());
            return Err(Error::BulkInsertAborted { message });
        }
        stream.broken = None;
        Ok(())
    }

    /// Port of `DisposeAsync` (with the writer's dispose): ends the stream and waits for the
    /// server's answer.
    async fn dispose(self: &Arc<Self>) -> Result<()> {
        // Taking the stream lock first lets a heartbeat in progress finish its write.
        let mut stream = self.stream.lock().await;
        if self.disposed.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        if let Some(heartbeat) = lock(&self.heartbeat).take() {
            heartbeat.abort();
        }
        let result = self.dispose_locked(&mut stream).await;
        if let Some(progress) = stream.progress_task.take() {
            progress.abort();
        }
        result
    }

    async fn dispose_locked(&self, stream: &mut StreamState) -> Result<()> {
        // Port of `EndPreviousCommandIfNeeded`. A time series command still open (its writer
        // was leaked) fails, as in C#; the request is ended too, which C# leaves running.
        let open_time_series = self.writer().end_previous_command_if_needed().err();
        let mut flush_error = None;
        if let Some(error) = open_time_series {
            if let Some(sink) = stream.sink.take() {
                sink.fail(error.to_string()).await;
            }
            let _ = stream.execute.outcome().await;
            return Err(error);
        }
        if let Some(message) = stream.broken.clone() {
            // An attachment was cut off: the body can't be ended properly.
            if let Some(sink) = stream.sink.take() {
                sink.fail(message.clone()).await;
            }
            flush_error = Some(Error::BulkInsertAborted { message });
        } else if let Some(mut sink) = stream.sink.take() {
            let tail = {
                let mut writer = self.writer();
                writer.buffer.push(b']');
                std::mem::take(&mut writer.buffer)
            };
            let written = match sink.write(tail, true).await {
                Ok(()) => sink.finish().await,
                Err(closed) => Err(closed),
            };
            if written.is_err() {
                flush_error = Some(Error::BulkInsertAborted {
                    message: "The bulk insert request ended before all of its data was sent"
                        .to_owned(),
                });
            }
            // Dropping the sink ends the request body (`StreamExposer.Done()`).
        }
        if self.operation_id().is_none() {
            // Closing without a single store.
            return Ok(());
        }
        if let Err(error) = stream.execute.outcome().await {
            return Err(self.bulk_insert_aborted(error, flush_error).await);
        }
        Ok(())
    }

    /// Stops the background tasks without finishing (no runtime to finish on).
    fn stop_background(&self) {
        if let Some(heartbeat) = lock(&self.heartbeat).take() {
            heartbeat.abort();
        }
        if let Ok(mut stream) = self.stream.try_lock()
            && let Some(progress) = stream.progress_task.take()
        {
            progress.abort();
        }
    }
}

/// Opening bulk inserts.
impl DocumentStore {
    /// Port of `BulkInsert()`: a bulk insert into the store's default database.
    ///
    /// Fails if the store has no default database or was closed.
    pub fn bulk_insert(&self) -> Result<BulkInsertOperation> {
        self.bulk_insert_with(None, BulkInsertOptions::new())
    }

    /// Port of `BulkInsert(database, options)`: a bulk insert into `database` (the default
    /// database when `None`) with `options`.
    ///
    /// ```no_run
    /// use ravendb_client::documents::bulk_insert::{BulkInsertOptions, CompressionLevel};
    ///
    /// # fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// let bulk_insert = store.bulk_insert_with(
    ///     Some("Northwind"),
    ///     BulkInsertOptions::new().with_compression_level(CompressionLevel::Fastest),
    /// )?;
    /// # Ok(()) }
    /// ```
    pub fn bulk_insert_with(
        &self,
        database: Option<&str>,
        options: BulkInsertOptions,
    ) -> Result<BulkInsertOperation> {
        let database = self.get_database(database)?;
        BulkInsertOperation::new(database, self, options)
    }
}

impl BulkInsertOperation {
    /// Port of the `BulkInsertOperation(database, store, options)` constructor.
    fn new(database: &str, store: &DocumentStore, options: BulkInsertOptions) -> Result<Self> {
        if database.trim().is_empty() {
            return Err(Error::BulkInsertInvalidOperation {
                message: "Cannot start bulk insert operation without specifying a name of a database to operate on. Database name can be passed as an argument when bulk insert is being created or default database can be defined using 'DocumentStore.Database' property.".to_owned(),
            });
        }
        let executor = store.request_executor(Some(database))?;
        let conventions = executor.conventions().clone();
        let compression =
            (options.compression_level != CompressionLevel::NoCompression).then(|| {
                (
                    conventions.http_compression_algorithm(),
                    options.compression_level,
                )
            });
        let heartbeat_interval = options
            .heartbeat_check_interval
            .map(|interval| (interval / 4).max(Duration::from_millis(1)))
            .unwrap_or(DEFAULT_HEARTBEAT_CHECK_INTERVAL);
        let time_series_batch_size =
            usize::try_from(conventions.bulk_insert_time_series_batch_size()).unwrap_or(1024);
        let inner = Arc::new(Inner {
            database: database.to_owned(),
            store: store.clone(),
            generate_ids: GenerateEntityIdOnTheClient::new(conventions.clone(), database),
            conventions,
            executor,
            skip_overwrite_if_unchanged: options.skip_overwrite_if_unchanged,
            compression,
            time_series_batch_size,
            heartbeat_interval,
            writer: Mutex::new(CommandWriter::new()),
            stream: tokio::sync::Mutex::new(StreamState::default()),
            operation: OnceLock::new(),
            progress: Arc::new(Event::new()),
            has_progress_handlers: AtomicBool::new(false),
            heartbeat: Mutex::new(None),
            heartbeat_started: AtomicBool::new(false),
            disposed: AtomicBool::new(false),
        });
        inner.start_heartbeat();
        Ok(Self {
            inner,
            finished: false,
        })
    }

    /// Port of `OperationId`: the id of the server operation, once the first store started
    /// it.
    pub fn operation_id(&self) -> Option<i64> {
        self.inner.operation_id()
    }

    /// Port of `OnProgress`: `handler` runs with the server's progress while the bulk insert
    /// runs, through the Changes API of the node it runs on.
    ///
    /// Register handlers before the first store, as in C#; handlers registered later start
    /// receiving progress with the next call.
    pub fn on_progress(
        &self,
        handler: impl Fn(&BulkInsertProgress) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.inner
            .has_progress_handlers
            .store(true, Ordering::Release);
        self.inner.progress.add(handler)
    }

    /// Port of `StoreAsync(entity)`: stores `entity` under the id in its identity field, or a
    /// generated one (HiLo by default), and returns the id. The entity isn't changed: use
    /// the returned id.
    ///
    /// Fails with [`Error::BulkInsertInvalidOperation`] when no id can be generated (types
    /// without a collection, such as `serde_json::Value`): use
    /// [`store_with_id`](Self::store_with_id).
    pub async fn store<T: Document>(&mut self, entity: &T) -> Result<String> {
        self.store_with_metadata(entity, Map::new()).await
    }

    /// Port of `StoreAsync(entity, id)`: stores `entity` under `id`.
    ///
    /// Ids must not be empty or end with `|` (server-generated ids aren't supported).
    pub async fn store_with_id<T: Document>(&mut self, entity: &T, id: &str) -> Result<()> {
        self.inner.store(entity, id, Map::new()).await
    }

    /// Port of `StoreAsync(entity, metadata)`: stores `entity` with extra metadata, under the
    /// metadata's `@id` if it has one, else as [`store`](Self::store) does. Returns the id.
    ///
    /// `@collection` and the type name (`Raven-Rust-Type`, or `Raven-Clr-Type` when the
    /// conventions name a .NET type) are added unless the metadata has them.
    pub async fn store_with_metadata<T: Document>(
        &mut self,
        entity: &T,
        metadata: Map<String, Value>,
    ) -> Result<String> {
        let id = match metadata.get(metadata::ID) {
            Some(Value::String(id)) => id.clone(),
            _ => self.inner.id_for(entity).await?,
        };
        self.inner.store(entity, &id, metadata).await?;
        Ok(id)
    }

    /// Port of `StoreAsync(entity, id, metadata)`: stores `entity` under `id` with extra
    /// metadata.
    pub async fn store_with_id_and_metadata<T: Document>(
        &mut self,
        entity: &T,
        id: &str,
        metadata: Map<String, Value>,
    ) -> Result<()> {
        self.inner.store(entity, id, metadata).await
    }

    /// Port of `CountersFor(id)`: increments counters of the document `id` (stored in this
    /// bulk insert or already in the database).
    pub fn counters_for(&mut self, id: &str) -> Result<CountersBulkInsert<'_>> {
        require_document_id(id)?;
        Ok(CountersBulkInsert {
            operation: self,
            id: id.to_owned(),
        })
    }

    /// Port of `TimeSeriesFor(id, name)`: appends entries to the time series `name` of the
    /// document `id`. The time series command stays open until the returned writer is
    /// dropped (C#'s `Dispose`); the borrow keeps other calls out meanwhile.
    pub fn time_series_for(&mut self, id: &str, name: &str) -> Result<TimeSeriesBulkInsert<'_>> {
        require_document_id(id)?;
        validate_time_series_name(name)?;
        self.inner.writer().start_time_series()?;
        Ok(TimeSeriesBulkInsert {
            operation: self,
            series: TimeSeriesState {
                id: id.to_owned(),
                name: name.to_owned(),
                first: true,
                in_batch: 0,
            },
        })
    }

    /// Port of `TimeSeriesFor<TValues>(id, name)`: appends entries whose values are a `V`
    /// (a [`TimeSeriesValues`] type) to a time series of the document `id`. `name` defaults
    /// to the collection name the conventions give `V` (`HeartRate` → `HeartRates`), as for
    /// [`DocumentSession::typed_time_series_for`](crate::DocumentSession::typed_time_series_for).
    ///
    /// As for [`time_series_for`](Self::time_series_for), the time series command stays open
    /// until the returned writer is dropped.
    ///
    /// ```no_run
    /// use ravendb_client::TimeSeriesValues;
    ///
    /// #[derive(Debug, Default, TimeSeriesValues)]
    /// struct HeartRate {
    ///     #[time_series_value(0)]
    ///     bpm: f64,
    /// }
    ///
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// let now = chrono::Utc::now();
    /// let mut bulk_insert = store.bulk_insert()?;
    /// {
    ///     // the time series "HeartRates"
    ///     let mut heart_rates = bulk_insert.typed_time_series_for::<HeartRate>("users/1", None)?;
    ///     heart_rates.append(now, &HeartRate { bpm: 72.0 }).await?;
    ///     heart_rates
    ///         .append_with_tag(now + chrono::TimeDelta::minutes(1), &HeartRate { bpm: 75.0 }, "watches/fitbit")
    ///         .await?;
    /// }
    /// bulk_insert.finish().await?;
    /// # Ok(()) }
    /// ```
    pub fn typed_time_series_for<V: TimeSeriesValues + 'static>(
        &mut self,
        id: &str,
        name: Option<&str>,
    ) -> Result<TypedTimeSeriesBulkInsert<'_, V>> {
        require_document_id(id)?;
        // Port of `TimeSeriesOperations.GetTimeSeriesName<TValues>(conventions)`.
        let default_name;
        let name = match name {
            Some(name) => name,
            None => {
                default_name = self
                    .inner
                    .conventions
                    .collection_name(&EntityType::of::<V>())?
                    .ok_or_else(|| {
                        Error::invalid_argument(
                            "Time series name cannot be null or empty, (Parameter 'name')",
                        )
                    })?;
                &default_name
            }
        };
        Ok(TypedTimeSeriesBulkInsert {
            inner: self.time_series_for(id, name)?,
            _values: PhantomData,
        })
    }

    /// Port of `AttachmentsFor(id)`: stores attachments of the document `id`.
    pub fn attachments_for(&mut self, id: &str) -> Result<AttachmentsBulkInsert<'_>> {
        require_document_id(id)?;
        Ok(AttachmentsBulkInsert {
            operation: self,
            id: id.to_owned(),
        })
    }

    /// Port of `AbortAsync`: kills the operation on the server. The following calls, and
    /// [`finish`](Self::finish), fail with [`Error::BulkInsertAborted`]. Does nothing before
    /// the first store.
    pub async fn abort(&mut self) -> Result<()> {
        let Some(id) = self.inner.operation_id() else {
            // Nothing was done, nothing to kill.
            return Ok(());
        };
        let mut command = KillOperationCommand::new(id, self.inner.node_tag());
        match self.inner.executor.execute(&mut command, None).await {
            Ok(()) => Ok(()),
            Err(error) if error.is_raven() => Err(Error::BulkInsertAborted {
                message: "Unable to kill this bulk insert operation, because it was not found on the server.".to_owned(),
            }),
            Err(error) => Err(error),
        }
    }

    /// Port of `DisposeAsync`: ends the stream, waits for the server to process everything
    /// and reports its errors as [`Error::BulkInsertAborted`].
    pub async fn finish(mut self) -> Result<()> {
        self.finished = true;
        self.inner.dispose().await
    }
}

impl Drop for BulkInsertOperation {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        // Port of `Dispose`, as a best effort: finish in the background.
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                let inner = self.inner.clone();
                runtime.spawn(async move {
                    let _ = inner.dispose().await;
                });
            }
            Err(_) => self.inner.stop_background(),
        }
    }
}

/// Port of `BulkInsertOperation.CountersBulkInsert`: increments counters of one document;
/// from [`BulkInsertOperation::counters_for`].
///
/// Increments of the same document are sent as one command, as in C#.
#[derive(Debug)]
pub struct CountersBulkInsert<'a> {
    operation: &'a mut BulkInsertOperation,
    id: String,
}

impl CountersBulkInsert<'_> {
    /// Port of `IncrementAsync(name, delta)`: adds `delta` (which may be negative) to the
    /// counter `name`, creating it if needed.
    pub async fn increment(&mut self, name: &str, delta: i64) -> Result<()> {
        self.operation.inner.increment(&self.id, name, delta).await
    }
}

/// Port of `BulkInsertOperation.TimeSeriesBulkInsert`: appends entries to one time series;
/// from [`BulkInsertOperation::time_series_for`].
///
/// Dropping it ends the time series command (C#'s `Dispose`).
#[derive(Debug)]
pub struct TimeSeriesBulkInsert<'a> {
    operation: &'a mut BulkInsertOperation,
    series: TimeSeriesState,
}

impl TimeSeriesBulkInsert<'_> {
    /// Port of `AppendAsync(timestamp, value)`.
    pub async fn append(&mut self, timestamp: DateTime<Utc>, value: f64) -> Result<()> {
        self.append_internal(timestamp, &[value], None).await
    }

    /// Port of `AppendAsync(timestamp, value, tag)`.
    pub async fn append_with_tag(
        &mut self,
        timestamp: DateTime<Utc>,
        value: f64,
        tag: &str,
    ) -> Result<()> {
        self.append_internal(timestamp, &[value], Some(tag)).await
    }

    /// Port of `AppendAsync(timestamp, values)`.
    pub async fn append_values(&mut self, timestamp: DateTime<Utc>, values: &[f64]) -> Result<()> {
        self.append_internal(timestamp, values, None).await
    }

    /// Port of `AppendAsync(timestamp, values, tag)`.
    pub async fn append_values_with_tag(
        &mut self,
        timestamp: DateTime<Utc>,
        values: &[f64],
        tag: &str,
    ) -> Result<()> {
        self.append_internal(timestamp, values, Some(tag)).await
    }

    async fn append_internal(
        &mut self,
        timestamp: DateTime<Utc>,
        values: &[f64],
        tag: Option<&str>,
    ) -> Result<()> {
        let inner = self.operation.inner.clone();
        inner
            .append(&mut self.series, &timestamp, values, tag)
            .await
    }
}

impl Drop for TimeSeriesBulkInsert<'_> {
    fn drop(&mut self) {
        self.operation.inner.writer().end_time_series(&self.series);
    }
}

/// Port of `BulkInsertOperation.TypedTimeSeriesBulkInsert<TValues>`: appends entries whose
/// values are a `V` to one time series; from
/// [`BulkInsertOperation::typed_time_series_for`].
///
/// Dropping it ends the time series command (C#'s `Dispose`).
pub struct TypedTimeSeriesBulkInsert<'a, V> {
    inner: TimeSeriesBulkInsert<'a>,
    _values: PhantomData<fn() -> V>,
}

impl<V> std::fmt::Debug for TypedTimeSeriesBulkInsert<'_, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypedTimeSeriesBulkInsert")
            .field("id", &self.inner.series.id)
            .field("name", &self.inner.series.name)
            .field("values", &std::any::type_name::<V>())
            .finish_non_exhaustive()
    }
}

impl<V: TimeSeriesValues> TypedTimeSeriesBulkInsert<'_, V> {
    /// Port of `AppendAsync(timestamp, value)`: appends an entry with the values of `value`.
    ///
    /// The values are read from `value` at the call, so the future doesn't hold it.
    pub fn append(
        &mut self,
        timestamp: DateTime<Utc>,
        value: &V,
    ) -> impl Future<Output = Result<()>> + Send {
        let values = value.to_values();
        async move { self.inner.append_internal(timestamp, &values, None).await }
    }

    /// Port of `AppendAsync(timestamp, value, tag)`.
    pub fn append_with_tag(
        &mut self,
        timestamp: DateTime<Utc>,
        value: &V,
        tag: &str,
    ) -> impl Future<Output = Result<()>> + Send {
        let values = value.to_values();
        async move {
            self.inner
                .append_internal(timestamp, &values, Some(tag))
                .await
        }
    }

    /// Port of `AppendAsync(TimeSeriesEntry<TValues>)`: appends a typed entry: its
    /// timestamp, its [`value`](TypedTimeSeriesEntry::value) and its tag (as in C#, the
    /// entry's `values` aren't what is sent).
    pub fn append_entry(
        &mut self,
        entry: &TypedTimeSeriesEntry<V>,
    ) -> impl Future<Output = Result<()>> + Send {
        let values = entry.value.to_values();
        let timestamp = entry.timestamp;
        let tag = entry.tag.clone();
        async move {
            self.inner
                .append_internal(timestamp, &values, tag.as_deref())
                .await
        }
    }
}

/// Port of `BulkInsertOperation.AttachmentsBulkInsert`: stores attachments of one document;
/// from [`BulkInsertOperation::attachments_for`].
#[derive(Debug)]
pub struct AttachmentsBulkInsert<'a> {
    operation: &'a mut BulkInsertOperation,
    id: String,
}

impl AttachmentsBulkInsert<'_> {
    /// Port of `StoreAsync(name, stream)` for content in memory. Set the content type on the
    /// returned builder, then await it.
    ///
    /// ```no_run
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// let mut bulk_insert = store.bulk_insert()?;
    /// bulk_insert
    ///     .attachments_for("users/1")?
    ///     .store("photo.png", vec![1u8, 2, 3])
    ///     .content_type("image/png")
    ///     .await?;
    /// bulk_insert.finish().await?;
    /// # Ok(()) }
    /// ```
    pub fn store(
        &mut self,
        name: impl Into<String>,
        content: impl Into<Bytes>,
    ) -> StoreAttachment<'_> {
        StoreAttachment {
            operation: &mut *self.operation,
            id: &self.id,
            name: name.into(),
            content: AttachmentContent::Bytes(content.into()),
            content_type: None,
            remote_parameters: None,
        }
    }

    /// Port of `StoreAsync(name, stream)` for content read from a stream while it is sent:
    /// exactly `length` bytes are read from `content` (C# reads the stream's `Length`).
    ///
    /// A stream is read once. One that another request already took is refused with
    /// [`Error::InvalidOperation`] before anything is written (C#'s
    /// `PutAttachmentCommandHelper.TryValidateStream`), and the bulk insert goes on. A stream
    /// that ends early or fails aborts the bulk insert.
    pub fn store_stream(
        &mut self,
        name: impl Into<String>,
        content: StreamBody,
        length: u64,
    ) -> StoreAttachment<'_> {
        StoreAttachment {
            operation: &mut *self.operation,
            id: &self.id,
            name: name.into(),
            content: AttachmentContent::Stream(content, length),
            content_type: None,
            remote_parameters: None,
        }
    }
}

#[derive(Debug)]
enum AttachmentContent {
    Bytes(Bytes),
    Stream(StreamBody, u64),
}

/// An attachment to store, from [`AttachmentsBulkInsert::store`] and
/// [`AttachmentsBulkInsert::store_stream`]; await it to store it.
#[derive(Debug)]
#[must_use = "the attachment is stored when the builder is awaited"]
pub struct StoreAttachment<'a> {
    operation: &'a mut BulkInsertOperation,
    id: &'a str,
    name: String,
    content: AttachmentContent,
    content_type: Option<String>,
    remote_parameters: Option<RemoteAttachmentParameters>,
}

impl StoreAttachment<'_> {
    /// The attachment's content type, such as `image/png`.
    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }

    /// Port of `StoreAttachmentParameters.RemoteParameters` (RavenDB 7.2): the server uploads
    /// the attachment to the remote storage destination at the given time. The database
    /// needs a remote-attachments configuration with that destination.
    pub fn remote_parameters(mut self, parameters: RemoteAttachmentParameters) -> Self {
        self.remote_parameters = Some(parameters);
        self
    }
}

impl<'a> IntoFuture for StoreAttachment<'a> {
    type Output = Result<()>;
    type IntoFuture = BoxFuture<'a, Result<()>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let inner = self.operation.inner.clone();
            inner
                .store_attachment(
                    self.id,
                    &self.name,
                    self.content,
                    self.content_type.as_deref(),
                    self.remote_parameters.as_ref(),
                )
                .await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[derive(Debug, Default, PartialEq)]
    struct HeartRate {
        bpm: f64,
    }

    impl TimeSeriesValues for HeartRate {
        fn value_names() -> &'static [&'static str] {
            &["Bpm"]
        }

        fn to_values(&self) -> Vec<f64> {
            vec![self.bpm]
        }

        fn from_values(values: &[f64]) -> Self {
            Self {
                bpm: values.first().copied().unwrap_or(f64::NAN),
            }
        }
    }

    fn text(writer: &CommandWriter) -> &str {
        std::str::from_utf8(&writer.buffer).unwrap()
    }

    #[test]
    fn puts_are_written_like_csharp() {
        let mut writer = CommandWriter::new();
        writer.write_put("users/1", br#"{"Name":"John"}"#).unwrap();
        writer.write_put(r#"users/"2"#, br#"{}"#).unwrap();
        assert_eq!(
            text(&writer),
            r#"{"Id":"users/1","Type":"PUT","Document":{"Name":"John"}},{"Id":"users/\"2","Type":"PUT","Document":{}}"#
        );
    }

    #[test]
    fn increments_of_one_document_share_a_command() {
        let mut writer = CommandWriter::new();
        writer.write_put("users/1", b"{}").unwrap();
        writer
            .write_counter_increment("users/1", "likes", 100)
            .unwrap();
        writer
            .write_counter_increment("USERS/1", "downloads", -5)
            .unwrap();
        writer
            .write_counter_increment("users/2", "votes", 1000)
            .unwrap();
        writer.write_put("users/3", b"{}").unwrap();
        assert_eq!(
            text(&writer),
            concat!(
                r#"{"Id":"users/1","Type":"PUT","Document":{}},"#,
                r#"{"Id":"users/1","Type":"Counters","Counters":{"DocumentId":"users/1","Operations":["#,
                r#"{"Type":"Increment","CounterName":"likes","Delta":100},"#,
                r#"{"Type":"Increment","CounterName":"downloads","Delta":-5}]}},"#,
                r#"{"Id":"users/2","Type":"Counters","Counters":{"DocumentId":"users/2","Operations":["#,
                r#"{"Type":"Increment","CounterName":"votes","Delta":1000}]}},"#,
                r#"{"Id":"users/3","Type":"PUT","Document":{}}"#,
            )
        );
    }

    #[test]
    fn a_counters_command_holds_at_most_1024_increments() {
        let mut writer = CommandWriter::new();
        for i in 0..1025 {
            writer
                .write_counter_increment("users/1", &i.to_string(), 1)
                .unwrap();
        }
        writer.end_previous_command_if_needed().unwrap();
        let text = text(&writer);
        assert_eq!(text.matches(r#""Type":"Counters""#).count(), 2);
        assert!(text.contains(
            r#"{"Type":"Increment","CounterName":"1023","Delta":1}]}},{"Id":"users/1","Type":"Counters","Counters":{"DocumentId":"users/1","Operations":[{"Type":"Increment","CounterName":"1024","Delta":1}]}}"#
        ));
        assert!(text.ends_with("]}}"));
    }

    #[test]
    fn time_series_appends_are_written_like_csharp() {
        let mut writer = CommandWriter::new();
        writer.write_put("users/1", b"{}").unwrap();
        writer
            .write_counter_increment("users/1", "likes", 1)
            .unwrap();
        writer.start_time_series().unwrap();
        assert!(matches!(
            writer.write_counter_increment("users/1", "likes", 1),
            Err(Error::BulkInsertInvalidOperation { .. })
        ));
        let mut series = TimeSeriesState {
            id: "users/1".to_owned(),
            name: "Heartrate".to_owned(),
            first: true,
            in_batch: 0,
        };
        let base = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        writer.write_time_series_append(&mut series, 2, &base, &[59.0], Some("watches/fitbit"));
        writer.write_time_series_append(&mut series, 2, &base, &[1.5, 0.1], None);
        writer.write_time_series_append(&mut series, 2, &base, &[60.0], None);
        writer.end_time_series(&series);
        writer.write_put("users/2", b"{}").unwrap();
        assert_eq!(
            text(&writer),
            concat!(
                r#"{"Id":"users/1","Type":"PUT","Document":{}},"#,
                r#"{"Id":"users/1","Type":"Counters","Counters":{"DocumentId":"users/1","Operations":["#,
                r#"{"Type":"Increment","CounterName":"likes","Delta":1}]}},"#,
                r#"{"Id":"users/1","Type":"TimeSeriesBulkInsert","TimeSeries":{"Name":"Heartrate","Appends":["#,
                r#"[639028224000000000,1,59,"watches/fitbit"],[639028224000000000,2,1.5,0.1]]}},"#,
                r#"{"Id":"users/1","Type":"TimeSeriesBulkInsert","TimeSeries":{"Name":"Heartrate","Appends":["#,
                r#"[639028224000000000,1,60]]}},"#,
                r#"{"Id":"users/2","Type":"PUT","Document":{}}"#,
            )
        );
    }

    #[test]
    fn an_unused_time_series_writer_writes_nothing() {
        let mut writer = CommandWriter::new();
        writer.start_time_series().unwrap();
        let series = TimeSeriesState {
            id: "users/1".to_owned(),
            name: "Heartrate".to_owned(),
            first: true,
            in_batch: 0,
        };
        writer.end_time_series(&series);
        assert_eq!(text(&writer), "");
        assert_eq!(writer.in_progress, InProgress::None);
    }

    #[test]
    fn attachments_are_written_like_csharp() {
        let mut writer = CommandWriter::new();
        writer
            .write_attachment_header("users/1", "photo.png", Some("image/png"), 3, None)
            .unwrap();
        writer.buffer.extend_from_slice(&[1, 2, 3]);
        // C# leaves `_first` set after an attachment, so no comma follows.
        writer
            .write_attachment_header("users/1", "notes.txt", None, 0, None)
            .unwrap();
        writer.write_put("users/2", b"{}").unwrap();
        let mut expected =
            br#"{"Id":"users/1","Type":"AttachmentPUT","Name":"photo.png","ContentType":"image/png","ContentLength":3}"#
                .to_vec();
        expected.extend_from_slice(&[1, 2, 3]);
        expected.extend_from_slice(
            br#"{"Id":"users/1","Type":"AttachmentPUT","Name":"notes.txt","ContentLength":0}{"Id":"users/2","Type":"PUT","Document":{}}"#,
        );
        assert_eq!(writer.buffer, expected);
    }

    #[test]
    fn remote_parameters_follow_the_content_length() {
        let mut writer = CommandWriter::new();
        let at = Utc.with_ymd_and_hms(2026, 12, 11, 10, 0, 0).unwrap();
        let remote = RemoteAttachmentParameters::new("S3-Test", at).unwrap();
        writer
            .write_attachment_header("users/1", "scan.pdf", None, 4, Some(&remote))
            .unwrap();
        let text = text(&writer);
        assert!(
            text.starts_with(
                r#"{"Id":"users/1","Type":"AttachmentPUT","Name":"scan.pdf","ContentLength":4,"RemoteParameters":{"#
            ),
            "{text}"
        );
        let remote_json: Value = serde_json::from_str(
            &text[text.find(r#""RemoteParameters":"#).unwrap() + 19..text.len() - 1],
        )
        .unwrap();
        assert_eq!(remote_json, serde_json::to_value(&remote).unwrap());
        assert_eq!(remote_json["Identifier"], "S3-Test");
    }

    #[test]
    fn heartbeats_end_a_counters_command() {
        let mut writer = CommandWriter::new();
        writer
            .write_counter_increment("users/1", "likes", 1)
            .unwrap();
        writer.end_previous_command_if_needed().unwrap();
        writer.write_heartbeat();
        assert!(text(&writer).ends_with(r#"]}},{"Type":"HeartBeat"}"#));
        assert_eq!(writer.in_progress, InProgress::None);
    }

    #[test]
    fn ids_are_checked_like_csharp() {
        assert!(matches!(
            verify_valid_id(""),
            Err(Error::BulkInsertInvalidOperation { message }) if message == "Document id must have a non empty value"
        ));
        assert!(matches!(
            verify_valid_id("foobars|"),
            Err(Error::NotSupported { message }) if message == "Document ids cannot end with '|', but was called with foobars|"
        ));
        verify_valid_id("users/").unwrap();
        assert!(require_document_id("").is_err());
    }

    #[test]
    fn time_series_names_are_checked() {
        validate_time_series_name("Heartrate").unwrap();
        validate_time_series_name("INC:Heartrate@By1Hour").unwrap();
        assert!(validate_time_series_name("").is_err());
        assert!(validate_time_series_name("inc:Heartrate").is_err());
    }

    #[tokio::test]
    async fn typed_time_series_writers_default_their_name() {
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .unwrap();
        let mut operation = store.bulk_insert().unwrap();
        {
            // C#'s `TimeSeriesOperations.GetTimeSeriesName<TValues>`: the collection name.
            let series = operation
                .typed_time_series_for::<HeartRate>("users/1", None)
                .unwrap();
            let debug = format!("{series:?}");
            assert!(debug.contains("\"HeartRates\""), "{debug}");
            assert!(debug.contains("users/1"), "{debug}");
        }
        {
            let series = operation
                .typed_time_series_for::<HeartRate>("users/1", Some("Pulse"))
                .unwrap();
            assert!(format!("{series:?}").contains("\"Pulse\""));
        }
        let error = operation
            .typed_time_series_for::<HeartRate>("", None)
            .unwrap_err();
        assert!(matches!(error, Error::InvalidArgument { .. }), "{error:?}");
        for name in ["", "INC:Pulse"] {
            let error = operation
                .typed_time_series_for::<HeartRate>("users/1", Some(name))
                .unwrap_err();
            assert!(matches!(error, Error::InvalidArgument { .. }), "{error:?}");
        }
        // A writer that was refused leaves no time series command open.
        drop(operation.counters_for("users/1").unwrap());
        // Nothing was written, so finishing sends nothing.
        operation.finish().await.unwrap();
        store.close().await;
    }

    #[test]
    fn heartbeats_need_a_recent_server() {
        assert!(check_server_version(Some("6.2.24")));
        assert!(check_server_version(Some("7.2.11")));
        assert!(check_server_version(Some("6.0.2")));
        assert!(!check_server_version(Some("6.0.1")));
        assert!(!check_server_version(Some("6.0")));
        assert!(check_server_version(Some("5.4.110")));
        assert!(!check_server_version(Some("5.4.109")));
        assert!(!check_server_version(Some("5.3.200")));
        assert!(!check_server_version(Some("6.2.24-custom")));
        assert!(!check_server_version(Some("6")));
        assert!(!check_server_version(None));
    }

    #[test]
    fn public_futures_are_send() {
        fn assert_send<T: Send>(_: &T) {}
        #[derive(serde::Serialize, serde::Deserialize, crate::Document)]
        struct User {
            #[serde(default)]
            id: Option<String>,
        }
        #[allow(unreachable_code, unused_variables, clippy::diverging_sub_expression)]
        fn check(mut operation: BulkInsertOperation) {
            let user = User { id: None };
            assert_send(&operation.store(&user));
            assert_send(&operation.abort());
            let mut counters = operation.counters_for("users/1").unwrap();
            assert_send(&counters.increment("likes", 1));
            drop(counters);
            let mut series = operation.time_series_for("users/1", "Heartrate").unwrap();
            assert_send(&series.append(Utc::now(), 1.0));
            drop(series);
            let mut typed = operation
                .typed_time_series_for::<HeartRate>("users/1", None)
                .unwrap();
            let value = HeartRate { bpm: 1.0 };
            assert_send(&typed.append(Utc::now(), &value));
            assert_send(&typed.append_with_tag(Utc::now(), &value, "tag"));
            let entry = TypedTimeSeriesEntry::new(Utc::now(), HeartRate { bpm: 1.0 });
            assert_send(&typed.append_entry(&entry));
            drop(typed);
            let mut attachments = operation.attachments_for("users/1").unwrap();
            assert_send(&attachments.store("a", vec![1u8]).into_future());
            drop(attachments);
            assert_send(&operation.finish());
        }
        let _ = check;
    }
}
