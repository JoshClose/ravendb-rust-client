//! Port of `Raven.Client/Documents/Smuggler/DatabaseSmuggler.cs`: exporting a database to a
//! `.ravendbdump` file, a writer or another database, and importing one.
//!
//! As in C#, each call reserves an operation id (`GetNextOperationIdCommand`), starts the
//! HTTP request in the background and returns once the transfer is under way: an export
//! when the server starts sending the dump, an import once the dump has been uploaded. The
//! returned [`SmugglerOperation`] follows the server operation, and its
//! `wait_for_completion` also waits for the transfer (C#'s `afterOperationCompleted` task):
//! the export written to its destination, or the import request finished.

use super::backup_utils;
use super::{DatabaseItemType, DatabaseSmugglerExportOptions, DatabaseSmugglerImportOptions};
use crate::DocumentStore;
use crate::constants;
use crate::documents::commands::GetNextOperationIdCommand;
use crate::documents::operations::{OperationHandle, OperationProgress, OperationResult};
use crate::exceptions::{Error, Result};
use crate::http::request_executor::compress;
use crate::http::{
    RavenCommand, RavenRequest, RavenResponse, RequestBody, RequestExecutor, ResponseType,
    ServerNode, StreamBody, reader_stream,
};
use bytes::Bytes;
use futures_util::stream::{self, BoxStream};
use futures_util::{Stream, StreamExt};
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// Port of `DatabaseSmuggler`: exports and imports a database's data (`.ravendbdump` files,
/// the format of the Studio's export and of full and incremental backups).
///
/// Get one from [`DocumentStore::smuggler`] for the store's default database, and use
/// [`for_database`](Self::for_database) for another:
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::smuggler::{
///     DatabaseSmugglerExportOptions, DatabaseSmugglerImportOptions,
/// };
///
/// let export = store
///     .smuggler()
///     .export(&DatabaseSmugglerExportOptions::new(), "northwind.ravendbdump")
///     .await?;
/// export.wait_for_completion().await?;
///
/// let import = store
///     .smuggler()
///     .for_database("NorthwindCopy")
///     .import(&DatabaseSmugglerImportOptions::new(), "northwind.ravendbdump")
///     .await?;
/// import.wait_for_completion().await?;
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct DatabaseSmuggler {
    store: DocumentStore,
    database: Option<String>,
}

impl DocumentStore {
    /// Port of `Smuggler`: exports and imports the store's default database (see
    /// [`DatabaseSmuggler::for_database`] for others).
    pub fn smuggler(&self) -> DatabaseSmuggler {
        DatabaseSmuggler::new(self, None)
    }
}

impl DatabaseSmuggler {
    /// Port of `DatabaseSmuggler(store, databaseName)`: a smuggler for `database`, or the
    /// store's default database when `None`.
    pub fn new(store: &DocumentStore, database: Option<&str>) -> Self {
        Self {
            store: store.clone(),
            database: database.or_else(|| store.database()).map(str::to_owned),
        }
    }

    /// The database this smuggler exports from and imports into.
    pub fn database(&self) -> Option<&str> {
        self.database.as_deref()
    }

    /// Port of `ForDatabase`: a smuggler for another database of the same store (this one,
    /// if the name is the same, ignoring case).
    pub fn for_database(&self, database: &str) -> DatabaseSmuggler {
        if self
            .database
            .as_deref()
            .is_some_and(|current| current.eq_ignore_ascii_case(database))
        {
            return self.clone();
        }
        Self {
            store: self.store.clone(),
            database: Some(database.to_owned()),
        }
    }

    fn request_executor(&self) -> Result<Arc<RequestExecutor>> {
        let Some(database) = self.database.as_deref() else {
            return Err(Error::invalid_operation(
                "Cannot use Smuggler without a database defined, did you forget to call ForDatabase?",
            ));
        };
        self.store.request_executor(Some(database))
    }

    /// Port of `ExportAsync(options, toFile)`: exports to the file `to_file`, creating its
    /// directory if needed and replacing the file if it exists.
    ///
    /// Returns once the server starts sending the export; the operation's
    /// [`wait_for_completion`](SmugglerOperation::wait_for_completion) returns once the
    /// export is complete and written. A file that can't be written fails the operation.
    pub async fn export(
        &self,
        options: &DatabaseSmugglerExportOptions,
        to_file: impl AsRef<Path>,
    ) -> Result<SmugglerOperation> {
        self.export_to_sink(options, ExportSink::File(to_file.as_ref().to_path_buf()))
            .await
    }

    /// Port of `ExportAsync(options, toStream)`: exports to `writer`, which is flushed (not
    /// shut down) and dropped once the export is written.
    ///
    /// Returns once the server starts sending the export, which is written to `writer` in
    /// the background; the operation's
    /// [`wait_for_completion`](SmugglerOperation::wait_for_completion) returns once it is
    /// all written. To export into memory, pass one end of [`tokio::io::duplex`] and read the
    /// other end while waiting (it ends when the export is written).
    pub async fn export_to_writer<W>(
        &self,
        options: &DatabaseSmugglerExportOptions,
        writer: W,
    ) -> Result<SmugglerOperation>
    where
        W: AsyncWrite + Send + Unpin + 'static,
    {
        self.export_to_sink(options, ExportSink::Writer(Box::new(writer)))
            .await
    }

    /// Port of `ExportAsync(options, toDatabase)`: streams the export straight into another
    /// database (of this store or another one), without a file in between.
    ///
    /// The import uses [`DatabaseSmugglerImportOptions`] made from `options` (C#'s
    /// `new DatabaseSmugglerImportOptions(options)`). Returns the **import** operation, once
    /// the whole export has been uploaded to `to_database`.
    pub async fn export_to_database(
        &self,
        options: &DatabaseSmugglerExportOptions,
        to_database: &DatabaseSmuggler,
    ) -> Result<SmugglerOperation> {
        let (operation_tx, operation_rx) = oneshot::channel();
        let sink = ExportSink::Database {
            target: to_database.clone(),
            options: DatabaseSmugglerImportOptions::from(options),
            operation: operation_tx,
        };
        let started = self.start_export(options, sink).await?;
        match operation_rx.await {
            Ok(operation) => operation,
            // The export ended before it reached the import: report why.
            Err(_) => {
                join(started.task).await?;
                Err(Error::invalid_operation(
                    "The export ended without sending data to import.",
                ))
            }
        }
    }

    async fn export_to_sink(
        &self,
        options: &DatabaseSmugglerExportOptions,
        sink: ExportSink,
    ) -> Result<SmugglerOperation> {
        let StartedExport {
            executor,
            operation_id,
            node_tag,
            mut task,
            started,
        } = self.start_export(options, sink).await?;
        let transfer = match started.await {
            Ok(()) => Transfer::running(task),
            // The request ended before the server sent the export: report its error.
            Err(_) => {
                join(&mut task).await?;
                Transfer::finished()
            }
        };
        Ok(SmugglerOperation {
            operation: OperationHandle::new(executor, operation_id, node_tag),
            transfer: Arc::new(transfer),
        })
    }

    /// Port of the private `ExportAsync`: reserves an operation id and starts the export
    /// request in the background.
    async fn start_export(
        &self,
        options: &DatabaseSmugglerExportOptions,
        sink: ExportSink,
    ) -> Result<StartedExport> {
        let executor = self.request_executor()?;
        let body = RequestBody::json(options)?;
        let (operation_id, node_tag) = next_operation_id(&executor).await?;
        let (started_tx, started_rx) = oneshot::channel();
        let mut command = ExportCommand {
            body,
            operation_id,
            node_tag: node_tag.clone(),
            sink: Some(sink),
            started: Some(started_tx),
        };
        let task_executor = Arc::clone(&executor);
        let task = tokio::spawn(async move { task_executor.execute(&mut command, None).await });
        Ok(StartedExport {
            executor,
            operation_id,
            node_tag,
            task,
            started: started_rx,
        })
    }

    /// Port of `ImportAsync(options, fromFile)`: imports the dump in the file `from_file`.
    ///
    /// Returns once the file has been uploaded; the operation's
    /// [`wait_for_completion`](SmugglerOperation::wait_for_completion) returns once the
    /// server has imported it.
    pub async fn import(
        &self,
        options: &DatabaseSmugglerImportOptions,
        from_file: impl AsRef<Path>,
    ) -> Result<SmugglerOperation> {
        let path = from_file.as_ref();
        let file = tokio::fs::File::open(path).await.map_err(|e| {
            Error::invalid_operation(format!(
                "Could not open the file '{}' to import: {e}",
                path.display()
            ))
        })?;
        self.import_from_stream(options, reader_stream(file)).await
    }

    /// Port of `ImportAsync(options, stream)`: imports the dump read from `reader`, without
    /// buffering it. The reader is read to its end and dropped.
    ///
    /// Returns once the dump has been uploaded; the operation's
    /// [`wait_for_completion`](SmugglerOperation::wait_for_completion) returns once the
    /// server has imported it.
    pub async fn import_from_reader<R>(
        &self,
        options: &DatabaseSmugglerImportOptions,
        reader: R,
    ) -> Result<SmugglerOperation>
    where
        R: AsyncRead + Send + 'static,
    {
        self.import_from_stream(options, reader_stream(reader))
            .await
    }

    /// Like [`import_from_reader`](Self::import_from_reader), for a dump read from a stream
    /// of chunks.
    pub async fn import_from_stream<S>(
        &self,
        options: &DatabaseSmugglerImportOptions,
        dump: S,
    ) -> Result<SmugglerOperation>
    where
        S: Stream<Item = io::Result<Bytes>> + Send + 'static,
    {
        let executor = self.request_executor()?;
        let options_json = serde_json::to_vec(options)
            .map_err(|e| Error::serialization("the smuggler import options", e))?;
        // C#'s BlittableJsonContent compresses the options part as the conventions say.
        let encoding = executor.compression_encoding();
        let options_part = match encoding {
            Some(encoding) => compress(encoding, &options_json)?,
            None => Bytes::from(options_json),
        };
        let (operation_id, node_tag) = next_operation_id(&executor).await?;
        let boundary = uuid::Uuid::new_v4().to_string();
        let (uploaded_tx, uploaded_rx) = oneshot::channel();
        let body = import_body(&boundary, encoding, options_part, dump.boxed(), uploaded_tx);
        let mut command = ImportCommand {
            body: RequestBody::Stream(StreamBody::new(body)),
            boundary,
            operation_id,
            node_tag: node_tag.clone(),
        };
        let task_executor = Arc::clone(&executor);
        let mut task = tokio::spawn(async move { task_executor.execute(&mut command, None).await });
        let transfer = match uploaded_rx.await {
            Ok(()) => Transfer::running(task),
            // The request ended before the dump was uploaded: report its error.
            Err(_) => {
                join(&mut task).await?;
                Transfer::finished()
            }
        };
        Ok(SmugglerOperation {
            operation: OperationHandle::new(executor, operation_id, node_tag),
            transfer: Arc::new(transfer),
        })
    }

    /// Port of `ImportIncrementalAsync`: imports the backup files of `from_directory` (a
    /// periodic backup's folder: a full backup and its incremental backups) in order,
    /// waiting for each import to complete.
    ///
    /// Every file but the last also imports tombstones and compare-exchange tombstones and
    /// skips indexes and subscriptions, which come from the last file only.
    pub async fn import_incremental(
        &self,
        options: &DatabaseSmugglerImportOptions,
        from_directory: impl AsRef<Path>,
    ) -> Result<()> {
        let directory = from_directory.as_ref();
        let read_error = |e: io::Error| {
            Error::invalid_operation(format!(
                "Could not read the directory '{}': {e}",
                directory.display()
            ))
        };
        let mut files = Vec::new();
        let mut last_write = HashMap::new();
        let mut entries = tokio::fs::read_dir(directory).await.map_err(read_error)?;
        while let Some(entry) = entries.next_entry().await.map_err(read_error)? {
            let path = entry.path();
            let Ok(metadata) = entry.metadata().await else {
                continue;
            };
            if metadata.is_file() && backup_utils::is_backup_file(&path) {
                last_write.insert(path.clone(), metadata.modified().ok());
                files.push(path);
            }
        }
        files.sort_by(|a, b| {
            backup_utils::compare_backups(a, b, &|path| last_write.get(path).copied().flatten())
        });
        let Some((last, rest)) = files.split_last() else {
            return Ok(());
        };
        let mut options = options.clone();
        let old_operate_on_types = configure_options_for_incremental_import(&mut options);
        for file in rest {
            self.import(&options, file)
                .await?
                .wait_for_completion()
                .await?;
        }
        options.operate_on_types = old_operate_on_types;
        self.import(&options, last)
            .await?
            .wait_for_completion()
            .await?;
        Ok(())
    }
}

/// Port of `ConfigureOptionsForIncrementalImport`: adds tombstones and compare-exchange
/// tombstones, then removes indexes and subscriptions (imported from the last file only).
/// Returns the types with the tombstones added, for the last file.
pub(crate) fn configure_options_for_incremental_import(
    options: &mut DatabaseSmugglerImportOptions,
) -> DatabaseItemType {
    options.operate_on_types |= DatabaseItemType::TOMBSTONES;
    options.operate_on_types |= DatabaseItemType::COMPARE_EXCHANGE_TOMBSTONES;
    let old = options.operate_on_types.clone();
    options.operate_on_types -= DatabaseItemType::INDEXES;
    options.operate_on_types -= DatabaseItemType::SUBSCRIPTIONS;
    old
}

/// Reserves an operation id: the id and the node that reserved it, where the request must
/// run.
async fn next_operation_id(executor: &RequestExecutor) -> Result<(i64, Option<String>)> {
    let mut command = GetNextOperationIdCommand::new();
    executor.execute(&mut command, None).await?;
    let node_tag = command.node_tag().map(str::to_owned);
    Ok((command.into_result(), node_tag))
}

/// The outcome of a background request.
async fn join(
    task: impl Future<Output = std::result::Result<Result<()>, tokio::task::JoinError>>,
) -> Result<()> {
    match task.await {
        Ok(result) => result,
        Err(error) => Err(Error::invalid_operation(format!(
            "The smuggler's request stopped unexpectedly: {error}"
        ))),
    }
}

struct StartedExport {
    executor: Arc<RequestExecutor>,
    operation_id: i64,
    node_tag: Option<String>,
    task: JoinHandle<Result<()>>,
    /// Signaled when the server starts sending the export; dropped if it never does.
    started: oneshot::Receiver<()>,
}

/// An export or import started by a [`DatabaseSmuggler`] (C#'s `Operation` with its
/// `afterOperationCompleted` task): the server operation, plus the transfer of the dump
/// that runs in the background.
///
/// Clones share the operation. Dropping it doesn't stop the transfer: an export is still
/// written to its destination.
#[derive(Clone)]
pub struct SmugglerOperation {
    operation: OperationHandle,
    transfer: Arc<Transfer>,
}

impl fmt::Debug for SmugglerOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmugglerOperation")
            .field("id", &self.operation.id())
            .field("node_tag", &self.operation.node_tag())
            .finish_non_exhaustive()
    }
}

