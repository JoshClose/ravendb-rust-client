//! Port of `Raven.Client/Documents/Commands/Batches/BatchCommand.cs`
//! (`SingleNodeBatchCommand` and the internal `ClusterWideBatchCommand`) and
//! `Raven.Client/Json/BatchCommandResult.cs`.

use super::batch_options::{BatchOptions, append_options};
use super::command_data::CommandData;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::attachments::{AttachmentContent, stream_was_already_used};
use crate::documents::session::TransactionMode;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::request_executor::{compress, compression_encoding};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode, StreamBody};
use crate::util::RaftIdGenerator;
use bytes::{BufMut, Bytes, BytesMut};
use futures_util::Stream;
use futures_util::stream::BoxStream;
use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use serde_json::value::RawValue;
use std::fmt;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

/// Port of `BatchCommandResult`: one result object per command, in order.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct BatchCommandResult {
    /// Port of `Results`. Their shape depends on the command type (`Type`): PUT results
    /// carry `@id` and `@change-vector`, others `Id` and `ChangeVector`, …
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub results: Vec<Value>,
    /// Port of `TransactionIndex`: the Raft index of a cluster-wide transaction.
    #[serde(default)]
    pub transaction_index: Option<i64>,
}

/// `POST /databases/{db}/bulk_docs`: runs several commands in one transaction (C#'s
/// `SingleNodeBatchCommand`, which the session's `SaveChanges` uses).
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::commands::batches::{
///     CommandData, DeleteCommandData, PutCommandData, SingleNodeBatchCommand,
/// };
/// use ravendb_client::prelude::*;
///
/// let executor = store.request_executor(None)?;
/// let commands: Vec<Box<dyn CommandData>> = vec![
///     Box::new(PutCommandData::new("users/1", None, &serde_json::json!({ "Name": "John" }))?),
///     Box::new(DeleteCommandData::new("users/2", None)),
/// ];
/// let mut batch = SingleNodeBatchCommand::new(executor.conventions(), commands);
/// executor.execute(&mut batch, None).await?;
/// let result = batch.into_result();
/// # Ok(()) }
/// ```
///
/// # Attachments
///
/// A batch with [`PutAttachmentCommandData`](super::PutAttachmentCommandData) is sent as a
/// `multipart/mixed` request, as C# sends it: the commands, then each attachment's content
/// in the order of the commands. The body is streamed, so an attachment given as a
/// [`StreamBody`] is read while it is sent and is never held in memory as a whole, and a
/// large one given as bytes is sent from the caller's buffer without being copied (up to
/// 16 KiB are copied next to the part's headers). The commands part is compressed as the
/// conventions say (`use_http_compression` and `http_compression_algorithm`) and names its
/// `Content-Encoding`; attachments are sent as they are.
///
/// C# requires seekable streams and rewinds them before each attempt. A [`StreamBody`] is
/// read once instead:
///
/// - Each put needs its own stream. Two puts sharing one, or a stream another request
///   already took, fail the batch with [`Error::InvalidOperation`] before anything is sent.
/// - A batch can be sent again (to another node after a failure, or by calling
///   `save_changes` again) as long as none of its streams was read. Once the first chunk of
///   a stream was asked for, sending the batch again fails with [`Error::InvalidOperation`]
///   instead of storing a truncated attachment. Give the content as bytes when the batch
///   must survive a failover. Batches without streams are retried as before.
#[derive(Debug)]
pub struct SingleNodeBatchCommand {
    conventions: DocumentConventions,
    commands: Vec<Box<dyn CommandData>>,
    options: Option<BatchOptions>,
    mode: TransactionMode,
    /// The commands' JSON, made for the first node the batch goes to (C#'s `_commandsAsJson`).
    commands_as_json: OnceLock<Vec<Box<RawValue>>>,
    /// Set for C#'s `ClusterWideBatchCommand`.
    cluster_wide: Option<ClusterWide>,
    /// Why an attachment's stream failed while the batch was sent, for the error of the
    /// next attempt.
    stream_failure: StreamFailure,
    result: Option<BatchCommandResult>,
}

/// The first error an attachment's stream gave while a request read it.
pub(crate) type StreamFailure = Arc<Mutex<Option<String>>>;

#[derive(Debug)]
struct ClusterWide {
    raft_unique_request_id: String,
    disable_atomic_document_writes: Option<bool>,
}

impl SingleNodeBatchCommand {
    /// Port of `SingleNodeBatchCommand(conventions, commands)`.
    pub fn new(conventions: &DocumentConventions, commands: Vec<Box<dyn CommandData>>) -> Self {
        Self {
            conventions: conventions.clone(),
            commands,
            options: None,
            mode: TransactionMode::SingleNode,
            commands_as_json: OnceLock::new(),
            cluster_wide: None,
            stream_failure: StreamFailure::default(),
            result: None,
        }
    }

    /// Port of the `options` constructor parameter.
    pub fn options(mut self, options: BatchOptions) -> Self {
        self.options = Some(options);
        self
    }

    /// Port of the `mode` constructor parameter.
    /// [`TransactionMode::ClusterWide`] commits the batch through Raft.
    ///
    /// C# 7.2 keeps that constructor for `ClusterWideBatchCommand` (it is protected); this
    /// port still offers it to everyone.
    pub fn transaction_mode(mut self, mode: TransactionMode) -> Self {
        self.mode = mode;
        self
    }

    /// Port of `ClusterWideBatchCommand(conventions, commands, options,
    /// disableAtomicDocumentsWrites)`: a cluster-wide batch with a Raft request id.
    pub(crate) fn cluster_wide(
        conventions: &DocumentConventions,
        commands: Vec<Box<dyn CommandData>>,
        options: Option<BatchOptions>,
        disable_atomic_document_writes: Option<bool>,
    ) -> Self {
        let mut command =
            Self::new(conventions, commands).transaction_mode(TransactionMode::ClusterWide);
        command.options = options;
        command.cluster_wide = Some(ClusterWide {
            raft_unique_request_id: RaftIdGenerator::new_id(),
            disable_atomic_document_writes,
        });
        command
    }

    /// The commands of the batch.
    pub fn commands(&self) -> &[Box<dyn CommandData>] {
        &self.commands
    }

    fn commands_as_json(&self, node: &ServerNode) -> Result<&[Box<RawValue>]> {
        if let Some(json) = self.commands_as_json.get() {
            return Ok(json);
        }
        let supports_atomic_writes = node.supports_atomic_cluster_writes();
        let json = self
            .commands
            .iter()
            .map(|command| {
                let json = command.to_json(&self.conventions)?;
                if supports_atomic_writes {
                    Ok(json)
                } else {
                    // Support older servers.
                    remove_property(json, "OriginalChangeVector")
                }
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(self.commands_as_json.get_or_init(|| json))
    }

    fn body(&self, node: &ServerNode) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct Body<'a> {
            commands: &'a [Box<RawValue>],
            #[serde(skip_serializing_if = "Option::is_none")]
            transaction_mode: Option<&'static str>,
        }
        serde_json::to_vec(&Body {
            commands: self.commands_as_json(node)?,
            transaction_mode: (self.mode == TransactionMode::ClusterWide).then_some("ClusterWide"),
        })
        .map_err(|e| Error::serialization("the batch", e))
    }
}

/// Port of `RemoveInMemoryPropertyByName`: removes a top-level property, keeping the order of
/// the others.
fn remove_property(json: Box<RawValue>, name: &str) -> Result<Box<RawValue>> {
    if !json.get().contains(&format!("\"{name}\"")) {
        return Ok(json);
    }
    let Ok(object) = serde_json::from_str::<OrderedObject<'_>>(json.get()) else {
        return Ok(json);
    };
    let kept = OrderedObject(
        object
            .0
            .into_iter()
            .filter(|(key, _)| key != name)
            .collect(),
    );
    serde_json::value::to_raw_value(&kept).map_err(|e| Error::serialization("the command", e))
}

