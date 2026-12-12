//! Port of `Raven.Client.Documents.Operations.TransactionsRecording`: recording the write
//! transactions of a database to a file on the server, and replaying a recording.
//!
//! | C# | Rust |
//! |---|---|
//! | `StartTransactionsRecordingOperation` (`Parameters`) | [`StartTransactionsRecordingOperation`] ([`StartTransactionsRecordingCommand`]) |
//! | `StopTransactionsRecordingOperation` | [`StopTransactionsRecordingOperation`] ([`StopTransactionsRecordingCommand`]) |
//! | `ReplayTransactionsRecordingOperation` | [`ReplayTransactionsRecordingOperation`] ([`ReplayTransactionsRecordingCommand`]) |
//! | `ReplayTxOperationResult` | [`ReplayTxOperationResult`] |

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{
    RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode, StreamBody, reader_stream,
};
use bytes::{BufMut, Bytes, BytesMut};
use futures_util::{Stream, StreamExt, stream};
use serde::{Deserialize, Serialize};
use std::io;
use tokio::io::AsyncRead;

/// Starts recording the database's write transactions to `file_path`, a path on the
/// server. The recording is a gzip-compressed JSON file that
/// [`ReplayTransactionsRecordingOperation`] replays.
#[derive(Debug, Clone)]
pub struct StartTransactionsRecordingOperation {
    file_path: String,
}

impl StartTransactionsRecordingOperation {
    /// Port of `StartTransactionsRecordingOperation(filePath)`.
    pub fn new(file_path: impl Into<String>) -> Self {
        Self {
            file_path: file_path.into(),
        }
    }
}

impl MaintenanceOperation for StartTransactionsRecordingOperation {
    type Command = StartTransactionsRecordingCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<StartTransactionsRecordingCommand> {
        StartTransactionsRecordingCommand::new(self.file_path.clone())
    }
}

/// `POST /databases/{db}/admin/transactions/start-recording` with `{"File":…}`: the command
/// of [`StartTransactionsRecordingOperation`].
#[derive(Debug, Clone)]
pub struct StartTransactionsRecordingCommand {
    file_path: String,
}

impl StartTransactionsRecordingCommand {
    /// A command recording to `file_path`; fails if it is empty.
    pub fn new(file_path: impl Into<String>) -> Result<Self> {
        let file_path = file_path.into();
        if file_path.is_empty() {
            return Err(Error::invalid_argument("filePath cannot be null or empty"));
        }
        Ok(Self { file_path })
    }
}

/// Port of `StartTransactionsRecordingOperation.Parameters`.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Parameters<'a> {
    file: &'a str,
}

impl RavenCommand for StartTransactionsRecordingCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/transactions/start-recording",
            node.url, node.database
        ))
        .with_body(RequestBody::json(&Parameters {
            file: &self.file_path,
        })?))
    }

    fn into_result(self) {}
}

/// Stops recording the database's write transactions.
#[derive(Debug, Clone, Default)]
pub struct StopTransactionsRecordingOperation;

impl StopTransactionsRecordingOperation {
    /// Port of `StopTransactionsRecordingOperation()`.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for StopTransactionsRecordingOperation {
    type Command = StopTransactionsRecordingCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<StopTransactionsRecordingCommand> {
        Ok(StopTransactionsRecordingCommand)
    }
}

/// `POST /databases/{db}/admin/transactions/stop-recording`: the command of
/// [`StopTransactionsRecordingOperation`].
#[derive(Debug, Clone, Default)]
pub struct StopTransactionsRecordingCommand;

impl RavenCommand for StopTransactionsRecordingCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/transactions/stop-recording",
            node.url, node.database
        )))
    }

    fn into_result(self) {}
}

/// Port of `ReplayTxOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ReplayTxOperationResult {
    /// Port of `ExecutedCommandsAmount`: how many recorded commands ran.
    #[serde(default)]
    pub executed_commands_amount: i64,
}

impl ReplayTxOperationResult {
    /// Port of `Message`.
    pub fn message(&self) -> String {
        format!("Processed {} commands.", self.executed_commands_amount)
    }
}

/// Replays a transactions recording into the database, uploading it as a
/// `multipart/form-data` file. `operation_id` identifies the replay (get one with
/// [`GetNextOperationIdCommand`](crate::documents::commands::GetNextOperationIdCommand)),
/// so it can be killed while it runs.
///
/// A recording read from a stream or reader is sent once: if the request fails over to
/// another node the replay fails instead (C# rewinds its seekable stream). A recording in
/// memory ([`new`](Self::new)) is sent again.
#[derive(Debug, Clone)]
pub struct ReplayTransactionsRecordingOperation {
    command: ReplayTransactionsRecordingCommand,
}