impl SmugglerOperation {
    /// Port of `Id`: the server operation's id.
    pub fn id(&self) -> i64 {
        self.operation.id()
    }

    /// Port of `NodeTag`: the node running the operation.
    pub fn node_tag(&self) -> Option<&str> {
        self.operation.node_tag()
    }

    /// The server operation alone, without the transfer.
    pub fn operation(&self) -> &OperationHandle {
        &self.operation
    }

    /// Port of `OnProgressChanged`: called with the progress (usually
    /// [`OperationProgress::Smuggler`]) each time the state is read while the operation
    /// runs.
    #[must_use]
    pub fn on_progress(
        mut self,
        handler: impl Fn(&OperationProgress) + Send + Sync + 'static,
    ) -> Self {
        self.operation = self.operation.on_progress(handler);
        self
    }

    /// Port of `WaitForCompletionAsync()`: waits until the operation completes and the
    /// transfer is done, and returns the operation's result (a
    /// [`SmugglerResult`](super::SmugglerResult); see
    /// [`OperationResult::as_smuggler`]).
    ///
    /// A failed transfer (an export file that can't be written, an import request the server
    /// rejected) is returned as soon as it fails, and wins over the error of the operation
    /// it made fail, as in C#. Once returned, a transfer error is reported again to later
    /// calls as [`Error::InvalidOperation`] with the same message.
    pub async fn wait_for_completion(&self) -> Result<Option<OperationResult>> {
        let operation = self.operation.wait_for_completion();
        tokio::pin!(operation);
        let outcome = tokio::select! {
            outcome = &mut operation => outcome,
            transfer = self.transfer.wait() => {
                transfer?;
                operation.await
            }
        };
        match outcome {
            Ok(result) => {
                self.transfer.wait().await?;
                Ok(result)
            }
            Err(error) => {
                self.transfer.wait().await?;
                Err(error)
            }
        }
    }