/// A JSON object as its properties in order.
struct OrderedObject<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for OrderedObject<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct ObjectVisitor<'a>(std::marker::PhantomData<&'a ()>);
        impl<'de: 'a, 'a> Visitor<'de> for ObjectVisitor<'a> {
            type Value = OrderedObject<'a>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut properties = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, &'a RawValue>()? {
                    properties.push((key, value));
                }
                Ok(OrderedObject(properties))
            }
        }
        deserializer.deserialize_map(ObjectVisitor(std::marker::PhantomData))
    }
}

impl Serialize for OrderedObject<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

/// Port of the stream checks in C#'s constructor
/// (`PutAttachmentCommandHelper.TryValidateStream` and `ThrowStreamWasAlreadyUsed`), run for
/// every attempt: a stream can go to one attachment only, and one that a request already
/// took can't be read again. Puts whose content is already in remote storage aren't among
/// `attachments` (their [`attachment_content`](CommandData::attachment_content) is `None`),
/// as C# skips them.
pub(crate) fn validate_attachment_streams(attachments: &[&AttachmentContent]) -> Result<()> {
    let mut streams: Vec<&StreamBody> = Vec::new();
    for content in attachments {
        let AttachmentContent::Stream(stream) = content else {
            continue;
        };
        if stream.is_consumed() || streams.iter().any(|other| other.shares_stream_with(stream)) {
            return Err(stream_was_already_used());
        }
        streams.push(stream);
    }
    Ok(())
}

/// The error for a request that can't be built again because `failure` holds what an
/// attachment's stream said while the attempt before this one was sent; `error` (what
/// [`validate_attachment_streams`] said) otherwise. `request` names the request: "batch".
pub(crate) fn stream_failure_error(failure: &StreamFailure, request: &str, error: Error) -> Error {
    let failure = failure.lock().unwrap_or_else(PoisonError::into_inner);
    match &*failure {
        Some(failure) => Error::invalid_operation(format!(
            "The {request} can't be sent again: reading the stream of one of its attachments failed while the {request} was sent ({failure}), and a stream is read only once."
        )),
        None => error,
    }
}

/// Attachments up to this size are copied next to the part headers around them, so a batch
/// of many small attachments is sent as a few chunks; larger ones are sent from the caller's
/// buffer as they are.
const INLINE_ATTACHMENT_SIZE: usize = 16 * 1024;

/// One piece of a multipart body.
enum Part {
    /// Boundaries, part headers, the commands and small attachments.
    Bytes(Bytes),
    /// An attachment read from the caller's stream when the body gets to it.
    Stream(StreamBody),
}

