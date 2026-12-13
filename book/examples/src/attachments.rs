//! Samples for the page `book/src/document-extensions/attachments.md`.

// ANCHOR: put
use ravendb_client::documents::operations::attachments::{
    AttachmentDetails, PutAttachmentOperation,
};
use ravendb_client::prelude::*;

/// Stores a picture on a user's document.
pub async fn store_photo(
    store: &DocumentStore,
    user_id: &str,
    png: Vec<u8>,
) -> Result<AttachmentDetails> {
    let details = store
        .operations()
        .send(PutAttachmentOperation::new(user_id, "photo.png", png).content_type("image/png"))
        .await?;
    // The server identifies content by hash, and stores identical content once.
    println!("stored {} bytes, hash {}", details.size, details.hash);
    Ok(details)
}
// ANCHOR_END: put

// ANCHOR: put_stream
use ravendb_client::http::StreamBody;

/// Stores an attachment read from a stream while it is sent, without holding it in memory.
pub async fn store_report(
    store: &DocumentStore,
    user_id: &str,
    body: StreamBody,
) -> Result<AttachmentDetails> {
    store
        .operations()
        .send(
            PutAttachmentOperation::new(user_id, "report.pdf", body)
                .content_type("application/pdf"),
        )
        .await
}

/// `StreamBody::from_reader` takes any `tokio::io::AsyncRead + Send + 'static`: a
/// `tokio::fs::File`, a socket, or (here) a buffer.
pub fn report_body(pdf: Vec<u8>) -> StreamBody {
    StreamBody::from_reader(std::io::Cursor::new(pdf))
}
// ANCHOR_END: put_stream

// ANCHOR: get
use ravendb_client::documents::operations::attachments::GetAttachmentOperation;

/// Reads a user's picture; `None` if there is none.
pub async fn load_photo(store: &DocumentStore, user_id: &str) -> Result<Option<Vec<u8>>> {
    let Some(attachment) = store
        .operations()
        .send(GetAttachmentOperation::new(user_id, "photo.png"))
        .await?
    else {
        return Ok(None);
    };
    println!(
        "{} ({:?}, change vector {})",
        attachment.details.name, attachment.details.content_type, attachment.details.change_vector
    );
    // The content streams from the response; `bytes` reads the rest of it.
    let content = attachment.stream.bytes().await?;
    Ok(Some(content.to_vec()))
}
// ANCHOR_END: get

// ANCHOR: range
/// Reads the first `count` bytes of an attachment, such as a file header.
pub async fn read_header(
    store: &DocumentStore,
    user_id: &str,
    name: &str,
    count: u64,
) -> Result<Option<Vec<u8>>> {
    let operation = GetAttachmentOperation::new(user_id, name).range(Some(0), Some(count - 1));
    match store.operations().send(operation).await? {
        Some(attachment) => Ok(Some(attachment.stream.bytes().await?.to_vec())),
        None => Ok(None),
    }
}
// ANCHOR_END: range

// ANCHOR: get_many
use ravendb_client::documents::operations::attachments::{
    AttachmentRequest, GetAttachmentsOperation,
};

/// Reads the pictures of several users in one request, as (user id, content) pairs.
pub async fn load_photos(store: &DocumentStore, user_ids: &[&str]) -> Result<Vec<(String, usize)>> {
    let requests = user_ids
        .iter()
        .map(|id| AttachmentRequest::new(*id, "photo.png"))
        .collect::<Result<Vec<_>>>()?;
    let mut attachments = store
        .operations()
        .send(GetAttachmentsOperation::new(requests))
        .await?;
    // Every detail is known before any content is read.
    println!(
        "{} of {} found",
        attachments.attachments().len(),
        user_ids.len()
    );
    let mut photos = Vec::new();
    while let Some(attachment) = attachments.next().await? {
        photos.push((attachment.details.document_id, attachment.content.len()));
    }
    Ok(photos)
}
// ANCHOR_END: get_many

// ANCHOR: revision
use ravendb_client::documents::attachments::AttachmentType;

/// Reads a picture as it was in a revision of the user's document.
pub async fn load_old_photo(
    store: &DocumentStore,
    user_id: &str,
    revision_change_vector: &str,
) -> Result<Option<Vec<u8>>> {
    let operation = GetAttachmentOperation::new(user_id, "photo.png")
        .attachment_type(AttachmentType::Revision)
        .change_vector(revision_change_vector);
    match store.operations().send(operation).await? {
        Some(attachment) => Ok(Some(attachment.stream.bytes().await?.to_vec())),
        None => Ok(None),
    }
}
// ANCHOR_END: revision