    /// Port of `WaitForCompletionAsync(TimeSpan? timeout)`: like
    /// [`wait_for_completion`](Self::wait_for_completion), failing with [`Error::Timeout`]
    /// if the operation and its transfer haven't completed after `timeout`. They keep
    /// running.
    pub async fn wait_for_completion_with_timeout(
        &self,
        timeout: Duration,
    ) -> Result<Option<OperationResult>> {
        match tokio::time::timeout(timeout, self.wait_for_completion()).await {
            Ok(result) => result,
            Err(_) => Err(Error::Timeout {
                message: self.operation.add_timeout_reason(format!(
                    "Did not get a reply for operation '{}'.",
                    self.id()
                )),
            }),
        }
    }

    /// Port of `KillAsync`: cancels the operation on the server.
    pub async fn kill(&self) -> Result<()> {
        self.operation.kill().await
    }
}

/// The background request of an export or import.
struct Transfer {
    state: tokio::sync::Mutex<TransferState>,
}

enum TransferState {
    Running(JoinHandle<Result<()>>),
    /// The outcome once it was read: `None` for success, else the error's message.
    Done(Option<String>),
}

impl Transfer {
    fn running(task: JoinHandle<Result<()>>) -> Self {
        Self {
            state: tokio::sync::Mutex::new(TransferState::Running(task)),
        }
    }