/// Port of the `MultipartContent` C# builds when a request carries attachments, as a
/// streamed body: the JSON parts (the batch's commands; a conversation turn's body, then its
/// commands), then one `Command-Type: AttachmentStream` part per attachment.
///
/// Each JSON part is what C#'s `BlittableJsonContent` writes: compressed and with a
/// `Content-Encoding` part header when `encoding` is set, plain and without headers
/// otherwise. The request itself has no `Content-Encoding`.
///
/// An error from an attachment's stream ends the body and is noted in `failure`.
pub(crate) fn multipart_body(
    json_parts: &[&[u8]],
    encoding: Option<&'static str>,
    attachments: &[&AttachmentContent],
    boundary: &str,
    failure: &StreamFailure,
) -> Result<StreamBody> {
    let mut parts = Vec::new();
    let capacity = json_parts
        .iter()
        .map(|json| json.len() + 128)
        .sum::<usize>()
        + 128;
    let mut buffer = BytesMut::with_capacity(capacity);
    for (index, json) in json_parts.iter().enumerate() {
        if index > 0 {
            buffer.put_slice(b"\r\n");
        }
        buffer.put_slice(format!("--{boundary}\r\n").as_bytes());
        match encoding {
            Some(encoding) => {
                buffer.put_slice(format!("Content-Encoding: {encoding}\r\n\r\n").as_bytes());
                buffer.put_slice(&compress(encoding, json)?);
            }
            None => {
                buffer.put_slice(b"\r\n");
                buffer.put_slice(json);
            }
        }
    }
    for attachment in attachments {
        buffer.put_slice(
            format!("\r\n--{boundary}\r\nCommand-Type: AttachmentStream\r\n\r\n").as_bytes(),
        );
        match attachment {
            AttachmentContent::Bytes(bytes) if bytes.len() <= INLINE_ATTACHMENT_SIZE => {
                buffer.put_slice(bytes);
            }
            AttachmentContent::Bytes(bytes) => {
                parts.push(Part::Bytes(buffer.split().freeze()));
                parts.push(Part::Bytes(bytes.clone()));
            }
            AttachmentContent::Stream(stream) => {
                parts.push(Part::Bytes(buffer.split().freeze()));
                parts.push(Part::Stream(stream.clone()));
            }
        }
    }
    buffer.put_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    parts.push(Part::Bytes(buffer.freeze()));
    Ok(StreamBody::new(MultipartStream {
        parts: parts.into_iter(),
        current: None,
        failure: Arc::clone(failure),
    }))
}

/// The chunks of a multipart body. An attachment's stream is taken only when the body gets
/// to it, so a request that fails earlier (the node is down) leaves the stream unread and
/// the batch can still be sent to another node.
struct MultipartStream {
    parts: std::vec::IntoIter<Part>,
    /// The attachment stream being sent.
    current: Option<BoxStream<'static, io::Result<Bytes>>>,
    failure: StreamFailure,
}

impl MultipartStream {
    /// Ends the body after an error.
    fn fail(&mut self, error: io::Error) -> Poll<Option<io::Result<Bytes>>> {
        self.current = None;
        self.parts = Vec::new().into_iter();
        Poll::Ready(Some(Err(error)))
    }
}

impl Stream for MultipartStream {
    type Item = io::Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            if let Some(current) = this.current.as_mut() {
                match std::task::ready!(current.as_mut().poll_next(cx)) {
                    // An empty chunk carries nothing, and written as it is it would end a
                    // chunked request body.
                    Some(Ok(chunk)) if chunk.is_empty() => continue,
                    Some(Ok(chunk)) => return Poll::Ready(Some(Ok(chunk))),
                    Some(Err(error)) => {
                        this.failure
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .get_or_insert_with(|| error.to_string());
                        return this.fail(error);
                    }
                    None => this.current = None,
                }
            }
            match this.parts.next() {
                None => return Poll::Ready(None),
                Some(Part::Bytes(bytes)) if bytes.is_empty() => {}
                Some(Part::Bytes(bytes)) => return Poll::Ready(Some(Ok(bytes))),
                Some(Part::Stream(stream)) => match stream.take() {
                    Some(content) => this.current = Some(content),
                    // Another request took the stream after this one was built.
                    None => {
                        return this.fail(io::Error::other(stream_was_already_used().to_string()));
                    }
                },
            }
        }
    }
}

/// The multipart body as one buffer, with plain JSON parts: what the streamed body of
/// [`multipart_body`] must add up to.
#[cfg(test)]
pub(crate) fn multipart(json_parts: &[&[u8]], attachments: &[&Bytes], boundary: &str) -> Bytes {
    let capacity = json_parts.iter().map(|j| j.len() + 64).sum::<usize>()
        + attachments.iter().map(|a| a.len() + 64).sum::<usize>()
        + 128;
    let mut body = BytesMut::with_capacity(capacity);
    for (index, json) in json_parts.iter().enumerate() {
        if index > 0 {
            body.put_slice(b"\r\n");
        }
        body.put_slice(format!("--{boundary}\r\n\r\n").as_bytes());
        body.put_slice(json);
    }
    for attachment in attachments {
        body.put_slice(
            format!("\r\n--{boundary}\r\nCommand-Type: AttachmentStream\r\n\r\n").as_bytes(),
        );
        body.put_slice(attachment);
    }
    body.put_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body.freeze()
}

