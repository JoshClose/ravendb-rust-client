//! Attachments stored from streams through batches: the session's `attachments().store`
//! and `SingleNodeBatchCommand` with `PutAttachmentCommandData`.
//!
//! `can_consume_stream` is ported from the Java client's
//! `test/client/attachments/AttachmentsStreamTest.java` (MIT; the Node.js client has it as
//! "can consume stream" in `test/Ported/Attachments/AttachmentsStreamTest.ts`), storing from
//! streams as the Java test does. `sends_attachments_as_a_multipart_body_with_byte_exact_parts`
//! follows the Node.js client's `test/Documents/Commands/SingleNodeBatchCommandTest.ts` (MIT),
//! reading the request from a socket instead of a stubbed fetch. The other tests are ours:
//! they cover what differs from the reference clients (a stream is read once and is never
//! buffered).
//!
//! Tests that need a server are `#[ignore = "requires a RavenDB server"]`; the ones that
//! only look at the request run against a local socket.

use bytes::Bytes;
use futures_util::{Stream, StreamExt, stream};
use ravendb_client::documents::commands::batches::{
    CommandData, DeleteCommandData, PutAttachmentCommandData, PutCommandData,
    SingleNodeBatchCommand,
};
use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::documents::operations::attachments::{
    AttachmentRequest, GetAttachmentOperation,
};
use ravendb_client::http::{HttpCompressionAlgorithm, RequestExecutor, StreamBody};
use ravendb_client::prelude::*;
use ravendb_test_driver::database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "Users")]
struct User {
    #[serde(default)]
    id: Option<String>,
    name: String,
}

impl User {
    fn named(name: &str) -> Self {
        User {
            id: None,
            name: name.to_owned(),
        }
    }
}

/// Bytes that don't compress or repeat, different for every seed.
fn noise(length: usize, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

/// `content` as a stream of chunks of `chunk` bytes.
fn chunked(content: &[u8], chunk: usize) -> StreamBody {
    let chunks: Vec<io::Result<Bytes>> = content
        .chunks(chunk)
        .map(|c| Ok(Bytes::copy_from_slice(c)))
        .collect();
    StreamBody::new(stream::iter(chunks))
}

/// The three conventions a batch is sent with: gzip, zstd (the default in 7.2) and no
/// compression.
fn compression_conventions() -> Vec<(&'static str, DocumentConventions)> {
    vec![
        (
            "gzip",
            DocumentConventions::builder()
                .http_compression_algorithm(HttpCompressionAlgorithm::Gzip)
                .build()
                .expect("conventions"),
        ),
        ("zstd", DocumentConventions::default()),
        (
            "none",
            DocumentConventions::builder()
                .use_http_compression(false)
                .build()
                .expect("conventions"),
        ),
    ]
}

/// The content of an attachment, read whole.
async fn content_of(
    store: &DocumentStore,
    id: &str,
    name: &str,
) -> ravendb_client::Result<Option<(Option<String>, Bytes)>> {
    let Some(attachment) = store
        .operations()
        .send(GetAttachmentOperation::new(id, name))
        .await?
    else {
        return Ok(None);
    };
    let content_type = attachment.details.content_type.clone();
    Ok(Some((content_type, attachment.stream.bytes().await?)))
}

/// A document as the server has it, `None` if it doesn't exist.
async fn raw(store: &DocumentStore, id: &str) -> ravendb_client::Result<Option<Value>> {
    let mut command = GetDocumentsCommand::new(id);
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(command
        .into_result()
        .and_then(|result| result.results.into_iter().next())
        .filter(|document| !document.is_null()))
}

fn is_stream_reuse(error: &Error) -> bool {
    matches!(error, Error::InvalidOperation { .. })
        && error
            .to_string()
            .starts_with("It is forbidden to re-use the same stream for more than one attachment.")
}

// --- AttachmentsStreamTest.java: canConsumeStream ------------------------------------------

/// Several attachments of 32 KiB, each from its own stream, in one `save_changes`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_consume_stream() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    for count in [1usize, 10, 100] {
        let id = format!("users/{count}");
        let mut contents = HashMap::new();
        {
            let mut session = store.open_session()?;
            session.store_with_id(User::named("su"), &id)?;
            for i in 0..count {
                let name = format!("Typical attachment name_{i}");
                let content = noise(32 * 1024, (count * 1000 + i) as u64);
                // Chunks that don't line up with anything the client or the server buffers.
                session.advanced().attachments().store(
                    &id,
                    &name,
                    chunked(&content, 5_000 + i),
                    Some("application/zip"),
                )?;
                contents.insert(name, content);
            }
            session.save_changes().await?;
        }

        let mut session = store.open_session()?;
        let user = session.load::<User>(&id).await?.expect("stored");
        let names = session.advanced().attachments().names(&user)?;
        assert_eq!(names.len(), count);
        let requests = names
            .iter()
            .map(|attachment| AttachmentRequest::new(&id, &attachment.name))
            .collect::<ravendb_client::Result<Vec<_>>>()?;
        let mut attachments = session.advanced().attachments().get_many(requests).await?;
        let mut read = 0;
        while let Some(attachment) = attachments.next().await? {
            let expected = &contents[&attachment.details.name];
            assert_eq!(attachment.details.size, 32 * 1024);
            assert_eq!(
                attachment.details.content_type.as_deref(),
                Some("application/zip")
            );
            assert!(
                attachment.content == expected[..],
                "{} of {id} differs",
                attachment.details.name
            );
            read += 1;
        }
        assert_eq!(read, count);
    }
    store.close().await;
    Ok(())
}