    fn finished() -> Self {
        Self {
            state: tokio::sync::Mutex::new(TransferState::Done(None)),
        }
    }

    /// Waits for the request. Cancel safe: the request keeps running and can be waited for
    /// again.
    async fn wait(&self) -> Result<()> {
        let mut state = self.state.lock().await;
        let outcome = match &mut *state {
            TransferState::Done(None) => return Ok(()),
            TransferState::Done(Some(message)) => {
                return Err(Error::invalid_operation(message.clone()));
            }
            TransferState::Running(task) => join(task).await,
        };
        *state = TransferState::Done(outcome.as_ref().err().map(ToString::to_string));
        outcome
    }
}

/// Where an export goes.
enum ExportSink {
    File(PathBuf),
    Writer(Box<dyn AsyncWrite + Send + Unpin>),
    Database {
        target: DatabaseSmuggler,
        options: DatabaseSmugglerImportOptions,
        operation: oneshot::Sender<Result<SmugglerOperation>>,
    },
}

impl ExportSink {
    /// Port of the `handleStreamResponse` callbacks of the `ExportAsync` overloads.
    async fn receive(self, response: RavenResponse) -> Result<()> {
        match self {
            ExportSink::File(path) => {
                let io_error = |e: io::Error| {
                    Error::invalid_operation(format!(
                        "Cannot export to selected path {}, please ensure you selected proper filename. {e}",
                        path.display()
                    ))
                };
                if let Some(directory) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                    tokio::fs::create_dir_all(directory)
                        .await
                        .map_err(io_error)?;
                }
                let mut file = tokio::fs::File::create(&path).await.map_err(io_error)?;
                copy_body(response, &mut file, io_error).await
            }
            ExportSink::Writer(mut writer) => {
                copy_body(response, &mut writer, |e| {
                    Error::invalid_operation(format!("Could not export to provided stream. {e}"))
                })
                .await
            }
            ExportSink::Database {
                target,
                options,
                operation,
            } => {
                let dump = response
                    .into_stream()
                    .map(|chunk| chunk.map_err(io::Error::other));
                let result = target.import_from_stream(&options, dump).await;
                let outcome = match &result {
                    Ok(_) => Ok(()),
                    Err(error) => Err(Error::invalid_operation(error.to_string())),
                };
                // The caller may have stopped waiting.
                let _ = operation.send(result);
                outcome
            }
        }
    }
}

