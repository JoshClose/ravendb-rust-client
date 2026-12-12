//! Attachment operations against a live server.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/Attachments/AttachmentsCrud.ts`
//! ("put attachments", "delete attachments", "put and delete attachments with the same
//! stream also test big streams", "put same attachment twice different content type"),
//! `test/Ported/Attachments/AttachmentsStreamTest.ts` ("can get attachments with JSON special
//! characters in names", "can send non existing list of attachments", "can get list of
//! different attachments and read") and `test/Ported/Attachments/AttachmentsRevisionsTest.ts`
//! ("attachment revision"). Documents are written with raw commands until the session exists;
//! revisions are configured through the server endpoint until `ConfigureRevisionsOperation`
//! is ported.

// Without `licensed-tests`, the imports and helpers only the licensed tests use are unused.
#![cfg_attr(not(feature = "licensed-tests"), allow(unused_imports, dead_code))]

use ravendb_client::documents::attachments::AttachmentType;
use ravendb_client::documents::commands::{
    DeleteDocumentCommand, GetDocumentsCommand, HeadAttachmentCommand, PutDocumentCommand,
};
use ravendb_client::documents::operations::GetStatisticsOperation;
use ravendb_client::documents::operations::attachments::{
    AttachmentRequest, DeleteAttachmentOperation, GetAttachmentOperation, GetAttachmentsOperation,
    PutAttachmentCommand, PutAttachmentOperation,
};
use ravendb_client::http::{RavenRequest, RequestBody, ServerNode, StreamBody};
use ravendb_client::prelude::*;
use ravendb_client::util::escape_data_string;
use serde_json::{Value, json};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

const HASH_123: &str = "EcDnm3HDl2zNDALRMQ4lFsCO3J2Lb1fM1oDWOk2Octo=";
const HASH_10_TO_50: &str = "igkD5aEdkdAsAB/VpYm1uFlfZIP9M2LSUsD6f6RVW9U=";
const HASH_12345: &str = "Arg5SgIJzdjSTeY6LYtQHlyNiTPmvBLHbr/Cypggeco=";

/// `count` bytes 1, 2, 3, … wrapping at 256, as the Node.js tests build them.
fn bytes_from_1(count: usize) -> Vec<u8> {
    (0..count).map(|i| ((i + 1) & 0xFF) as u8).collect()
}

async fn put_user(store: &DocumentStore, id: &str, name: &str) -> Result<()> {
    let mut command = PutDocumentCommand::new(
        id,
        None,
        &json!({ "name": name, "@metadata": { "@collection": "Users" } }),
    )?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
}

async fn metadata(store: &DocumentStore, id: &str) -> Result<Value> {
    let mut command = GetDocumentsCommand::new(id);
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    let result = command.into_result().expect("the document");
    Ok(result.results[0]["@metadata"].clone())
}