// --- A large attachment is streamed, not buffered --------------------------------------------

const LARGE_CHUNK: usize = 64 * 1024;
const LARGE_CHUNKS: usize = 512;

/// The byte at `offset` of the large attachment: every chunk differs from its neighbors.
fn large_byte(offset: usize) -> u8 {
    ((offset / LARGE_CHUNK) * 31 + offset % 251) as u8
}

/// A chunk that says when it is dropped, which is when the HTTP client is done with it.
struct TrackedChunk {
    data: Vec<u8>,
    alive: Arc<AtomicUsize>,
}

impl AsRef<[u8]> for TrackedChunk {
    fn as_ref(&self) -> &[u8] {
        &self.data
    }
}

impl Drop for TrackedChunk {
    fn drop(&mut self) {
        self.alive.fetch_sub(self.data.len(), Ordering::SeqCst);
    }
}

/// What a [`large_stream`] saw.
#[derive(Default)]
struct Usage {
    /// The chunks asked for so far.
    asked: AtomicUsize,
    /// The bytes of the chunks handed out and not dropped yet.
    alive: Arc<AtomicUsize>,
    /// The most bytes alive at once.
    peak: AtomicUsize,
}

/// 32 MiB made one chunk at a time, when the chunk is asked for.
fn large_stream(usage: Arc<Usage>) -> impl Stream<Item = io::Result<Bytes>> + Send + 'static {
    stream::iter(0..LARGE_CHUNKS).map(move |index| {
        usage.asked.fetch_add(1, Ordering::SeqCst);
        let start = index * LARGE_CHUNK;
        let data: Vec<u8> = (start..start + LARGE_CHUNK).map(large_byte).collect();
        let alive = usage.alive.fetch_add(data.len(), Ordering::SeqCst) + data.len();
        usage.peak.fetch_max(alive, Ordering::SeqCst);
        Ok(Bytes::from_owner(TrackedChunk {
            data,
            alive: Arc::clone(&usage.alive),
        }))
    })
}

/// A 32 MiB attachment from a stream that makes its chunks on demand: the session doesn't
/// read it when it is stored, and while it is sent only a few chunks exist at a time.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_large_attachment_is_streamed_while_it_is_sent() -> TestResult {
    let total = LARGE_CHUNK * LARGE_CHUNKS;
    let db = database().await?;
    for (encoding, conventions) in compression_conventions() {
        let store = db.store_builder()?.conventions(conventions).initialize()?;
        let id = format!("users/{encoding}");
        let usage = Arc::new(Usage::default());
        let mut session = store.open_session()?;
        session.store_with_id(User::named("su"), &id)?;
        session.advanced().attachments().store(
            &id,
            "large.bin",
            StreamBody::new(large_stream(Arc::clone(&usage))),
            Some("application/octet-stream"),
        )?;
        // Storing reads nothing.
        assert_eq!(usage.asked.load(Ordering::SeqCst), 0, "{encoding}");

        session.save_changes().await?;
        assert_eq!(
            usage.asked.load(Ordering::SeqCst),
            LARGE_CHUNKS,
            "{encoding}"
        );
        assert_eq!(usage.alive.load(Ordering::SeqCst), 0, "{encoding}");
        // Buffered whole, all 32 MiB would have been alive at once.
        let peak = usage.peak.load(Ordering::SeqCst);
        assert!(
            peak <= total / 8,
            "{encoding}: {peak} of {total} bytes were held at once"
        );

        // The session applied the batch result.
        let user = session.load::<User>(&id).await?.expect("tracked");
        let names = session.advanced().attachments().names(&user)?;
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].name, "large.bin");
        assert_eq!(names[0].size, total as i64);

        // Read it back the same way: a chunk at a time.
        let attachment = store
            .operations()
            .send(GetAttachmentOperation::new(&id, "large.bin"))
            .await?
            .expect("stored");
        assert_eq!(attachment.details.size, total as i64);
        let mut offset = 0;
        let mut content = attachment.stream;
        while let Some(chunk) = content.next().await {
            let chunk = chunk?;
            let expected: Vec<u8> = (offset..offset + chunk.len()).map(large_byte).collect();
            assert!(chunk == expected[..], "{encoding}: differs after {offset}");
            offset += chunk.len();
        }
        assert_eq!(offset, total, "{encoding}");
        store.close().await;
    }
    Ok(())
}