/// Copies the response body to `writer` and flushes it.
async fn copy_body<W>(
    response: RavenResponse,
    writer: &mut W,
    io_error: impl Fn(io::Error) -> Error,
) -> Result<()>
where
    W: AsyncWrite + Unpin + ?Sized,
{
    let mut body = std::pin::pin!(response.into_stream());
    while let Some(chunk) = body.next().await {
        writer.write_all(&chunk?).await.map_err(&io_error)?;
    }
    writer.flush().await.map_err(&io_error)
}

/// Port of `DatabaseSmuggler.ExportCommand`: `POST /databases/{db}/smuggler/export` with the
/// options, on the node that reserved the operation id; the response is the dump.
struct ExportCommand {
    body: RequestBody,
    operation_id: i64,
    node_tag: Option<String>,
    sink: Option<ExportSink>,
    started: Option<oneshot::Sender<()>>,
}

impl RavenCommand for ExportCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Raw
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(export_request(node, self.operation_id).with_body(self.body.clone()))
    }

    fn set_response_raw(
        &mut self,
        response: Option<RavenResponse>,
    ) -> impl Future<Output = Result<()>> + Send {
        if let Some(started) = self.started.take() {
            let _ = started.send(());
        }
        let sink = self.sink.take();
        async move {
            let Some(response) = response else {
                return Err(Error::invalid_response());
            };
            match sink {
                Some(sink) => sink.receive(response).await,
                None => Err(Error::invalid_operation(
                    "The export was already received and cannot be received again.",
                )),
            }
        }
    }

    fn into_result(self) {}

    fn selected_node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }
}