async fn attachment_names(store: &DocumentStore, id: &str) -> Result<Vec<String>> {
    let metadata = metadata(store, id).await?;
    Ok(metadata["@attachments"]
        .as_array()
        .map(|attachments| {
            attachments
                .iter()
                .map(|a| a["Name"].as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default())
}

/// Reads an attachment whole: its details and content.
async fn get(
    store: &DocumentStore,
    id: &str,
    name: &str,
) -> Result<
    Option<(
        ravendb_client::documents::operations::attachments::AttachmentDetails,
        Vec<u8>,
    )>,
> {
    let Some(result) = store
        .operations()
        .send(GetAttachmentOperation::new(id, name))
        .await?
    else {
        return Ok(None);
    };
    let content = result.stream.bytes().await?;
    Ok(Some((result.details, content.to_vec())))
}

async fn assert_attachment_count(
    store: &DocumentStore,
    unique: i64,
    total: i64,
    documents: i64,
) -> Result<()> {
    let statistics = store
        .maintenance()
        .send(GetStatisticsOperation::new())
        .await?;
    assert_eq!(statistics.count_of_documents, documents);
    assert_eq!(statistics.count_of_attachments, total);
    assert_eq!(statistics.count_of_unique_attachments, unique);
    Ok(())
}

/// A JSON request to a server endpoint that has no ported operation yet.
struct RawJson {
    method: http::Method,
    path: String,
    body: Option<Value>,
    raft_id: Option<String>,
    result: Option<Value>,
}

impl RavenCommand for RawJson {
    type Result = Value;

    fn is_read_request(&self) -> bool {
        self.method == http::Method::GET
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut request = RavenRequest::new(
            self.method.clone(),
            format!("{}/databases/{}{}", node.url, node.database, self.path),
        );
        if let Some(body) = &self.body {
            request = request.with_body(RequestBody::json(body)?);
        }
        Ok(request)
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = response.and_then(|r| serde_json::from_slice(r).ok());
        Ok(())
    }

    fn into_result(self) -> Value {
        self.result.unwrap_or(Value::Null)
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        self.raft_id.as_deref()
    }
}

async fn raw(store: &DocumentStore, mut command: RawJson) -> Result<Value> {
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(command.into_result())
}

/// Keeps revisions of every collection (C#'s `ConfigureRevisionsOperation`).
async fn enable_revisions(store: &DocumentStore) -> Result<()> {
    raw(
        store,
        RawJson {
            method: http::Method::POST,
            path: "/admin/revisions/config".to_owned(),
            body: Some(json!({
                "Default": { "Disabled": false, "MinimumRevisionsToKeep": 5 },
                "Collections": {}
            })),
            raft_id: Some(format!("attachments-test-{}", std::process::id())),
            result: None,
        },
    )
    .await?;
    Ok(())
}

/// The change vectors of a document's revisions, newest first.
async fn revision_change_vectors(store: &DocumentStore, id: &str) -> Result<Vec<String>> {
    let revisions = raw(
        store,
        RawJson {
            method: http::Method::GET,
            path: format!("/revisions?id={}", escape_data_string(id)),
            body: None,
            raft_id: None,
            result: None,
        },
    )
    .await?;
    Ok(revisions["Results"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            r["@metadata"]["@change-vector"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn put_attachments() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1", "Fitzchak").await?;

    let names = [
        "profile.png",
        "background-photo.jpg",
        "fileNAME_#$1^%_בעברית.txt",
    ];
    let expected: [(&[u8], Option<&str>, &str); 3] = [
        (&[1, 2, 3], Some("image/png"), HASH_123),
        (&[10, 20, 30, 40, 50], Some("ImGgE/jPeG"), HASH_10_TO_50),
        (&[1, 2, 3, 4, 5], None, HASH_12345),
    ];
    for (name, (content, content_type, hash)) in names.iter().zip(expected) {
        let mut operation = PutAttachmentOperation::new("users/1", *name, content.to_vec());
        if let Some(content_type) = content_type {
            operation = operation.content_type(content_type);
        }
        let details = store.operations().send(operation).await?;
        assert!(details.change_vector.starts_with("A:"));
        assert_eq!(details.name, *name);
        assert_eq!(details.document_id, "users/1");
        assert_eq!(
            details.content_type.as_deref(),
            Some(content_type.unwrap_or(""))
        );
        assert_eq!(details.hash, hash);
        assert_eq!(details.size, content.len() as i64);
    }

    let metadata = metadata(&store, "users/1").await?;
    assert_eq!(metadata["@flags"], "HasAttachments");
    // The metadata lists them by name.
    assert_eq!(
        attachment_names(&store, "users/1").await?,
        [names[1], names[2], names[0]]
    );
    assert_attachment_count(&store, 3, 3, 1).await?;

    for (name, (content, content_type, hash)) in names.iter().zip(expected) {
        let (details, read) = get(&store, "users/1", name).await?.expect("the attachment");
        assert_eq!(details.name, *name);
        assert_eq!(details.document_id, "users/1");
        assert_eq!(read, content);
        assert_eq!(details.hash, hash);
        assert_eq!(details.size, content.len() as i64);
        assert!(details.change_vector.starts_with("A:"));
        if let Some(content_type) = content_type {
            assert_eq!(details.content_type.as_deref(), Some(content_type));
        }
    }

    assert!(get(&store, "users/1", "not-there").await?.is_none());
    assert!(get(&store, "users/2", "profile.png").await?.is_none());
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn put_from_a_stream_and_read_a_big_attachment() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1", "Fitzchak").await?;

    let content = bytes_from_1(999 * 1024);
    let body = StreamBody::from_reader(std::io::Cursor::new(content.clone()));
    let details = store
        .operations()
        .send(
            PutAttachmentOperation::new("users/1", "big-file", body.clone())
                .content_type("image/png"),
        )
        .await?;
    assert_eq!(details.size, content.len() as i64);
    assert_eq!(details.hash, "zKHiLyLNRBZti9DYbzuqZ/EDWAFMgOXB+SwKvjPAINk=");

    // A stream is sent once.
    let error = store
        .operations()
        .send(PutAttachmentOperation::new("users/1", "again", body))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");

    // Read it as an AsyncRead, in chunks.
    let result = store
        .operations()
        .send(GetAttachmentOperation::new("users/1", "big-file"))
        .await?
        .expect("the attachment");
    assert_eq!(result.details.size, content.len() as i64);
    assert_eq!(result.details.content_type.as_deref(), Some("image/png"));
    let mut stream = result.stream;
    let mut read = Vec::new();
    let mut buffer = vec![0; 10_000];
    loop {
        let mut buf = tokio::io::ReadBuf::new(&mut buffer);
        std::future::poll_fn(|cx| {
            tokio::io::AsyncRead::poll_read(std::pin::Pin::new(&mut stream), cx, &mut buf)
        })
        .await?;
        if buf.filled().is_empty() {
            break;
        }
        read.extend_from_slice(buf.filled());
    }
    assert!(read == content);

    // An attachment left unread doesn't block the next request.
    let unread = store
        .operations()
        .send(GetAttachmentOperation::new("users/1", "big-file"))
        .await?;
    drop(unread);
    assert_attachment_count(&store, 1, 1, 1).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn delete_attachments() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1", "Fitzchak").await?;
    for i in 1..=3 {
        store
            .operations()
            .send(
                PutAttachmentOperation::new("users/1", format!("file{i}"), bytes_from_1(3 * i))
                    .content_type("image/png"),
            )
            .await?;
    }
    assert_attachment_count(&store, 3, 3, 1).await?;

    store
        .operations()
        .send(DeleteAttachmentOperation::new("users/1", "file2"))
        .await?;
    assert_attachment_count(&store, 2, 2, 1).await?;
    assert_eq!(
        attachment_names(&store, "users/1").await?,
        ["file1", "file3"]
    );
    let (details, content) = get(&store, "users/1", "file3").await?.expect("file3");
    assert_eq!(details.hash, "NRQuixiqj+xvEokF6MdQq1u+uH1dk/gk2PLChJQ58Vo=");
    assert_eq!(content, [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert!(get(&store, "users/1", "file2").await?.is_none());

    // Deleting one that doesn't exist succeeds.
    store
        .operations()
        .send(DeleteAttachmentOperation::new("users/1", "file2"))
        .await?;

    // With a change vector that doesn't match, the delete fails.
    let error = store
        .operations()
        .send(
            DeleteAttachmentOperation::new("users/1", "file1")
                .change_vector("A:999-xxxxxxxxxxxxxxxxxxxxxx"),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Concurrency { .. }), "{error}");
    store
        .operations()
        .send(
            DeleteAttachmentOperation::new("users/1", "file1")
                .change_vector(details_of(&store, "file1").await?),
        )
        .await?;
    assert_eq!(attachment_names(&store, "users/1").await?, ["file3"]);

    let mut delete = DeleteDocumentCommand::new("users/1", None);
    store
        .request_executor(None)?
        .execute(&mut delete, None)
        .await?;
    assert_attachment_count(&store, 0, 0, 0).await?;
    Ok(())
}

async fn details_of(store: &DocumentStore, name: &str) -> Result<String> {
    Ok(get(store, "users/1", name)
        .await?
        .expect("the attachment")
        .0
        .change_vector)
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn overwrite_with_another_content_type_and_a_change_vector() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1", "Fitzchak").await?;

    let first = store
        .operations()
        .send(
            PutAttachmentOperation::new("users/1", "Profile", &[1, 2, 3]).content_type("image/png"),
        )
        .await?;
    let second = store
        .operations()
        .send(
            PutAttachmentOperation::new("users/1", "Profile", &[1, 2, 3])
                .content_type("image/jpeg")
                .change_vector(first.change_vector.clone()),
        )
        .await?;
    assert_eq!(second.content_type.as_deref(), Some("image/jpeg"));
    assert_eq!(second.hash, HASH_123);
    assert_ne!(second.change_vector, first.change_vector);
    assert_attachment_count(&store, 1, 1, 1).await?;

    // The first change vector is stale now.
    let error = store
        .operations()
        .send(
            PutAttachmentOperation::new("users/1", "Profile", &[1, 2, 3, 4, 5])
                .change_vector(first.change_vector),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Concurrency { .. }), "{error}");

    // Names are compared without regard to case: this replaces "Profile".
    let renamed = store
        .operations()
        .send(PutAttachmentOperation::new(
            "users/1",
            "PROFILE",
            &[1, 2, 3],
        ))
        .await?;
    assert_eq!(renamed.name, "PROFILE");
    assert_eq!(attachment_names(&store, "users/1").await?, ["PROFILE"]);

    // The document must exist.
    let error = store
        .operations()
        .send(PutAttachmentOperation::new(
            "users/404",
            "Profile",
            &[1, 2, 3],
        ))
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::DocumentDoesNotExist { .. }),
        "{error}"
    );

    // The raw command works the same.
    let mut command =
        PutAttachmentCommand::new("users/1", "Profile", vec![1, 2, 3, 4, 5], None, None)?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    assert_eq!(command.into_result().hash, HASH_12345);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn head_attachment() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1", "Fitzchak").await?;
    let details = store
        .operations()
        .send(PutAttachmentOperation::new("users/1", "a.txt", "abc"))
        .await?;
    let executor = store.request_executor(None)?;

    let mut head = HeadAttachmentCommand::new("users/1", "a.txt", None)?;
    executor.execute(&mut head, None).await?;
    assert_eq!(head.into_result(), Some(details.change_vector.clone()));

    let mut head = HeadAttachmentCommand::new("users/1", "a.txt", Some("A:1-other"))?;
    executor.execute(&mut head, None).await?;
    assert_eq!(head.into_result(), Some(details.change_vector.clone()));

    // As in C#, a matching change vector gets 304, which the request executor turns into
    // `None` (there is nothing cached for the URL).
    let mut head = HeadAttachmentCommand::new("users/1", "a.txt", Some(&details.change_vector))?;
    executor.execute(&mut head, None).await?;
    assert_eq!(head.into_result(), None);

    for (id, name) in [("users/1", "missing.txt"), ("users/2", "a.txt")] {
        let mut head = HeadAttachmentCommand::new(id, name, None)?;
        executor.execute(&mut head, None).await?;
        assert_eq!(head.into_result(), None);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn get_attachments_in_one_request() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1", "su").await?;

    let attachments: Vec<(&str, Vec<u8>)> = vec![
        ("quote\"brace}{bracket][back\\slash.bin", bytes_from_1(100)),
        ("fileNAME_#$1^%_בעברית.txt", bytes_from_1(200)),
        ("}", vec![7]),
        ("empty", Vec::new()),
        ("big", bytes_from_1(256 * 1024 + 3)),
    ];
    for (name, content) in &attachments {
        store
            .operations()
            .send(
                PutAttachmentOperation::new("users/1", *name, content.clone())
                    .content_type("application/zip"),
            )
            .await?;
    }

    let requests = attachments
        .iter()
        .map(|(name, _)| AttachmentRequest::new("users/1", *name))
        .collect::<Result<Vec<_>>>()?;
    let mut result = store
        .operations()
        .send(GetAttachmentsOperation::new(requests))
        .await?;
    assert_eq!(result.attachments().len(), attachments.len());
    let mut read = Vec::new();
    while let Some(attachment) = result.next().await? {
        assert_eq!(attachment.details.document_id, "users/1");
        assert_eq!(
            attachment.details.content_type.as_deref(),
            Some("application/zip")
        );
        assert_eq!(attachment.details.size, attachment.content.len() as i64);
        assert!(!attachment.details.hash.is_empty());
        assert!(!attachment.details.change_vector.is_empty());
        read.push((attachment.details.name, attachment.content.to_vec()));
    }
    let expected: Vec<(String, Vec<u8>)> = attachments
        .iter()
        .map(|(name, content)| (name.to_string(), content.clone()))
        .collect();
    assert_eq!(read, expected);

    // Missing attachments are left out.
    let mut result = store
        .operations()
        .send(GetAttachmentsOperation::new([
            AttachmentRequest::new("users/1", "1")?,
            AttachmentRequest::new("users/1", "}")?,
            AttachmentRequest::new("users/2", "1")?,
        ]))
        .await?;
    let first = result.next().await?.expect("one attachment");
    assert_eq!(first.details.name, "}");
    assert_eq!(&first.content[..], [7]);
    assert!(result.next().await?.is_none());

    let mut result = store
        .operations()
        .send(GetAttachmentsOperation::new([]))
        .await?;
    assert!(result.next().await?.is_none());

    // Stopping early leaves nothing behind.
    let mut result = store
        .operations()
        .send(GetAttachmentsOperation::new([
            AttachmentRequest::new("users/1", "big")?,
            AttachmentRequest::new("users/1", "}")?,
        ]))
        .await?;
    assert_eq!(
        result.next().await?.expect("big").content.len(),
        256 * 1024 + 3
    );
    drop(result);
    assert_attachment_count(&store, 5, 5, 1).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn get_part_of_an_attachment() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_user(&store, "users/1", "Fitzchak").await?;
    let content: Vec<u8> = (0..20).collect();
    store
        .operations()
        .send(PutAttachmentOperation::new(
            "users/1",
            "a.bin",
            content.clone(),
        ))
        .await?;

    let read = |from: Option<u64>, to: Option<u64>| {
        let store = &store;
        async move {
            let result = store
                .operations()
                .send(GetAttachmentOperation::new("users/1", "a.bin").range(from, to))
                .await?
                .expect("the attachment");
            Ok::<_, Error>(result.stream.bytes().await?.to_vec())
        }
    };
    assert_eq!(read(Some(2), Some(5)).await?, content[2..=5]);
    assert_eq!(read(Some(15), None).await?, content[15..]);
    assert_eq!(read(Some(0), Some(100)).await?, content);
    assert_eq!(read(None, Some(5)).await?, content[15..]);

    let error = read(Some(100), None).await.unwrap_err();
    assert!(
        matches!(error, Error::InvalidAttachmentRange { .. }),
        "{error}"
    );
    assert_eq!(
        error.to_string(),
        "There requested range '100-' is invalid for 'a.bin' in document 'users/1'."
    );

    let error = read(Some(5), Some(2)).await.unwrap_err();
    assert!(matches!(error, Error::InvalidArgument { .. }), "{error}");
    Ok(())
}

// Needs a license: an unlicensed server refuses a default revisions configuration.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn get_a_revision_attachment() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    enable_revisions(&store).await?;
    put_user(&store, "users/1", "Fitzchak").await?;
    store
        .operations()
        .send(
            PutAttachmentOperation::new("users/1", "profile.png", &[1, 2, 3])
                .content_type("image/png"),
        )
        .await?;
    store
        .operations()
        .send(PutAttachmentOperation::new(
            "users/1",
            "profile.png",
            &[5, 4, 3, 2, 1],
        ))
        .await?;

    let revisions = revision_change_vectors(&store, "users/1").await?;
    assert_eq!(revisions.len(), 3, "{revisions:?}");

    let result = store
        .operations()
        .send(
            GetAttachmentOperation::new("users/1", "profile.png")
                .attachment_type(AttachmentType::Revision)
                .change_vector(revisions[1].clone()),
        )
        .await?
        .expect("the revision's attachment");
    assert_eq!(result.details.hash, HASH_123);
    assert_eq!(&result.stream.bytes().await?[..], [1, 2, 3]);

    // Ranges apply to revision attachments too.
    let result = store
        .operations()
        .send(
            GetAttachmentOperation::new("users/1", "profile.png")
                .attachment_type(AttachmentType::Revision)
                .change_vector(revisions[0].clone())
                .range(Some(1), Some(2)),
        )
        .await?
        .expect("the revision's attachment");
    assert_eq!(&result.stream.bytes().await?[..], [4, 3]);

    // The first revision has no attachment.
    let result = store
        .operations()
        .send(
            GetAttachmentOperation::new("users/1", "profile.png")
                .attachment_type(AttachmentType::Revision)
                .change_vector(revisions[2].clone()),
        )
        .await?;
    assert!(result.is_none());

    let error = store
        .operations()
        .send(
            GetAttachmentOperation::new("users/1", "profile.png")
                .attachment_type(AttachmentType::Revision),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidArgument { .. }), "{error}");
    Ok(())
}