// --- Documents and attachments in one batch -------------------------------------------------

/// One `save_changes` with new, changed and deleted documents and with attachments stored
/// from a stream and from memory, deleted and copied.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_batch_mixes_documents_and_attachments() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        let changed = session.store_with_id(User::named("before"), "users/changed")?;
        session.store_with_id(User::named("gone"), "users/deleted")?;
        let mut attachments = session.advanced().attachments();
        attachments.store_for(&changed, "old.txt", "old", Some("text/plain"))?;
        attachments.store_for(&changed, "keep.txt", "keep", Some("text/plain"))?;
        session.save_changes().await?;
    }

    let streamed = noise(300_000, 1);
    // Larger than what the batch copies next to its part headers.
    let in_memory = noise(100_000, 2);
    let mut session = store.open_session()?;
    let changed = session
        .load::<User>("users/changed")
        .await?
        .expect("stored");
    let deleted = session
        .load::<User>("users/deleted")
        .await?
        .expect("stored");
    let created = session.store_with_id(User::named("new"), "users/new")?;
    session.store_with_id(User::named("plain"), "users/plain")?;
    changed.write().name = "after".to_owned();
    session.delete(&deleted)?;
    {
        let mut attachments = session.advanced().attachments();
        attachments.store_for(
            &created,
            "streamed.bin",
            chunked(&streamed, 7_777),
            Some("application/octet-stream"),
        )?;
        attachments.store_for(&created, "memory.bin", in_memory.clone(), None)?;
        attachments.store_for(&created, "small.txt", "small", Some("text/plain"))?;
        attachments.store_stream("users/changed", "new.txt", &b"from a reader"[..], None)?;
        attachments.delete_for(&changed, "old.txt")?;
        attachments.copy("users/changed", "keep.txt", "users/plain", "copy.txt")?;
    }
    session.save_changes().await?;
    assert_eq!(session.advanced().number_of_requests(), 3);

    // The batch results reached the session.
    let mut names: Vec<(String, i64)> = session
        .advanced()
        .attachments()
        .names(&created)?
        .into_iter()
        .map(|attachment| (attachment.name, attachment.size))
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            ("memory.bin".to_owned(), 100_000),
            ("small.txt".to_owned(), 5),
            ("streamed.bin".to_owned(), 300_000),
        ]
    );
    let mut names: Vec<String> = session
        .advanced()
        .attachments()
        .names(&changed)?
        .into_iter()
        .map(|attachment| attachment.name)
        .collect();
    names.sort();
    assert_eq!(names, ["keep.txt", "new.txt"]);

    // And the server has everything, each content with its own attachment.
    let (content_type, content) = content_of(&store, "users/new", "streamed.bin")
        .await?
        .expect("stored");
    assert_eq!(content_type.as_deref(), Some("application/octet-stream"));
    assert!(content == streamed[..]);
    let (_, content) = content_of(&store, "users/new", "memory.bin")
        .await?
        .expect("stored");
    assert!(content == in_memory[..]);
    let (_, content) = content_of(&store, "users/new", "small.txt")
        .await?
        .expect("stored");
    assert_eq!(&content[..], b"small");
    let (_, content) = content_of(&store, "users/changed", "new.txt")
        .await?
        .expect("stored");
    assert_eq!(&content[..], b"from a reader");
    let (_, content) = content_of(&store, "users/plain", "copy.txt")
        .await?
        .expect("copied");
    assert_eq!(&content[..], b"keep");
    assert!(
        content_of(&store, "users/changed", "old.txt")
            .await?
            .is_none()
    );
    let changed = raw(&store, "users/changed").await?.expect("stored");
    assert_eq!(changed["Name"], "after");
    assert!(raw(&store, "users/deleted").await?.is_none());
    assert!(raw(&store, "users/plain").await?.is_some());

    // A later change to a document saves without a conflict and keeps its attachments.
    created.write().name = "renamed".to_owned();
    session.save_changes().await?;
    let created = raw(&store, "users/new").await?.expect("stored");
    assert_eq!(created["Name"], "renamed");
    assert_eq!(
        created["@metadata"]["@attachments"]
            .as_array()
            .map(Vec::len),
        Some(3)
    );
    store.close().await;
    Ok(())
}