fn export_request(node: &ServerNode, operation_id: i64) -> RavenRequest {
    RavenRequest::post(format!(
        "{}/databases/{}/smuggler/export?operationId={operation_id}",
        node.url, node.database
    ))
}

/// Port of `DatabaseSmuggler.ImportCommand`: `POST /databases/{db}/smuggler/import` with a
/// `multipart/form-data` body (the options, then the dump as a file), on the node that
/// reserved the operation id.
struct ImportCommand {
    body: RequestBody,
    boundary: String,
    operation_id: i64,
    node_tag: Option<String>,
}

impl RavenCommand for ImportCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        if let RequestBody::Stream(body) = &self.body
            && body.is_consumed()
        {
            return Err(Error::invalid_operation(
                "The dump to import was already sent, so it cannot be sent again (for example to another node after a failure).",
            ));
        }
        let mut request = RavenRequest::post(format!(
            "{}/databases/{}/smuggler/import?operationId={}",
            node.url, node.database, self.operation_id
        ))
        .with_body(self.body.clone());
        request.add_header(
            "Content-Type",
            &format!("multipart/form-data; boundary=\"{}\"", self.boundary),
        )?;
        Ok(request)
    }

    fn into_result(self) {}

    fn selected_node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }
}

/// The body .NET's `MultipartFormDataContent` writes for C#'s import form: the options
/// (`BlittableJsonContent`, with its `Content-Encoding` when compressed) named
/// `importOptions`, then the dump (`StreamContent`) as the file `name`. `uploaded` is
/// signaled once the dump has been read to its end (C#'s `StreamContentWithConfirmation`).
fn import_body(
    boundary: &str,
    encoding: Option<&str>,
    options: Bytes,
    dump: BoxStream<'static, io::Result<Bytes>>,
    uploaded: oneshot::Sender<()>,
) -> impl Stream<Item = io::Result<Bytes>> + Send + 'static {
    let mut options_headers = format!("--{boundary}\r\n");
    if let Some(encoding) = encoding {
        options_headers.push_str(&format!("Content-Encoding: {encoding}\r\n"));
    }
    options_headers.push_str(&format!(
        "Content-Disposition: form-data; name={}\r\n\r\n",
        constants::smuggler::IMPORT_OPTIONS
    ));
    let file_headers = format!(
        "\r\n--{boundary}\r\nContent-Disposition: form-data; name=file; filename=name; filename*=utf-8''name\r\n\r\n"
    );
    let footer = format!("\r\n--{boundary}--\r\n");
    stream::iter([
        Ok(Bytes::from(options_headers)),
        Ok(options),
        Ok(Bytes::from(file_headers)),
    ])
    .chain(ConfirmOnEnd {
        inner: dump,
        uploaded: Some(uploaded),
    })
    .chain(stream::once(async move { Ok(Bytes::from(footer)) }))
}