// ANCHOR: exists
use ravendb_client::documents::commands::HeadAttachmentCommand;

/// The change vector of a user's picture, without downloading it; `None` if there is none.
pub async fn photo_change_vector(store: &DocumentStore, user_id: &str) -> Result<Option<String>> {
    let mut command = HeadAttachmentCommand::new(user_id, "photo.png", None)?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(command.into_result())
}
// ANCHOR_END: exists

// ANCHOR: delete
use ravendb_client::documents::operations::attachments::DeleteAttachmentOperation;

/// Deletes a user's picture, unless someone replaced it since `seen` was read.
pub async fn delete_photo(
    store: &DocumentStore,
    user_id: &str,
    seen: &AttachmentDetails,
) -> Result<()> {
    let operation = DeleteAttachmentOperation::new(user_id, "photo.png")
        .change_vector(seen.change_vector.clone());
    match store.operations().send(operation).await {
        Err(Error::Concurrency { .. }) => {
            println!("the picture changed; not deleted");
            Ok(())
        }
        other => other,
    }
}
// ANCHOR_END: delete

// ANCHOR: delete_many
use ravendb_client::documents::operations::attachments::DeleteAttachmentsOperation;

/// Deletes the pictures of several users in one request.
pub async fn delete_photos(store: &DocumentStore, user_ids: &[&str]) -> Result<()> {
    let requests = user_ids
        .iter()
        .map(|id| AttachmentRequest::new(*id, "photo.png"))
        .collect::<Result<Vec<_>>>()?;
    // Attachments that don't exist are skipped.
    store
        .operations()
        .send(DeleteAttachmentsOperation::new(requests))
        .await
}
// ANCHOR_END: delete_many

// ANCHOR: remote_config
use ravendb_client::documents::attachments::{
    RemoteAttachmentsConfiguration, RemoteAttachmentsDestinationConfiguration,
    RemoteAttachmentsS3Settings,
};
use ravendb_client::documents::operations::attachments::remote::ConfigureRemoteAttachmentsOperation;

/// Lets the database upload attachments to an S3 bucket, under the name "archive".
pub async fn configure_archive(
    store: &DocumentStore,
    access_key: &str,
    secret_key: &str,
) -> Result<()> {
    let s3 = RemoteAttachmentsS3Settings::new("my-company-attachments")
        .credentials(access_key, secret_key)
        .region("eu-west-1")
        .remote_folder_name("production");
    let mut configuration = RemoteAttachmentsConfiguration::new()
        .with_destination("archive", RemoteAttachmentsDestinationConfiguration::s3(s3));
    // Look for attachments that are due every ten minutes.
    configuration.check_frequency_in_sec = Some(600);
    // The configuration is checked here, before anything is sent.
    let operation = ConfigureRemoteAttachmentsOperation::new(configuration)?;
    store.maintenance().send(operation).await?;
    Ok(())
}
// ANCHOR_END: remote_config

// ANCHOR: remote_put
use ravendb_client::documents::operations::attachments::RemoteAttachmentParameters;
use std::time::{Duration, SystemTime};

/// Stores a scan and has the server move it to the "archive" destination in 30 days.
pub async fn store_scan_for_archiving(
    store: &DocumentStore,
    contract_id: &str,
    pdf: Vec<u8>,
) -> Result<AttachmentDetails> {
    // The time is a chrono `DateTime<Utc>`, which converts from a `SystemTime`.
    let in_30_days = SystemTime::now() + Duration::from_secs(30 * 24 * 60 * 60);
    let remote = RemoteAttachmentParameters::new("archive", in_30_days.into())?;
    store
        .operations()
        .send(
            PutAttachmentOperation::new(contract_id, "scan.pdf", pdf)
                .content_type("application/pdf")
                .remote_parameters(remote),
        )
        .await
}
// ANCHOR_END: remote_put

// ANCHOR: remote_session
use ravendb_client::documents::operations::attachments::StoreAttachmentParameters;

/// The same in a session: the scan is stored with the next `save_changes`, together with the
/// session's other changes.
pub async fn store_scan_for_archiving_in_session(
    store: &DocumentStore,
    contract_id: &str,
    pdf: Vec<u8>,
) -> Result<()> {
    let in_30_days = SystemTime::now() + Duration::from_secs(30 * 24 * 60 * 60);
    let parameters = StoreAttachmentParameters::new("scan.pdf", pdf)?
        .content_type("application/pdf")
        .remote_parameters(RemoteAttachmentParameters::new(
            "archive",
            in_30_days.into(),
        )?);
    let mut session = store.open_session()?;
    session
        .advanced()
        .attachments()
        .store_with_parameters(contract_id, parameters)?;
    session.save_changes().await
}
// ANCHOR_END: remote_session