/// The batch command itself, with each compression: the attachment parts follow the
/// commands in their order, whatever is between them.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_batch_command_stores_attachments_with_and_without_compression() -> TestResult {
    let db = database().await?;
    for (encoding, conventions) in compression_conventions() {
        let store = db.store_builder()?.conventions(conventions).initialize()?;
        let executor = store.request_executor(None)?;
        let id = format!("users/{encoding}");
        let other = format!("users/{encoding}-other");
        let streamed = noise(200_000, 3);
        let in_memory = noise(50_000, 4);
        let mut seed = PutDocumentCommand::new(
            &other,
            None,
            &json!({ "Name": "to delete", "@metadata": { "@collection": "Users" } }),
        )?;
        executor.execute(&mut seed, None).await?;

        let commands: Vec<Box<dyn CommandData>> = vec![
            Box::new(PutCommandData::new(
                &id,
                None,
                &json!({ "Name": encoding, "@metadata": { "@collection": "Users" } }),
            )?),
            Box::new(PutAttachmentCommandData::new(
                &id,
                "streamed.bin",
                chunked(&streamed, 10_000),
                Some("application/octet-stream"),
                None,
            )?),
            Box::new(DeleteCommandData::new(&other, None)),
            Box::new(PutAttachmentCommandData::new(
                &id,
                "memory.bin",
                in_memory.clone(),
                None,
                None,
            )?),
            Box::new(PutAttachmentCommandData::new(
                &id,
                "empty.bin",
                "",
                None,
                None,
            )?),
            Box::new(PutAttachmentCommandData::new(
                &id,
                "text.txt",
                StreamBody::from_reader(&b"from a reader"[..]),
                Some("text/plain"),
                None,
            )?),
        ];
        // The executor's conventions, as the session passes its own.
        let mut batch = SingleNodeBatchCommand::new(executor.conventions(), commands);
        executor.execute(&mut batch, None).await?;
        let result = batch.into_result();
        let types: Vec<&str> = result
            .results
            .iter()
            .map(|r| r["Type"].as_str().unwrap_or_default())
            .collect();
        assert_eq!(
            types,
            [
                "PUT",
                "AttachmentPUT",
                "DELETE",
                "AttachmentPUT",
                "AttachmentPUT",
                "AttachmentPUT"
            ],
            "{encoding}"
        );
        let sizes: Vec<Option<i64>> = result.results.iter().map(|r| r["Size"].as_i64()).collect();
        assert_eq!(
            sizes,
            [None, Some(200_000), None, Some(50_000), Some(0), Some(13)],
            "{encoding}"
        );

        let (_, content) = content_of(&store, &id, "streamed.bin")
            .await?
            .expect("stored");
        assert!(content == streamed[..], "{encoding}");
        let (_, content) = content_of(&store, &id, "memory.bin")
            .await?
            .expect("stored");
        assert!(content == in_memory[..], "{encoding}");
        let (_, content) = content_of(&store, &id, "empty.bin").await?.expect("stored");
        assert!(content.is_empty(), "{encoding}");
        let (content_type, content) = content_of(&store, &id, "text.txt").await?.expect("stored");
        assert_eq!(content_type.as_deref(), Some("text/plain"), "{encoding}");
        assert_eq!(&content[..], b"from a reader", "{encoding}");
        assert!(raw(&store, &other).await?.is_none(), "{encoding}");
        store.close().await;
    }
    Ok(())
}

// --- A stream is read once ------------------------------------------------------------------------