/// A stream that signals when its inner stream ends.
struct ConfirmOnEnd {
    inner: BoxStream<'static, io::Result<Bytes>>,
    uploaded: Option<oneshot::Sender<()>>,
}

impl Stream for ConfirmOnEnd {
    type Item = io::Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        match this.inner.poll_next_unpin(cx) {
            Poll::Ready(None) => {
                if let Some(uploaded) = this.uploaded.take() {
                    let _ = uploaded.send(());
                }
                Poll::Ready(None)
            }
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::conventions::DocumentConventions;

    fn node() -> ServerNode {
        ServerNode::new("http://127.0.0.1:8080", "db")
    }

    #[test]
    fn export_requests_post_the_options() {
        let options = DatabaseSmugglerExportOptions::new();
        let command = ExportCommand {
            body: RequestBody::json(&options).unwrap(),
            operation_id: 7,
            node_tag: Some("A".to_owned()),
            sink: None,
            started: None,
        };
        let request = command.create_request(&node()).unwrap();
        assert_eq!(request.method, http::Method::POST);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/smuggler/export?operationId=7"
        );
        let Some(RequestBody::Json(body)) = &request.body else {
            panic!("a JSON body");
        };
        assert_eq!(
            body.as_ref(),
            serde_json::to_vec(&options).unwrap().as_slice()
        );
        assert!(!command.is_read_request());
        assert_eq!(command.response_type(), ResponseType::Raw);
        assert_eq!(command.selected_node_tag(), Some("A"));
    }

    #[tokio::test]
    async fn import_requests_send_a_multipart_form() {
        let (uploaded_tx, mut uploaded_rx) = oneshot::channel();
        let dump = stream::iter([
            Ok(Bytes::from_static(b"first ")),
            Ok(Bytes::from_static(b"second")),
        ])
        .boxed();
        let body = import_body(
            "b0",
            None,
            Bytes::from_static(br#"{"IncludeExpired":true}"#),
            dump,
            uploaded_tx,
        );
        let command = ImportCommand {
            body: RequestBody::Stream(StreamBody::new(body)),
            boundary: "b0".to_owned(),
            operation_id: 3,
            node_tag: Some("A".to_owned()),
        };
        let request = command.create_request(&node()).unwrap();
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/smuggler/import?operationId=3"
        );
        assert_eq!(
            request.headers.get("Content-Type").unwrap(),
            "multipart/form-data; boundary=\"b0\""
        );
        assert_eq!(command.response_type(), ResponseType::Empty);
        let Some(RequestBody::Stream(stream)) = request.body else {
            panic!("a streamed body");
        };
        let mut chunks = stream.take().unwrap();
        let mut sent = Vec::new();
        while let Some(chunk) = chunks.next().await {
            sent.extend_from_slice(&chunk.unwrap());
        }
        assert!(uploaded_rx.try_recv().is_ok());
        assert_eq!(
            String::from_utf8(sent).unwrap(),
            concat!(
                "--b0\r\n",
                "Content-Disposition: form-data; name=importOptions\r\n\r\n",
                "{\"IncludeExpired\":true}\r\n",
                "--b0\r\n",
                "Content-Disposition: form-data; name=file; filename=name; filename*=utf-8''name\r\n\r\n",
                "first second\r\n",
                "--b0--\r\n"
            )
        );
        // The dump was sent: a retry can't send it again.
        assert!(matches!(
            command.create_request(&node()),
            Err(Error::InvalidOperation { .. })
        ));
    }