// ANCHOR: session_store
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct Employee {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
}

/// Stores an employee with a picture and a CV, in one `save_changes`.
pub async fn hire(
    store: &DocumentStore,
    name: &str,
    photo: Vec<u8>,
    cv: &'static [u8],
) -> Result<String> {
    let mut session = store.open_session()?;
    let employee = session
        .store(Employee {
            id: None,
            name: name.to_owned(),
        })
        .await?;
    let mut attachments = session.advanced().attachments();
    // By tracked entity...
    attachments.store_for(&employee, "photo.png", photo, Some("image/png"))?;
    // ...or by document id.
    let id = employee.id().expect("store assigned an id");
    attachments.store(&id, "cv.pdf", cv, Some("application/pdf"))?;
    session.save_changes().await?;

    // The session updated the document's `@attachments` from the batch results.
    let names = session.advanced().attachments().names(&employee)?;
    assert_eq!(names.len(), 2);
    Ok(id)
}
// ANCHOR_END: session_store

// ANCHOR: session_store_stream
/// Attaches a recording to an employee from a reader (an open `tokio::fs::File`, say)
/// without holding it in memory, with a note from memory in the same batch.
pub async fn attach_recording(
    store: &DocumentStore,
    employee_id: &str,
    recording: impl tokio::io::AsyncRead + Send + 'static,
    note: String,
) -> Result<()> {
    let mut session = store.open_session()?;
    let mut attachments = session.advanced().attachments();
    // Nothing is read here. `save_changes` reads the recording while it sends the batch.
    attachments.store_stream(employee_id, "interview.mp4", recording, Some("video/mp4"))?;
    // `store` takes bytes or a `StreamBody`.
    attachments.store(employee_id, "interview.txt", note, Some("text/plain"))?;
    session.save_changes().await
}
// ANCHOR_END: session_store_stream

// ANCHOR: session_stream_once
/// A stream is read once. Sharing one between two attachments fails the save before
/// anything is sent, and leaves the stream unread.
pub async fn store_twice(store: &DocumentStore, employee_id: &str, body: StreamBody) -> Result<()> {
    let mut session = store.open_session()?;
    let mut attachments = session.advanced().attachments();
    attachments.store(employee_id, "original.bin", body.clone(), None)?;
    attachments.store(employee_id, "copy.bin", body.clone(), None)?;
    match session.save_changes().await {
        Err(Error::InvalidOperation { .. }) => {
            assert!(!body.is_consumed());
            Ok(())
        }
        other => other,
    }
}
// ANCHOR_END: session_stream_once

// ANCHOR: session_read
/// The size of an employee's picture, if there is one, read through the session.
pub async fn photo_size(store: &DocumentStore, employee_id: &str) -> Result<Option<usize>> {
    let mut session = store.open_session()?;
    let mut attachments = session.advanced().attachments();
    if !attachments.exists(employee_id, "photo.png").await? {
        return Ok(None);
    }
    let Some(photo) = attachments.get(employee_id, "photo.png").await? else {
        return Ok(None);
    };
    Ok(Some(photo.stream.bytes().await?.len()))
}
// ANCHOR_END: session_read