/// A stream goes to one attachment, once.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_stream_that_was_already_used_is_refused() -> TestResult {
    let db = database().await?;
    let store = db.store()?;

    // One stream for two attachments: the batch is refused before anything is sent.
    let shared = chunked(b"shared", 3);
    let mut session = store.open_session()?;
    session.store_with_id(User::named("su"), "users/1")?;
    let mut attachments = session.advanced().attachments();
    attachments.store("users/1", "a.txt", shared.clone(), None)?;
    attachments.store("users/1", "b.txt", shared.clone(), None)?;
    let error = session.save_changes().await.unwrap_err();
    assert!(is_stream_reuse(&error), "{error:?}");
    assert!(!shared.is_consumed());
    assert!(raw(&store, "users/1").await?.is_none());

    // The same goes for the batch command.
    let executor = store.request_executor(None)?;
    let commands: Vec<Box<dyn CommandData>> = vec![
        Box::new(PutCommandData::new(
            "users/1",
            None,
            &json!({ "Name": "su" }),
        )?),
        Box::new(PutAttachmentCommandData::new(
            "users/1",
            "a.txt",
            shared.clone(),
            None,
            None,
        )?),
        Box::new(PutAttachmentCommandData::new(
            "users/1",
            "b.txt",
            shared.clone(),
            None,
            None,
        )?),
    ];
    let mut batch = SingleNodeBatchCommand::new(executor.conventions(), commands);
    let error = executor.execute(&mut batch, None).await.unwrap_err();
    assert!(is_stream_reuse(&error), "{error:?}");
    assert!(raw(&store, "users/1").await?.is_none());

    // Once a save sent the stream, it can't be stored again: not in this session...
    let mut session = store.open_session()?;
    session.store_with_id(User::named("su"), "users/1")?;
    session
        .advanced()
        .attachments()
        .store("users/1", "a.txt", shared.clone(), None)?;
    session.save_changes().await?;
    assert!(shared.is_consumed());
    let error = session
        .advanced()
        .attachments()
        .store("users/1", "b.txt", shared.clone(), None)
        .unwrap_err();
    assert!(is_stream_reuse(&error), "{error:?}");
    // ...nor in a command.
    let error =
        PutAttachmentCommandData::new("users/1", "b.txt", shared.clone(), None, None).unwrap_err();
    assert!(is_stream_reuse(&error), "{error:?}");
    // The session is still usable, and the attachment is what the stream held.
    session
        .advanced()
        .attachments()
        .store("users/1", "b.txt", "bytes", None)?;
    session.save_changes().await?;
    let (_, content) = content_of(&store, "users/1", "a.txt")
        .await?
        .expect("stored");
    assert_eq!(&content[..], b"shared");
    let (_, content) = content_of(&store, "users/1", "b.txt")
        .await?
        .expect("stored");
    assert_eq!(&content[..], b"bytes");
    store.close().await;
    Ok(())
}

/// A save that the server refuses keeps its commands in the session. Saving again sends
/// bytes again, but a stream the first save sent is gone: the second save fails with a
/// clear error instead of storing an empty or truncated attachment.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_failed_save_cannot_send_a_stream_again() -> TestResult {
    let db = database().await?;
    let store = db.store()?;

    // An attachment for a document that doesn't exist: the server reads the batch, then
    // refuses it.
    let content = chunked(&noise(50_000, 5), 4_096);
    let mut session = store.open_session()?;
    session
        .advanced()
        .attachments()
        .store("users/missing", "a.bin", content.clone(), None)?;
    let refused = session.save_changes().await.unwrap_err();
    assert!(!is_stream_reuse(&refused), "{refused:?}");
    assert!(content.is_consumed());
    assert_eq!(session.advanced().deferred_commands_count(), 1);

    // Even with the document there now, the stream can't be read again.
    {
        let mut other = store.open_session()?;
        other.store_with_id(User::named("late"), "users/missing")?;
        other.save_changes().await?;
    }
    let error = session.save_changes().await.unwrap_err();
    assert!(is_stream_reuse(&error), "{error:?}");
    assert!(
        error.to_string().contains("survive a failover"),
        "the error says what to do: {error}"
    );
    assert!(
        content_of(&store, "users/missing", "a.bin")
            .await?
            .is_none()
    );

    // Bytes are sent again.
    let mut session = store.open_session()?;
    session
        .advanced()
        .attachments()
        .store("users/absent", "a.bin", vec![1u8, 2, 3], None)?;
    let refused = session.save_changes().await.unwrap_err();
    assert!(!is_stream_reuse(&refused), "{refused:?}");
    {
        let mut other = store.open_session()?;
        other.store_with_id(User::named("late"), "users/absent")?;
        other.save_changes().await?;
    }
    session.save_changes().await?;
    let (_, stored) = content_of(&store, "users/absent", "a.bin")
        .await?
        .expect("stored");
    assert_eq!(&stored[..], [1, 2, 3]);
    store.close().await;
    Ok(())
}