    #[tokio::test]
    async fn compressed_options_carry_their_encoding() {
        let (uploaded_tx, _uploaded_rx) = oneshot::channel();
        let body = import_body(
            "b1",
            Some("gzip"),
            Bytes::from_static(b"<gzip>"),
            stream::empty().boxed(),
            uploaded_tx,
        );
        let sent: Vec<Bytes> = body.map(|chunk| chunk.unwrap()).collect().await;
        let sent = String::from_utf8(sent.concat()).unwrap();
        assert!(sent.starts_with(
            "--b1\r\nContent-Encoding: gzip\r\nContent-Disposition: form-data; name=importOptions\r\n\r\n<gzip>\r\n"
        ));
    }

    #[test]
    fn incremental_imports_take_tombstones_and_leave_indexes_to_the_last_file() {
        let mut options = DatabaseSmugglerImportOptions::new();
        let old = configure_options_for_incremental_import(&mut options);
        assert!(old.contains(DatabaseItemType::TOMBSTONES));
        assert!(old.contains(DatabaseItemType::COMPARE_EXCHANGE_TOMBSTONES));
        assert!(old.contains(DatabaseItemType::INDEXES));
        assert!(
            options
                .operate_on_types
                .contains(DatabaseItemType::TOMBSTONES)
        );
        assert!(!options.operate_on_types.contains(DatabaseItemType::INDEXES));
        assert!(
            !options
                .operate_on_types
                .contains(DatabaseItemType::SUBSCRIPTIONS)
        );
    }

    #[test]
    fn smugglers_pick_their_database() {
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("Northwind")
            .initialize()
            .unwrap();
        let smuggler = store.smuggler();
        assert_eq!(smuggler.database(), Some("Northwind"));
        assert_eq!(
            smuggler.for_database("NORTHWIND").database(),
            Some("Northwind")
        );
        assert_eq!(smuggler.for_database("Other").database(), Some("Other"));
        assert_eq!(
            DatabaseSmuggler::new(&store, Some("Third")).database(),
            Some("Third")
        );

        let no_database = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .conventions(DocumentConventions::default())
            .initialize()
            .unwrap();
        assert!(matches!(
            no_database.smuggler().request_executor(),
            Err(Error::InvalidOperation { .. })
        ));
    }

    #[tokio::test]
    async fn transfers_report_their_outcome_once_and_then_by_message() {
        let failed = Transfer::running(tokio::spawn(async {
            Err(Error::invalid_argument("bad dump"))
        }));
        assert!(matches!(
            failed.wait().await,
            Err(Error::InvalidArgument { .. })
        ));
        match failed.wait().await {
            Err(Error::InvalidOperation { message }) => assert_eq!(message, "bad dump"),
            other => panic!("{other:?}"),
        }
        assert!(Transfer::finished().wait().await.is_ok());
        let ok = Transfer::running(tokio::spawn(async { Ok(()) }));
        assert!(ok.wait().await.is_ok());
        assert!(ok.wait().await.is_ok());
    }

    #[test]
    fn public_futures_are_send() {
        fn assert_send<T: Send>(_: &T) {}
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .unwrap();
        let smuggler = store.smuggler();
        let export_options = DatabaseSmugglerExportOptions::new();
        let import_options = DatabaseSmugglerImportOptions::new();
        assert_send(&smuggler.export(&export_options, "x"));
        assert_send(&smuggler.export_to_writer(&export_options, Vec::<u8>::new()));
        assert_send(&smuggler.export_to_database(&export_options, &smuggler));
        assert_send(&smuggler.import(&import_options, "x"));
        assert_send(&smuggler.import_from_reader(&import_options, &b""[..]));
        assert_send(&smuggler.import_incremental(&import_options, "x"));
        let operation = SmugglerOperation {
            operation: OperationHandle::new(store.request_executor(None).unwrap(), 1, None),
            transfer: Arc::new(Transfer::finished()),
        };
        assert_send(&operation.wait_for_completion());
        assert_send(&operation.wait_for_completion_with_timeout(Duration::from_secs(1)));
        assert_send(&operation.kill());
        fn assert_sync<T: Sync>(_: &T) {}
        assert_sync(&operation);
        assert!(format!("{operation:?}").contains("id: 1"));
    }
}