impl RavenCommand for SingleNodeBatchCommand {
    type Result = BatchCommandResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let json = self.body(node)?;
        let mut url = format!("{}/databases/{}/bulk_docs?", node.url, node.database);
        if let Some(options) = &self.options {
            append_options(
                &mut url,
                options.index_options.as_ref(),
                options.replication_options.as_ref(),
                options.sharded_options.as_ref(),
            );
        }
        if let Some(cluster_wide) = &self.cluster_wide
            && let Some(disable) = cluster_wide.disable_atomic_document_writes
        {
            url.push_str("&disableAtomicDocumentWrites=");
            url.push_str(if disable { "true" } else { "false" });
        }

        let attachments: Vec<&AttachmentContent> = self
            .commands
            .iter()
            .filter_map(|command| command.attachment_content())
            .collect();
        if attachments.is_empty() {
            return Ok(RavenRequest::post(url).with_body(RequestBody::Json(Bytes::from(json))));
        }
        // C# checks the streams in its constructor and rewinds them here
        // (PutAttachmentCommandHelper.PrepareStream); a stream that was read can't be.
        if let Err(error) = validate_attachment_streams(&attachments) {
            // If the attempt before this one ended because a stream failed, say so.
            return Err(stream_failure_error(&self.stream_failure, "batch", error));
        }
        let boundary = uuid::Uuid::new_v4().to_string();
        let body = multipart_body(
            &[&json],
            compression_encoding(&self.conventions),
            &attachments,
            &boundary,
            &self.stream_failure,
        )?;
        let mut request = RavenRequest::post(url).with_body(RequestBody::Stream(body));
        request.add_header(
            http::header::CONTENT_TYPE.as_str(),
            &format!("multipart/mixed; boundary=\"{boundary}\""),
        )?;
        Ok(request)
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_operation(
                "Got null response from the server after doing a batch, something is very wrong. Probably a garbled response.",
            ));
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the batch result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> BatchCommandResult {
        take_result(self.result, "SingleNodeBatchCommand")
    }

    fn timeout(&self) -> Option<Duration> {
        self.options.as_ref().and_then(|o| o.request_timeout)
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        self.cluster_wide
            .as_ref()
            .map(|c| c.raft_unique_request_id.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::commands::batches::{
        DeleteCommandData, ForceRevisionCommandData, PutAttachmentCommandData, PutCommandData,
        PutCompareExchangeCommandData,
    };
    use crate::documents::session::ForceRevisionStrategy;
    use crate::http::HttpCompressionAlgorithm;
    use futures_util::{FutureExt, StreamExt, TryStreamExt, stream};
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn node(atomic: bool) -> ServerNode {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        if atomic {
            node.update_server_version(Some("6.2"));
        }
        node
    }

    fn body(request: &RavenRequest) -> String {
        String::from_utf8(request.body.as_ref().unwrap().as_bytes().to_vec()).unwrap()
    }

    #[test]
    fn writes_the_batch_like_csharp() {
        let conventions = DocumentConventions::default();
        #[derive(serde::Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct User {
            name: &'static str,
            age: i32,
        }
        let user = User {
            name: "John",
            age: 30,
        };
        let commands: Vec<Box<dyn CommandData>> = vec![Box::new(
            PutCommandData::new("users/1", None, &user).unwrap(),
        )];
        let command = SingleNodeBatchCommand::new(&conventions, commands);
        let request = command.create_request(&node(true)).unwrap();
        assert_eq!(request.method, http::Method::POST);
        assert_eq!(request.url, "http://127.0.0.1:8080/databases/db/bulk_docs?");
        assert!(matches!(request.body, Some(RequestBody::Json(_))));
        assert_eq!(
            body(&request),
            r#"{"Commands":[{"Id":"users/1","ChangeVector":null,"Document":{"Name":"John","Age":30},"Type":"PUT"}]}"#
        );
        assert!(!command.is_read_request());
        assert_eq!(command.timeout(), None);
        assert_eq!(command.raft_unique_request_id(), None);
    }

    #[test]
    fn older_servers_get_no_original_change_vector() {
        let conventions = DocumentConventions::default();
        let commands = || -> Vec<Box<dyn CommandData>> {
            vec![
                Box::new(
                    PutCommandData::new("users/1", Some("A:1-x"), &json!({"Name": "John"}))
                        .unwrap()
                        .original_change_vector(Some("A:0-y"))
                        .force_revision_creation_strategy(ForceRevisionStrategy::Before),
                ),
                Box::new(DeleteCommandData::new("users/2", Some("A:1-x"))),
            ]
        };
        let atomic = SingleNodeBatchCommand::new(&conventions, commands());
        assert_eq!(
            body(&atomic.create_request(&node(true)).unwrap()),
            r#"{"Commands":[{"Id":"users/1","ChangeVector":"A:1-x","Document":{"Name":"John"},"Type":"PUT","OriginalChangeVector":"A:0-y","ForceRevisionCreationStrategy":"Before"},{"Id":"users/2","ChangeVector":"A:1-x","Type":"DELETE","Document":null,"OriginalChangeVector":"A:1-x"}]}"#
        );
        let legacy = SingleNodeBatchCommand::new(&conventions, commands());
        assert_eq!(
            body(&legacy.create_request(&node(false)).unwrap()),
            r#"{"Commands":[{"Id":"users/1","ChangeVector":"A:1-x","Document":{"Name":"John"},"Type":"PUT","ForceRevisionCreationStrategy":"Before"},{"Id":"users/2","ChangeVector":"A:1-x","Type":"DELETE","Document":null}]}"#
        );
        // The JSON is made once, for the first node.
        assert!(
            !body(&legacy.create_request(&node(true)).unwrap()).contains("OriginalChangeVector")
        );
    }

    #[test]
    fn options_and_transaction_modes() {
        let conventions = DocumentConventions::default();
        let command = SingleNodeBatchCommand::new(
            &conventions,
            vec![Box::new(ForceRevisionCommandData::new("users/1"))],
        )
        .options(
            BatchOptions::new()
                .with_request_timeout(Duration::from_secs(30))
                .with_replication(
                    super::super::ReplicationBatchOptions::new(Duration::from_secs(30)).replicas(2),
                ),
        );
        let request = command.create_request(&node(true)).unwrap();
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/bulk_docs?&waitForReplicasTimeout=00:00:30&throwOnTimeoutInWaitForReplicas=True&numberOfReplicasToWaitFor=2"
        );
        assert_eq!(command.timeout(), Some(Duration::from_secs(30)));

        let put = || -> Box<dyn CommandData> {
            Box::new(PutCommandData::new("users/1", None, &json!({"Name": "John"})).unwrap())
        };
        let command = SingleNodeBatchCommand::new(&conventions, vec![put()])
            .transaction_mode(TransactionMode::ClusterWide);
        assert_eq!(
            body(&command.create_request(&node(true)).unwrap()),
            r#"{"Commands":[{"Id":"users/1","ChangeVector":null,"Document":{"Name":"John"},"Type":"PUT"}],"TransactionMode":"ClusterWide"}"#
        );
        assert_eq!(command.raft_unique_request_id(), None);

        let compare_exchange = || -> Box<dyn CommandData> {
            Box::new(
                PutCompareExchangeCommandData::new(
                    "emails/a@b.c",
                    &json!({"Object": "users/1"}),
                    0,
                )
                .unwrap(),
            )
        };
        let command = SingleNodeBatchCommand::cluster_wide(
            &conventions,
            vec![put(), compare_exchange()],
            None,
            Some(true),
        );
        let request = command.create_request(&node(true)).unwrap();
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/bulk_docs?&disableAtomicDocumentWrites=true"
        );
        assert_eq!(
            body(&request),
            r#"{"Commands":[{"Id":"users/1","ChangeVector":null,"Document":{"Name":"John"},"Type":"PUT"},{"Id":"emails/a@b.c","Document":{"Object":"users/1"},"Index":0,"Type":"CompareExchangePUT"}],"TransactionMode":"ClusterWide"}"#
        );
        assert!(command.raft_unique_request_id().is_some());
        let command = SingleNodeBatchCommand::cluster_wide(&conventions, vec![put()], None, None);
        assert_eq!(
            command.create_request(&node(true)).unwrap().url,
            "http://127.0.0.1:8080/databases/db/bulk_docs?"
        );
    }

    /// Conventions that leave the commands part plain, as in the C# fixtures.
    fn uncompressed() -> DocumentConventions {
        DocumentConventions::builder()
            .use_http_compression(false)
            .build()
            .unwrap()
    }

    /// The boundary of a multipart request.
    fn boundary_of(request: &RavenRequest) -> String {
        request.headers["Content-Type"]
            .to_str()
            .unwrap()
            .strip_prefix("multipart/mixed; boundary=\"")
            .and_then(|b| b.strip_suffix('"'))
            .unwrap()
            .to_owned()
    }

    /// Takes the request's streamed body, as sending it does.
    fn chunks(request: &RavenRequest) -> BoxStream<'static, io::Result<Bytes>> {
        let Some(RequestBody::Stream(body)) = &request.body else {
            panic!("a streamed body");
        };
        body.take().expect("a body that was not sent")
    }

    /// Reads a streamed body whose chunks are all in memory.
    fn sent(request: &RavenRequest) -> Vec<u8> {
        chunks(request)
            .try_collect::<Vec<Bytes>>()
            .now_or_never()
            .expect("a body that is ready")
            .unwrap()
            .concat()
    }

    fn put_attachment(name: &str, content: impl Into<AttachmentContent>) -> Box<dyn CommandData> {
        Box::new(PutAttachmentCommandData::new("users/1", name, content, None, None).unwrap())
    }

    #[test]
    fn attachments_make_a_multipart_request() {
        let command = SingleNodeBatchCommand::new(
            &uncompressed(),
            vec![
                Box::new(PutCommandData::new("users/1", None, &json!({"Name": "John"})).unwrap()),
                Box::new(
                    PutAttachmentCommandData::new(
                        "users/1",
                        "photo.png",
                        vec![1u8, 2, 3, 4],
                        Some("image/png"),
                        None,
                    )
                    .unwrap(),
                ),
                Box::new(
                    PutAttachmentCommandData::new(
                        "users/1",
                        "notes.txt",
                        StreamBody::new(stream::iter([
                            Ok(Bytes::from_static(b"hel")),
                            Ok(Bytes::new()),
                            Ok(Bytes::from_static(b"lo")),
                        ])),
                        None,
                        Some("A:5-q"),
                    )
                    .unwrap(),
                ),
            ],
        );
        let request = command.create_request(&node(true)).unwrap();
        // The request itself isn't compressed, and has no length: it is sent in chunks.
        assert_eq!(request.headers.len(), 1);
        let boundary = boundary_of(&request);
        let json = "{\"Commands\":[{\"Id\":\"users/1\",\"ChangeVector\":null,\"Document\":{\"Name\":\"John\"},\"Type\":\"PUT\"},{\"Id\":\"users/1\",\"Name\":\"photo.png\",\"ContentType\":\"image/png\",\"ChangeVector\":null,\"Type\":\"AttachmentPUT\",\"FromEtl\":false,\"RemoteParameters\":null,\"Hash\":null},{\"Id\":\"users/1\",\"Name\":\"notes.txt\",\"ContentType\":null,\"ChangeVector\":\"A:5-q\",\"Type\":\"AttachmentPUT\",\"FromEtl\":false,\"RemoteParameters\":null,\"Hash\":null}]}";
        let body = sent(&request);
        assert_eq!(
            String::from_utf8(body.clone())
                .unwrap()
                .replace(&boundary, "BOUNDARY"),
            format!(
                "--BOUNDARY\r\n\r\n{json}\r\n--BOUNDARY\r\nCommand-Type: AttachmentStream\r\n\r\n\u{1}\u{2}\u{3}\u{4}\r\n--BOUNDARY\r\nCommand-Type: AttachmentStream\r\n\r\nhello\r\n--BOUNDARY--\r\n"
            )
        );
        assert_eq!(
            body,
            multipart(
                &[json.as_bytes()],
                &[
                    &Bytes::from_static(&[1, 2, 3, 4]),
                    &Bytes::from_static(b"hello")
                ],
                &boundary
            )
        );
    }

    #[test]
    fn the_commands_part_is_compressed_as_the_conventions_say() {
        let gzip = DocumentConventions::builder()
            .http_compression_algorithm(HttpCompressionAlgorithm::Gzip)
            .build()
            .unwrap();
        // Zstd is the default in 7.2.
        for (conventions, encoding) in [(gzip, "gzip"), (DocumentConventions::default(), "zstd")] {
            let command = SingleNodeBatchCommand::new(
                &conventions,
                vec![
                    put_attachment("a.bin", vec![0u8, 159, 146, 150]),
                    put_attachment("b.txt", StreamBody::from_reader(&b"hello"[..])),
                ],
            );
            let request = command.create_request(&node(true)).unwrap();
            // Only the commands part is compressed, so only that part says so.
            assert_eq!(request.headers.len(), 1, "{encoding}");
            let boundary = boundary_of(&request);
            let body = sent(&request);

            let head = format!("--{boundary}\r\nContent-Encoding: {encoding}\r\n\r\n");
            // The attachments are sent as they are.
            let part = format!("\r\n--{boundary}\r\nCommand-Type: AttachmentStream\r\n\r\n");
            let tail = [
                part.as_bytes(),
                &[0, 159, 146, 150],
                part.as_bytes(),
                b"hello",
                format!("\r\n--{boundary}--\r\n").as_bytes(),
            ]
            .concat();
            assert!(body.starts_with(head.as_bytes()), "{encoding}");
            assert!(body.ends_with(&tail), "{encoding}");
            let compressed = &body[head.len()..body.len() - tail.len()];
            let json = if encoding == "gzip" {
                assert_eq!(&compressed[..2], &[0x1f, 0x8b]);
                let mut json = Vec::new();
                std::io::Read::read_to_end(
                    &mut flate2::read::GzDecoder::new(compressed),
                    &mut json,
                )
                .unwrap();
                json
            } else {
                assert_eq!(&compressed[..4], &[0x28, 0xb5, 0x2f, 0xfd]);
                zstd::bulk::decompress(compressed, 4096).unwrap()
            };
            assert_eq!(
                String::from_utf8(json).unwrap(),
                r#"{"Commands":[{"Id":"users/1","Name":"a.bin","ContentType":null,"ChangeVector":null,"Type":"AttachmentPUT","FromEtl":false,"RemoteParameters":null,"Hash":null},{"Id":"users/1","Name":"b.txt","ContentType":null,"ChangeVector":null,"Type":"AttachmentPUT","FromEtl":false,"RemoteParameters":null,"Hash":null}]}"#
            );
        }
    }

    /// `tests/fixtures/commands/requests_batch_compressed.json`: the requests C# makes for
    /// the batch of `batch_put_attachments` with `UseHttpCompression` on, their bodies in hex.
    /// The compressed bytes differ between compressors, so the commands part is compared
    /// decompressed and everything around it byte for byte.
    #[test]
    fn compressed_requests_match_the_csharp_client() {
        fn unhex(hex: &str) -> Vec<u8> {
            (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect()
        }
        /// The body as what precedes the compressed commands, the commands and what follows.
        fn split<'a>(body: &'a [u8], encoding: &str) -> (&'a [u8], Vec<u8>, &'a [u8]) {
            let position = |needle: &[u8]| {
                body.windows(needle.len())
                    .position(|window| window == needle)
                    .unwrap()
            };
            let start = position(b"\r\n\r\n") + 4;
            let end = position(b"\r\n--BOUNDARY\r\nCommand-Type");
            let compressed = &body[start..end];
            let json = if encoding == "gzip" {
                let mut json = Vec::new();
                std::io::Read::read_to_end(
                    &mut flate2::read::MultiGzDecoder::new(compressed),
                    &mut json,
                )
                .unwrap();
                json
            } else {
                zstd::stream::decode_all(compressed).unwrap()
            };
            (&body[..start], json, &body[end..])
        }

        let fixtures: Value = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/commands/requests_batch_compressed.json"
        ))
        .unwrap();
        for (encoding, algorithm) in [
            ("gzip", HttpCompressionAlgorithm::Gzip),
            ("zstd", HttpCompressionAlgorithm::Zstd),
        ] {
            let expected = &fixtures[format!("batch_put_attachments_{encoding}")];
            let conventions = DocumentConventions::builder()
                .http_compression_algorithm(algorithm)
                .build()
                .unwrap();
            let command = SingleNodeBatchCommand::new(
                &conventions,
                vec![
                    Box::new(
                        PutCommandData::new("users/1", None, &json!({"Name": "John"})).unwrap(),
                    ),
                    Box::new(
                        PutAttachmentCommandData::new(
                            "users/1",
                            "photo.png",
                            vec![1u8, 2, 3, 4],
                            Some("image/png"),
                            None,
                        )
                        .unwrap(),
                    ),
                    Box::new(
                        PutAttachmentCommandData::new(
                            "users/1",
                            "notes.txt",
                            StreamBody::from_reader(&b"hello"[..]),
                            None,
                            Some("A:5-q"),
                        )
                        .unwrap(),
                    ),
                ],
            );
            let request = command.create_request(&node(false)).unwrap();
            assert_eq!(request.method.as_str(), expected["method"]);
            assert_eq!(request.url, expected["url"].as_str().unwrap());
            // C# sends one header with the request too: the part says how it is encoded.
            assert_eq!(expected["headers"].as_object().unwrap().len(), 1);
            assert_eq!(request.headers.len(), 1);
            let boundary = boundary_of(&request);
            assert_eq!(
                request.headers["Content-Type"]
                    .to_str()
                    .unwrap()
                    .replace(&boundary, "BOUNDARY"),
                expected["headers"]["Content-Type"]
            );

            // The boundary is ASCII, so replacing it leaves the other bytes alone.
            let body = sent(&request);
            let body: Vec<u8> = {
                let mut fixed = Vec::with_capacity(body.len());
                let mut rest = &body[..];
                while let Some(at) = rest
                    .windows(boundary.len())
                    .position(|window| window == boundary.as_bytes())
                {
                    fixed.extend_from_slice(&rest[..at]);
                    fixed.extend_from_slice(b"BOUNDARY");
                    rest = &rest[at + boundary.len()..];
                }
                fixed.extend_from_slice(rest);
                fixed
            };
            let expected_body = unhex(expected["body_hex"].as_str().unwrap());
            let (head, json, tail) = split(&body, encoding);
            let (expected_head, expected_json, expected_tail) = split(&expected_body, encoding);
            assert_eq!(
                String::from_utf8_lossy(head),
                String::from_utf8_lossy(expected_head),
                "{encoding}"
            );
            assert_eq!(
                head,
                format!("--BOUNDARY\r\nContent-Encoding: {encoding}\r\n\r\n").as_bytes()
            );
            assert_eq!(
                String::from_utf8(json).unwrap(),
                String::from_utf8(expected_json).unwrap(),
                "{encoding}"
            );
            assert_eq!(tail, expected_tail, "{encoding}");
        }
    }

    #[tokio::test]
    async fn attachment_streams_are_read_while_the_body_is_sent() {
        // A stream that counts the chunks asked of it.
        let asked = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&asked);
        let content = stream::iter(0..3u8).map(move |i| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(Bytes::from(vec![b'a' + i; 4]))
        });
        let body = StreamBody::new(content);
        let command = SingleNodeBatchCommand::new(
            &uncompressed(),
            vec![
                put_attachment("streamed.bin", body.clone()),
                put_attachment("large.bin", vec![7u8; INLINE_ATTACHMENT_SIZE + 1]),
            ],
        );
        let request = command.create_request(&node(true)).unwrap();
        let boundary = boundary_of(&request);
        let mut chunks = chunks(&request);
        assert!(!body.is_consumed());

        // The commands and the first attachment's part header: the stream is still untouched.
        let head = chunks.next().await.unwrap().unwrap();
        assert!(head.starts_with(format!("--{boundary}\r\n\r\n{{\"Commands\":[").as_bytes()));
        assert!(head.ends_with(b"Command-Type: AttachmentStream\r\n\r\n"));
        assert!(!body.is_consumed());
        assert_eq!(asked.load(Ordering::SeqCst), 0);

        // Then the stream, one chunk at a time.
        for (index, expected) in [b"aaaa", b"bbbb", b"cccc"].into_iter().enumerate() {
            assert_eq!(&chunks.next().await.unwrap().unwrap()[..], expected);
            assert!(body.is_consumed());
            assert_eq!(asked.load(Ordering::SeqCst), index + 1);
        }

        // A large attachment in memory is its own chunk: the caller's buffer, not a copy.
        let divider = chunks.next().await.unwrap().unwrap();
        assert_eq!(
            divider,
            format!("\r\n--{boundary}\r\nCommand-Type: AttachmentStream\r\n\r\n")
        );
        let Some(AttachmentContent::Bytes(large)) = command.commands()[1].attachment_content()
        else {
            panic!("bytes");
        };
        let chunk = chunks.next().await.unwrap().unwrap();
        assert_eq!(chunk.as_ptr(), large.as_ptr());
        assert_eq!(chunk.len(), INLINE_ATTACHMENT_SIZE + 1);
        assert_eq!(
            chunks.next().await.unwrap().unwrap(),
            format!("\r\n--{boundary}--\r\n")
        );
        assert!(chunks.next().await.is_none());
    }

    #[test]
    fn a_batch_is_sent_again_until_one_of_its_streams_was_read() {
        let command = SingleNodeBatchCommand::new(
            &uncompressed(),
            vec![
                put_attachment("a.txt", "bytes"),
                put_attachment("b.txt", StreamBody::from_reader(&b"stream"[..])),
            ],
        );
        // A request that fails before the body gets to the stream (the node is down) leaves
        // it unread, so the batch can go to another node.
        let failed = command.create_request(&node(true)).unwrap();
        drop(chunks(&failed));
        let request = command.create_request(&node(true)).unwrap();
        let boundary = boundary_of(&request);
        assert!(
            sent(&request).ends_with(format!("\r\n\r\nstream\r\n--{boundary}--\r\n").as_bytes())
        );

        // Once the stream was read, the batch can't be sent again.
        let error = command.create_request(&node(true)).unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }));
        assert!(
            error.to_string().starts_with(
                "It is forbidden to re-use the same stream for more than one attachment."
            ),
            "{error}"
        );

        // Bytes are sent again every time.
        let command =
            SingleNodeBatchCommand::new(&uncompressed(), vec![put_attachment("a.txt", "bytes")]);
        for _ in 0..2 {
            let request = command.create_request(&node(true)).unwrap();
            let boundary = boundary_of(&request);
            assert!(
                sent(&request).ends_with(format!("\r\n\r\nbytes\r\n--{boundary}--\r\n").as_bytes())
            );
        }
    }

    #[test]
    fn a_stream_goes_to_one_attachment_only() {
        let body = StreamBody::from_reader(&b"stream"[..]);
        let command = SingleNodeBatchCommand::new(
            &uncompressed(),
            vec![
                put_attachment("a.txt", body.clone()),
                put_attachment("b.txt", body.clone()),
            ],
        );
        let error = command.create_request(&node(true)).unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }));
        assert!(!body.is_consumed());

        // A stream that another request takes while this one is sent ends the body with
        // an error instead of an empty attachment.
        let command = SingleNodeBatchCommand::new(
            &uncompressed(),
            vec![put_attachment("a.txt", body.clone())],
        );
        let request = command.create_request(&node(true)).unwrap();
        assert!(body.take().is_some());
        let error = chunks(&request)
            .try_collect::<Vec<Bytes>>()
            .now_or_never()
            .unwrap()
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("forbidden to re-use the same stream")
        );
    }

    #[test]
    fn a_failing_stream_ends_the_body() {
        let command = SingleNodeBatchCommand::new(
            &uncompressed(),
            vec![
                put_attachment(
                    "a.txt",
                    StreamBody::new(stream::iter([
                        Ok(Bytes::from_static(b"a")),
                        Err(io::Error::other("the disk is gone")),
                    ])),
                ),
                put_attachment("b.txt", "bytes"),
            ],
        );
        let request = command.create_request(&node(true)).unwrap();
        let results: Vec<io::Result<Bytes>> =
            chunks(&request).collect::<Vec<_>>().now_or_never().unwrap();
        // The commands, the chunk before the failure and the failure; nothing after it.
        assert_eq!(results.len(), 3);
        assert_eq!(results[1].as_ref().unwrap(), &Bytes::from_static(b"a"));
        assert_eq!(
            results[2].as_ref().unwrap_err().to_string(),
            "the disk is gone"
        );

        // The next attempt (on another node) can't read the stream again, and says why
        // the first one ended.
        let error = command.create_request(&node(true)).unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }));
        assert_eq!(
            error.to_string(),
            "The batch can't be sent again: reading the stream of one of its attachments failed while the batch was sent (the disk is gone), and a stream is read only once."
        );
    }

    #[test]
    fn reads_results() {
        let conventions = DocumentConventions::default();
        let mut command = SingleNodeBatchCommand::new(&conventions, vec![]);
        command
            .set_response(
                Some(br#"{"Results":[{"Type":"PUT","@id":"users/1"}],"TransactionIndex":7}"#),
                false,
            )
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.results[0]["@id"], "users/1");
        assert_eq!(result.transaction_index, Some(7));
        let mut command = SingleNodeBatchCommand::new(&conventions, vec![]);
        assert!(matches!(
            command.set_response(None, false),
            Err(Error::InvalidOperation { .. })
        ));
    }
}