// --- What goes over the wire ----------------------------------------------------------------

/// An HTTP request as a socket received it.
#[derive(Debug, Clone)]
struct Received {
    method: String,
    path: String,
    /// Header names in lower case.
    headers: HashMap<String, String>,
    /// The body, with a chunked transfer decoded.
    body: Vec<u8>,
}

/// What a [`FakeNode`] answers.
enum Reply {
    /// A JSON response.
    Json(u16, String),
    /// No response: the connection is closed after the request was read.
    HangUp,
}

/// A local HTTP/1.1 server that records the requests it gets, standing in for a node.
struct FakeNode {
    url: String,
    received: Arc<Mutex<Vec<Received>>>,
    task: tokio::task::JoinHandle<()>,
}

impl FakeNode {
    async fn start<F>(reply: F) -> io::Result<Self>
    where
        F: Fn(&Received) -> Reply + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}", listener.local_addr()?);
        let received = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::clone(&received);
        let reply = Arc::new(reply);
        let task = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let requests = Arc::clone(&requests);
                let reply = Arc::clone(&reply);
                tokio::spawn(async move {
                    let _ = serve(socket, &requests, &*reply).await;
                });
            }
        });
        Ok(Self {
            url,
            received,
            task,
        })
    }

    /// The requests to paths starting with `prefix`.
    fn requests_to(&self, prefix: &str) -> Vec<Received> {
        self.received
            .lock()
            .unwrap()
            .iter()
            .filter(|request| request.path.starts_with(prefix))
            .cloned()
            .collect()
    }
}

impl Drop for FakeNode {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Reads one request, answers it and closes the connection.
async fn serve(
    socket: TcpStream,
    requests: &Mutex<Vec<Received>>,
    reply: &(dyn Fn(&Received) -> Reply + Send + Sync),
) -> io::Result<()> {
    let mut socket = BufReader::new(socket);
    let mut line = String::new();
    socket.read_line(&mut line).await?;
    let mut request_line = line.split_whitespace();
    let method = request_line.next().unwrap_or_default().to_owned();
    let path = request_line.next().unwrap_or_default().to_owned();
    let mut headers = HashMap::new();
    loop {
        line.clear();
        socket.read_line(&mut line).await?;
        let Some((name, value)) = line.trim_end().split_once(':') else {
            break;
        };
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    let mut body = Vec::new();
    if headers.get("transfer-encoding").map(String::as_str) == Some("chunked") {
        loop {
            line.clear();
            socket.read_line(&mut line).await?;
            let size = usize::from_str_radix(line.trim(), 16).map_err(io::Error::other)?;
            let mut chunk = vec![0; size + 2];
            socket.read_exact(&mut chunk).await?;
            if size == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..size]);
        }
    } else if let Some(length) = headers.get("content-length") {
        body.resize(length.parse().map_err(io::Error::other)?, 0);
        socket.read_exact(&mut body).await?;
    }
    let received = Received {
        method,
        path,
        headers,
        body,
    };
    let reply = reply(&received);
    requests.lock().unwrap().push(received);
    if let Reply::Json(status, json) = reply {
        let response = format!(
            "HTTP/1.1 {status} OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
            json.len()
        );
        socket.get_mut().write_all(response.as_bytes()).await?;
        socket.get_mut().shutdown().await?;
    }
    Ok(())
}

/// The parts of a multipart body: each part's header lines and its content.
fn parts(body: &[u8], boundary: &str) -> Vec<(Vec<String>, Vec<u8>)> {
    let find = |haystack: &[u8], needle: &[u8], from: usize| {
        haystack[from..]
            .windows(needle.len())
            .position(|window| window == needle)
            .map(|position| position + from)
    };
    let first = format!("--{boundary}\r\n");
    let divider = format!("\r\n--{boundary}\r\n");
    let last = format!("\r\n--{boundary}--\r\n");
    assert!(
        body.starts_with(first.as_bytes()),
        "the body starts with a boundary"
    );
    assert!(
        body.ends_with(last.as_bytes()),
        "the body ends with the last boundary"
    );
    let mut parts = Vec::new();
    let mut start = first.len();
    let end = body.len() - last.len();
    loop {
        let stop = find(&body[..end], divider.as_bytes(), start).unwrap_or(end);
        let part = &body[start..stop];
        let headers_end = if part.starts_with(b"\r\n") {
            0
        } else {
            find(part, b"\r\n\r\n", 0).expect("the end of the part's headers") + 2
        };
        let headers = String::from_utf8(part[..headers_end].to_vec())
            .expect("text headers")
            .lines()
            .map(str::to_owned)
            .collect();
        parts.push((headers, part[headers_end + 2..].to_vec()));
        if stop == end {
            return parts;
        }
        start = stop + divider.len();
    }
}