impl ReplayTransactionsRecordingOperation {
    /// Port of `ReplayTransactionsRecordingOperation(replayStream, operationId)` for a
    /// recording in memory.
    pub fn new(recording: impl Into<Bytes>, operation_id: i64) -> Self {
        let boundary = uuid::Uuid::new_v4().to_string();
        let (prefix, suffix) = form_parts(&boundary);
        let recording = recording.into();
        let mut body = BytesMut::with_capacity(prefix.len() + recording.len() + suffix.len());
        body.put_slice(&prefix);
        body.put_slice(&recording);
        body.put_slice(&suffix);
        Self {
            command: ReplayTransactionsRecordingCommand {
                body: RequestBody::Bytes(body.freeze()),
                boundary,
                operation_id,
                result: None,
            },
        }
    }

    /// Port of `ReplayTransactionsRecordingOperation(replayStream, operationId)` for a
    /// recording read from a stream of chunks while it is sent.
    pub fn from_stream<S>(recording: S, operation_id: i64) -> Self
    where
        S: Stream<Item = io::Result<Bytes>> + Send + 'static,
    {
        let boundary = uuid::Uuid::new_v4().to_string();
        let (prefix, suffix) = form_parts(&boundary);
        let body = stream::once(async move { Ok(prefix) })
            .chain(recording)
            .chain(stream::once(async move { Ok(suffix) }));
        Self {
            command: ReplayTransactionsRecordingCommand {
                body: RequestBody::Stream(StreamBody::new(body)),
                boundary,
                operation_id,
                result: None,
            },
        }
    }

    /// Port of `ReplayTransactionsRecordingOperation(replayStream, operationId)` for a
    /// recording read from `reader` (such as a file) while it is sent.
    pub fn from_reader<R>(recording: R, operation_id: i64) -> Self
    where
        R: AsyncRead + Send + 'static,
    {
        Self::from_stream(reader_stream(recording), operation_id)
    }
}

/// What `MultipartFormDataContent` writes around `new StreamContent(stream)` added as
/// `("file", "name")`.
fn form_parts(boundary: &str) -> (Bytes, Bytes) {
    (
        Bytes::from(format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=file; filename=name; filename*=utf-8''name\r\n\r\n"
        )),
        Bytes::from(format!("\r\n--{boundary}--\r\n")),
    )
}

impl MaintenanceOperation for ReplayTransactionsRecordingOperation {
    type Command = ReplayTransactionsRecordingCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ReplayTransactionsRecordingCommand> {
        Ok(self.command.clone())
    }
}

/// `POST /databases/{db}/transactions/replay?operationId=…` with the recording as a form
/// file: the command of [`ReplayTransactionsRecordingOperation`].
#[derive(Debug, Clone)]
pub struct ReplayTransactionsRecordingCommand {
    body: RequestBody,
    boundary: String,
    operation_id: i64,
    result: Option<ReplayTxOperationResult>,
}

impl RavenCommand for ReplayTransactionsRecordingCommand {
    type Result = ReplayTxOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        if let RequestBody::Stream(stream) = &self.body
            && stream.is_consumed()
        {
            return Err(Error::invalid_operation(
                "The transactions recording was read from a stream that was already sent, so it cannot be sent again (for example to another node after a failure). Replay a recording held in memory to allow retries.",
            ));
        }
        let mut request = RavenRequest::post(format!(
            "{}/databases/{}/transactions/replay?operationId={}",
            node.url, node.database, self.operation_id
        ))
        .with_body(self.body.clone());
        request.add_header(
            "Content-Type",
            &format!("multipart/form-data; boundary=\"{}\"", self.boundary),
        )?;
        Ok(request)
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the replay result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> ReplayTxOperationResult {
        take_result(self.result, "ReplayTransactionsRecordingCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::fixture_support::{maintenance, node};

    #[tokio::test]
    async fn streams_the_recording_once() {
        let operation = ReplayTransactionsRecordingOperation::from_stream(
            stream::iter([
                Ok(Bytes::from_static(b"recorded")),
                Ok(Bytes::from_static(b" transactions")),
            ]),
            5,
        );
        let command = maintenance(&operation);
        let request = command.create_request(&node()).unwrap();
        let Some(RequestBody::Stream(body)) = request.body else {
            panic!("a streamed body");
        };
        let chunks: Vec<Bytes> = body
            .take()
            .unwrap()
            .map(|chunk| chunk.unwrap())
            .collect()
            .await;
        let sent = chunks.concat();
        let expected = ReplayTransactionsRecordingOperation::new(&b"recorded transactions"[..], 5);
        let RequestBody::Bytes(expected_body) = &expected.command.body else {
            panic!("a bytes body");
        };
        let normalize = |bytes: &[u8], boundary: &str| {
            String::from_utf8_lossy(bytes).replace(boundary, "BOUNDARY")
        };
        assert_eq!(
            normalize(&sent, &command.boundary),
            normalize(expected_body, &expected.command.boundary)
        );
        assert!(command.create_request(&node()).is_err());
        assert!(StartTransactionsRecordingCommand::new("").is_err());

        let result: ReplayTxOperationResult =
            serde_json::from_str(r#"{"ExecutedCommandsAmount":3,"Message":"x"}"#).unwrap();
        assert_eq!(result.message(), "Processed 3 commands.");
    }
}