// ANCHOR: session_change
/// Renames the CV, moves the picture to the archived copy of the employee, and copies it
/// back, all in one batch.
pub async fn archive(store: &DocumentStore, employee_id: &str, archive_id: &str) -> Result<()> {
    let mut session = store.open_session()?;
    let mut attachments = session.advanced().attachments();
    attachments.rename(employee_id, "cv.pdf", "cv-old.pdf")?;
    attachments.move_to(employee_id, "photo.png", archive_id, "photo.png")?;
    attachments.copy(archive_id, "photo.png", employee_id, "thumbnail.png")?;
    // A second command for an attachment with a pending one fails before anything is sent.
    assert!(attachments.delete(employee_id, "cv.pdf").is_err());
    session.save_changes().await
}
// ANCHOR_END: session_change

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::documents::commands::PutDocumentCommand;
    use serde_json::json;

    #[test]
    fn invalid_requests_fail_before_sending() {
        assert!(AttachmentRequest::new("users/1", " ").is_err());
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        let executor = store.request_executor(None)?;
        for id in ["users/1", "users/2"] {
            let mut put = PutDocumentCommand::new(
                id,
                None,
                &json!({ "Name": id, "@metadata": { "@collection": "Users" } }),
            )?;
            executor.execute(&mut put, None).await?;
        }

        let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
        let details = store_photo(&store, "users/1", png.clone()).await?;
        assert_eq!(details.size, 7);
        let report = report_body(b"%PDF-1.7 ...".to_vec());
        assert_eq!(store_report(&store, "users/1", report).await?.size, 12);

        assert_eq!(load_photo(&store, "users/1").await?, Some(png.clone()));
        assert_eq!(load_photo(&store, "users/2").await?, None);
        assert_eq!(
            read_header(&store, "users/1", "report.pdf", 4).await?,
            Some(b"%PDF".to_vec())
        );
        assert_eq!(
            load_photos(&store, &["users/1", "users/2"]).await?,
            [("users/1".to_owned(), 7)]
        );
        // Without revisions configured, there is no revision to read from.
        assert_eq!(
            load_old_photo(&store, "users/1", &details.change_vector).await?,
            None
        );
        assert_eq!(
            photo_change_vector(&store, "users/1").await?,
            Some(details.change_vector.clone())
        );

        let replaced = store_photo(&store, "users/1", vec![9]).await?;
        delete_photo(&store, "users/1", &details).await?;
        assert!(photo_change_vector(&store, "users/1").await?.is_some());
        delete_photo(&store, "users/1", &replaced).await?;
        assert_eq!(photo_change_vector(&store, "users/1").await?, None);

        store_photo(&store, "users/1", vec![1]).await?;
        store_photo(&store, "users/2", vec![2]).await?;
        delete_photos(&store, &["users/1", "users/2", "users/3"]).await?;
        assert_eq!(photo_change_vector(&store, "users/1").await?, None);
        assert_eq!(photo_change_vector(&store, "users/2").await?, None);

        // Remote attachments need a license that includes them.
        match configure_archive(&store, "access-key", "secret-key").await {
            Err(Error::LicenseLimit { .. }) => return Ok(()),
            other => other?,
        }
        let details = store_scan_for_archiving(&store, "users/1", b"%PDF".to_vec()).await?;
        assert_eq!(details.size, 4);
        let scan = store
            .operations()
            .send(GetAttachmentOperation::new("users/1", "scan.pdf"))
            .await?
            .expect("the scan");
        let remote = scan.details.remote_parameters.expect("remote parameters");
        assert_eq!(remote.identifier, "archive");

        store_scan_for_archiving_in_session(&store, "users/2", b"%PDF-2".to_vec()).await?;
        let scan = store
            .operations()
            .send(GetAttachmentOperation::new("users/2", "scan.pdf"))
            .await?
            .expect("the scan");
        assert_eq!(scan.details.size, 6);
        let remote = scan.details.remote_parameters.expect("remote parameters");
        assert_eq!(remote.identifier, "archive");
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_session_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        let id = hire(&store, "Jane", vec![1, 2, 3], b"%PDF-1.7").await?;
        assert_eq!(photo_size(&store, &id).await?, Some(3));
        let archive_id = {
            let mut session = store.open_session()?;
            let archived = session
                .store(Employee {
                    id: None,
                    name: "Jane (archived)".to_owned(),
                })
                .await?;
            session.save_changes().await?;
            archived.id().expect("an id")
        };
        archive(&store, &id, &archive_id).await?;
        assert_eq!(photo_size(&store, &id).await?, None);
        assert_eq!(photo_size(&store, &archive_id).await?, Some(3));
        let mut session = store.open_session()?;
        let mut attachments = session.advanced().attachments();
        assert!(attachments.exists(&id, "thumbnail.png").await?);
        assert!(attachments.exists(&id, "cv-old.pdf").await?);
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_stream_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        let id = hire(&store, "Jane", vec![1, 2, 3], b"%PDF-1.7").await?;

        // Larger than one chunk of the reader.
        let recording: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let reader = std::io::Cursor::new(recording.clone());
        attach_recording(&store, &id, reader, "went well".to_owned()).await?;

        let mut session = store.open_session()?;
        let mut attachments = session.advanced().attachments();
        let stored = attachments
            .get(&id, "interview.mp4")
            .await?
            .expect("stored");
        assert_eq!(stored.details.content_type.as_deref(), Some("video/mp4"));
        assert!(stored.stream.bytes().await? == recording[..]);
        let note = attachments
            .get(&id, "interview.txt")
            .await?
            .expect("stored");
        assert_eq!(&note.stream.bytes().await?[..], b"went well");

        store_twice(&store, &id, report_body(b"once".to_vec())).await?;
        assert!(!attachments.exists(&id, "original.bin").await?);
        assert!(!attachments.exists(&id, "copy.bin").await?);
        Ok(())
    }
}