fn decompress(encoding: &str, compressed: &[u8]) -> Vec<u8> {
    match encoding {
        "gzip" => {
            let mut plain = Vec::new();
            io::Read::read_to_end(&mut flate2::read::GzDecoder::new(compressed), &mut plain)
                .expect("gzip");
            plain
        }
        "zstd" => zstd::stream::decode_all(compressed).expect("zstd"),
        _ => compressed.to_vec(),
    }
}

/// The request a batch with attachments makes, read from the socket: a chunked
/// `multipart/mixed` body whose first part is the commands, compressed as the conventions
/// say and naming its encoding, followed by the attachments byte for byte.
#[tokio::test]
async fn sends_attachments_as_a_multipart_body_with_byte_exact_parts() -> TestResult {
    let binary: Vec<u8> = (0..=255).collect();
    let streamed = b"streamed attachment";
    for (encoding, conventions) in compression_conventions() {
        let node = FakeNode::start(|_| {
            Reply::Json(
                201,
                r#"{"Results":[{"Type":"AttachmentPUT"},{"Type":"AttachmentPUT"}]}"#.to_owned(),
            )
        })
        .await?;
        let executor = RequestExecutor::create_for_single_node_without_configuration_updates(
            &node.url,
            "db",
            None,
            conventions.clone(),
        )?;
        let commands: Vec<Box<dyn CommandData>> = vec![
            Box::new(PutAttachmentCommandData::new(
                "users/1",
                "binary",
                binary.clone(),
                Some("application/octet-stream"),
                None,
            )?),
            Box::new(PutAttachmentCommandData::new(
                "users/1",
                "stream",
                StreamBody::new(stream::iter([
                    Ok(Bytes::from_static(&streamed[..8])),
                    Ok(Bytes::from_static(&streamed[8..])),
                ])),
                Some("text/plain"),
                None,
            )?),
        ];
        let mut batch = SingleNodeBatchCommand::new(&conventions, commands);
        executor.execute(&mut batch, None).await?;
        assert_eq!(batch.into_result().results.len(), 2);

        let requests = node.requests_to("/databases/db/bulk_docs");
        assert_eq!(requests.len(), 1, "{encoding}");
        let request = &requests[0];
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/databases/db/bulk_docs?");
        // Sent in chunks, as C# sends it: the length isn't known up front.
        assert_eq!(request.headers["transfer-encoding"], "chunked");
        assert!(!request.headers.contains_key("content-length"));
        // The request isn't compressed: only its first part is.
        assert!(
            !request.headers.contains_key("content-encoding"),
            "{encoding}"
        );
        let boundary = request.headers["content-type"]
            .strip_prefix("multipart/mixed; boundary=\"")
            .and_then(|rest| rest.strip_suffix('"'))
            .expect("a multipart/mixed request")
            .to_owned();

        let parts = parts(&request.body, &boundary);
        assert_eq!(parts.len(), 3, "{encoding}");
        let (headers, commands) = &parts[0];
        if encoding == "none" {
            assert!(headers.is_empty(), "{headers:?}");
        } else {
            assert_eq!(headers, &[format!("Content-Encoding: {encoding}")]);
        }
        assert_eq!(
            String::from_utf8(decompress(encoding, commands))?,
            r#"{"Commands":[{"Id":"users/1","Name":"binary","ContentType":"application/octet-stream","ChangeVector":null,"Type":"AttachmentPUT","FromEtl":false,"RemoteParameters":null,"Hash":null},{"Id":"users/1","Name":"stream","ContentType":"text/plain","ChangeVector":null,"Type":"AttachmentPUT","FromEtl":false,"RemoteParameters":null,"Hash":null}]}"#,
            "{encoding}"
        );
        for (index, expected) in [&binary[..], &streamed[..]].into_iter().enumerate() {
            let (headers, content) = &parts[index + 1];
            assert_eq!(headers, &["Command-Type: AttachmentStream"], "{encoding}");
            assert!(content == expected, "{encoding}: attachment {index}");
        }
        executor.close();
    }
    Ok(())
}

// --- Failover -----------------------------------------------------------------------------------

