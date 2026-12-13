//! Port of `Raven.Client/Documents/Commands/Batches/BatchCommand.cs`
//! (`SingleNodeBatchCommand` and the internal `ClusterWideBatchCommand`) and
//! `Raven.Client/Json/BatchCommandResult.cs`.

use super::batch_options::{BatchOptions, append_options};
use super::command_data::CommandData;
use crate::documents::conventions::DocumentConventions;
use crate::documents::session::TransactionMode;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use bytes::{BufMut, Bytes, BytesMut};
use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use serde_json::value::RawValue;
use std::fmt;
use std::sync::OnceLock;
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
/// A batch with [`PutAttachmentCommandData`](super::PutAttachmentCommandData) is sent as a
/// `multipart/mixed` request: the commands, then each attachment's content. Unlike C#, the
/// commands part isn't compressed even when the conventions enable HTTP compression.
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
    result: Option<BatchCommandResult>,
}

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

/// Port of the `MultipartContent` C# builds when a request carries attachments: the JSON
/// parts (the batch's commands; a conversation turn's body, then its commands), then one
/// `Command-Type: AttachmentStream` part per attachment. Unlike C#, the JSON parts aren't
/// compressed.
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

        let attachments: Vec<&Bytes> = self
            .commands
            .iter()
            .filter_map(|command| command.attachment_content())
            .collect();
        if attachments.is_empty() {
            return Ok(RavenRequest::post(url).with_body(RequestBody::Json(Bytes::from(json))));
        }
        let boundary = uuid::Uuid::new_v4().to_string();
        let mut request = RavenRequest::post(url).with_body(RequestBody::Bytes(multipart(
            &[&json],
            &attachments,
            &boundary,
        )));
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
    use serde_json::json;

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

    #[test]
    fn attachments_make_a_multipart_request() {
        let conventions = DocumentConventions::default();
        let command = SingleNodeBatchCommand::new(
            &conventions,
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
                        &b"hello"[..],
                        None,
                        Some("A:5-q"),
                    )
                    .unwrap(),
                ),
            ],
        );
        let request = command.create_request(&node(true)).unwrap();
        assert!(matches!(request.body, Some(RequestBody::Bytes(_))));
        let content_type = request.headers["Content-Type"].to_str().unwrap();
        let boundary = content_type
            .strip_prefix("multipart/mixed; boundary=\"")
            .and_then(|b| b.strip_suffix('"'))
            .unwrap();
        assert_eq!(
            body(&request).replace(boundary, "BOUNDARY"),
            "--BOUNDARY\r\n\r\n{\"Commands\":[{\"Id\":\"users/1\",\"ChangeVector\":null,\"Document\":{\"Name\":\"John\"},\"Type\":\"PUT\"},{\"Id\":\"users/1\",\"Name\":\"photo.png\",\"ContentType\":\"image/png\",\"ChangeVector\":null,\"Type\":\"AttachmentPUT\",\"FromEtl\":false,\"RemoteParameters\":null,\"Hash\":null},{\"Id\":\"users/1\",\"Name\":\"notes.txt\",\"ContentType\":null,\"ChangeVector\":\"A:5-q\",\"Type\":\"AttachmentPUT\",\"FromEtl\":false,\"RemoteParameters\":null,\"Hash\":null}]}\r\n--BOUNDARY\r\nCommand-Type: AttachmentStream\r\n\r\n\u{1}\u{2}\u{3}\u{4}\r\n--BOUNDARY\r\nCommand-Type: AttachmentStream\r\n\r\nhello\r\n--BOUNDARY--\r\n"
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