/// A topology response naming these node URLs, in order.
fn topology(database: &str, urls: &[&str]) -> String {
    let nodes: Vec<Value> = urls
        .iter()
        .zip(["A", "B", "C"])
        .map(|(url, tag)| {
            json!({ "Url": url, "ClusterTag": tag, "Database": database, "ServerRole": "Member" })
        })
        .collect();
    json!({ "Etag": 1_000_000, "Nodes": nodes, "Promotables": [] }).to_string()
}

/// The URL of a local port nothing listens on.
async fn closed_port() -> io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    Ok(format!("http://{}", listener.local_addr()?))
}

/// C# rewinds a seekable stream for the next node. Here a batch fails over as long as its
/// stream wasn't read (the first node is down), and fails with a clear error once it was
/// (the first node took the request and went away), where bytes are sent again.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_batch_with_a_stream_fails_over_until_the_stream_was_read() -> TestResult {
    let db = database().await?;
    if db.server().tls().is_some() {
        // The stand-in for the first node speaks plain HTTP.
        return Ok(());
    }
    let real = db.server_url().to_owned();
    let name = db.name().to_owned();
    let content = noise(100_000, 6);

    // The first node of the topology is down: nothing of the body is read for it, so the
    // same stream goes to the second node.
    {
        let down = closed_port().await?;
        let nodes = topology(&name, &[&down, &real]);
        let cluster = FakeNode::start(move |request| {
            if request.path.starts_with("/topology") {
                Reply::Json(200, nodes.clone())
            } else {
                Reply::Json(404, "{}".to_owned())
            }
        })
        .await?;
        let store = DocumentStore::builder()
            .urls([cluster.url.as_str()])
            .database(&name)
            .initialize()?;
        let body = chunked(&content, 8_192);
        let mut session = store.open_session()?;
        session.store_with_id(User::named("su"), "users/down")?;
        session
            .advanced()
            .attachments()
            .store("users/down", "a.bin", body.clone(), None)?;
        session.save_changes().await?;
        assert!(body.is_consumed());
        store.close().await;

        let (_, stored) = content_of(&db.store()?, "users/down", "a.bin")
            .await?
            .expect("stored on the second node");
        assert!(stored == content[..]);
    }

    // The first node reads the whole request and hangs up.
    let nodes = Arc::new(Mutex::new(String::new()));
    let answer = Arc::clone(&nodes);
    let first = FakeNode::start(move |request| {
        if request.path.starts_with("/topology") {
            Reply::Json(200, answer.lock().unwrap().clone())
        } else if request.path.contains("/bulk_docs") {
            Reply::HangUp
        } else {
            Reply::Json(404, "{}".to_owned())
        }
    })
    .await?;
    *nodes.lock().unwrap() = topology(&name, &[&first.url, &real]);

    // With a stream, the batch can't go to the second node.
    {
        let store = DocumentStore::builder()
            .urls([first.url.as_str()])
            .database(&name)
            .initialize()?;
        let body = chunked(&content, 8_192);
        let mut session = store.open_session()?;
        session.store_with_id(User::named("su"), "users/stream")?;
        session
            .advanced()
            .attachments()
            .store("users/stream", "a.bin", body.clone(), None)?;
        let error = session.save_changes().await.unwrap_err();
        assert!(is_stream_reuse(&error), "{error:?}");
        assert!(body.is_consumed());
        store.close().await;

        // The first node got all of it; the second node nothing.
        let sent = first.requests_to(&format!("/databases/{name}/bulk_docs"));
        assert_eq!(sent.len(), 1);
        assert!(
            sent[0]
                .body
                .windows(content.len())
                .any(|window| window == &content[..]),
            "the first node received the attachment"
        );
        assert!(raw(&db.store()?, "users/stream").await?.is_none());
    }

    // With bytes, it does.
    {
        let store = DocumentStore::builder()
            .urls([first.url.as_str()])
            .database(&name)
            .initialize()?;
        let mut session = store.open_session()?;
        session.store_with_id(User::named("su"), "users/bytes")?;
        session
            .advanced()
            .attachments()
            .store("users/bytes", "a.bin", content.clone(), None)?;
        session.save_changes().await?;
        store.close().await;

        assert_eq!(
            first
                .requests_to(&format!("/databases/{name}/bulk_docs"))
                .len(),
            2
        );
        let (_, stored) = content_of(&db.store()?, "users/bytes", "a.bin")
            .await?
            .expect("stored on the second node");
        assert!(stored == content[..]);
    }
    Ok(())
}
