//! Attachments in the session. Ported from the Node.js client's
//! test/Ported/Attachments/AttachmentsSessionTest.ts, AttachmentsSessionAsync.ts and
//! AttachmentsCrud.ts (MIT), plus checks of the batch results the session applies.

use super::common::*;
use ravendb_client::documents::commands::batches::DeleteCommandData;
use ravendb_client::documents::operations::attachments::{
    AttachmentRequest, DeleteAttachmentOperation,
};
use ravendb_client::prelude::*;
use serde_json::Value;

/// The `@attachments` of a tracked entity's metadata.
fn attachments_of<T>(session: &mut DocumentSession, doc: &Doc<T>) -> Vec<Value> {
    session
        .advanced()
        .metadata_for(doc)
        .expect("tracked")
        .get_array("@attachments")
        .cloned()
        .unwrap_or_default()
}

/// Stores users/1 (Fitzchak) with these attachments.
async fn store_user_with(
    store: &DocumentStore,
    attachments: &[(&str, &'static [u8])],
) -> TestResult {
    let mut session = store.open_session()?;
    let user = session.store_with_id(Person::named("Fitzchak"), "users/1")?;
    for (name, content) in attachments {
        session
            .advanced()
            .attachments()
            .store_for(&user, name, *content, Some("image/png"))?;
    }
    session.save_changes().await?;
    Ok(())
}

// --- AttachmentsSessionTest.ts ----------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_put_attachments() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let names = [
        ("profile.png", Some("image/png")),
        ("background-photo.jpg", Some("ImGge/jPeg")),
        ("fileNAME_#$1^%_בעברית.txt", None),
    ];
    {
        let mut session = store.open_session()?;
        let user = session.store_with_id(Person::named("Fitzchak"), "users/1")?;
        let mut attachments = session.advanced().attachments();
        attachments.store("users/1", names[0].0, &[1u8, 2, 3][..], names[0].1)?;
        attachments.store_for(&user, names[1].0, &[10u8, 20, 30, 40, 50][..], names[1].1)?;
        attachments
            .store_stream("users/1", names[2].0, &b"12345"[..], names[2].1)
            .await?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    let flags = session
        .advanced()
        .metadata_for(&user)?
        .get_string("@flags")
        .map(str::to_owned);
    assert_eq!(flags.as_deref(), Some("HasAttachments"));
    let stored = session.advanced().attachments().names(&user)?;
    assert_eq!(stored.len(), 3);
    let mut expected = names.to_vec();
    expected.sort_by(|a, b| a.0.cmp(b.0));
    for (attachment, (name, content_type)) in stored.iter().zip(expected) {
        assert_eq!(attachment.name, name);
        assert_eq!(
            attachment.content_type.as_deref().filter(|c| !c.is_empty()),
            content_type
        );
        assert!(attachment.size > 0);
        assert!(!attachment.hash.is_empty());
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn throws_when_two_attachments_with_the_same_name_in_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let user = session.store_with_id(Person::named("Fitzchak"), "users/1")?;
    session.advanced().attachments().store_for(
        &user,
        "profile",
        &[1u8, 2, 3][..],
        Some("image/png"),
    )?;
    let error = session
        .advanced()
        .attachments()
        .store_for(&user, "profile", &[1u8, 2, 3, 4, 5][..], None)
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn put_attachment_and_delete_should_throw() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Fitzchak"), "users/1")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    session.advanced().attachments().store_for(
        &user,
        "profile.png",
        &[1u8, 2, 3][..],
        Some("image/png"),
    )?;
    session.delete(&user)?;
    let error = session.save_changes().await.unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
    assert!(
        error.to_string().contains(
            "Cannot perform save because document users/1 has been deleted by the session and is also taking part in deferred AttachmentPUT command"
        ),
        "{error}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_and_delete_attachments() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let file1: &'static [u8] = &[1, 2, 3];
    store_user_with(
        &store,
        &[
            ("file1", file1),
            ("file2", &[1, 2, 3, 4, 5, 6]),
            ("file3", &[1, 2, 3, 4, 5, 6, 7, 8, 9]),
            ("file4", &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]),
        ],
    )
    .await?;
    {
        let mut session = store.open_session()?;
        let user = session.load::<Person>("users/1").await?.expect("exists");
        let result = session
            .advanced()
            .attachments()
            .get("users/1", "file2")
            .await?
            .expect("file2 exists");
        assert_eq!(result.details.name, "file2");
        drop(result);
        session
            .advanced()
            .attachments()
            .delete("users/1", "file2")?;
        session
            .advanced()
            .attachments()
            .delete_for(&user, "file4")?;
        session.save_changes().await?;
        // The batch results updated the tracked document's metadata.
        assert_eq!(attachments_of(&mut session, &user).len(), 2);
        assert!(!session.advanced().has_changes());
    }
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    assert_eq!(attachments_of(&mut session, &user).len(), 2);
    let result = session
        .advanced()
        .attachments()
        .get("users/1", "file1")
        .await?
        .expect("file1 exists");
    assert_eq!(result.details.name, "file1");
    assert!(!result.details.hash.is_empty());
    assert!(!result.details.change_vector.is_empty());
    assert_eq!(result.details.size, 3);
    assert_eq!(&result.stream.bytes().await?[..], file1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_attachment_using_command() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with(
        &store,
        &[("file1", &[1, 2, 3]), ("file2", &[1, 2, 3, 4, 5, 6])],
    )
    .await?;
    store
        .operations()
        .send(DeleteAttachmentOperation::new("users/1", "file2"))
        .await?;
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    let flags = session
        .advanced()
        .metadata_for(&user)?
        .get_string("@flags")
        .map(str::to_owned)
        .unwrap_or_default();
    assert!(flags.contains("HasAttachments"));
    assert_eq!(attachments_of(&mut session, &user).len(), 1);
    let result = session
        .advanced()
        .attachments()
        .get("users/1", "file1")
        .await?
        .expect("file1 exists");
    assert_eq!(result.stream.bytes().await?.len(), 3);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn delete_document_and_then_its_attachments_is_a_no_op() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with(&store, &[("file", &[1, 2, 3])]).await?;
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    session.delete(&user)?;
    session.advanced().attachments().delete_for(&user, "file")?;
    // This one is a no-op too.
    session.advanced().attachments().delete_for(&user, "file")?;
    assert_eq!(session.advanced().deferred_commands_count(), 0);
    session.save_changes().await?;
    assert!(raw(&store, "users/1").await?.is_none());
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn delete_document_by_command_and_then_its_attachments_is_a_no_op() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with(&store, &[("file", &[1, 2, 3])]).await?;
    let mut session = store.open_session()?;
    session
        .advanced()
        .defer(DeleteCommandData::new("users/1", None));
    session.advanced().attachments().delete("users/1", "file")?;
    session.advanced().attachments().delete("users/1", "file")?;
    assert_eq!(session.advanced().deferred_commands_count(), 1);
    session.save_changes().await?;
    assert!(raw(&store, "users/1").await?.is_none());
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn get_attachment_names() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with(&store, &[("profile.png", &[1, 2, 3])]).await?;
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    let names = session.advanced().attachments().names(&user)?;
    assert_eq!(names.len(), 1);
    assert_eq!(names[0].content_type.as_deref(), Some("image/png"));
    assert_eq!(names[0].name, "profile.png");
    assert_eq!(names[0].size, 3);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn binary_attachment_preserves_all_byte_values() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let content: Vec<u8> = (0..=255u8).collect();
    {
        let mut session = store.open_session()?;
        let user = session.store_with_id(Person::named("BinaryTest"), "users/binary")?;
        session.advanced().attachments().store_for(
            &user,
            "allbytes.bin",
            content.clone(),
            Some("application/octet-stream"),
        )?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let result = session
        .advanced()
        .attachments()
        .get("users/binary", "allbytes.bin")
        .await?
        .expect("exists");
    assert_eq!(result.stream.bytes().await?.to_vec(), content);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn attachment_exists() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with(&store, &[("profile", &[1, 2, 3])]).await?;
    let mut session = store.open_session()?;
    let mut attachments = session.advanced().attachments();
    assert!(attachments.exists("users/1", "profile").await?);
    assert!(!attachments.exists("users/1", "background-photo").await?);
    assert!(!attachments.exists("users/2", "profile").await?);
    assert_eq!(session.advanced().number_of_requests(), 3);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn put_lot_of_attachments() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.store_with_id(Person::named("Fitzchak"), "users/1")?;
    for i in 0..100 {
        session.advanced().attachments().store(
            "users/1",
            &format!("Big And Very Long File Name {i}"),
            &[1u8, 2, 3][..],
            Some("image/png"),
        )?;
    }
    session.save_changes().await?;
    let user = session.load::<Person>("users/1").await?.expect("tracked");
    assert_eq!(attachments_of(&mut session, &user).len(), 100);
    Ok(())
}

// --- AttachmentsSessionAsync.ts ---------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn delete_document_and_then_its_attachments_async() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with(&store, &[("file", &[1, 2, 3])]).await?;
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    session.delete(&user)?;
    session.advanced().attachments().delete_for(&user, "file")?;
    session.save_changes().await?;
    assert!(
        !store
            .open_session()?
            .advanced()
            .attachments()
            .exists("users/1", "file")
            .await?
    );
    Ok(())
}

// --- AttachmentsCrud.ts -----------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn put_attachment_and_modify_document_in_the_same_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Fitzchak"), "users/1")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    session
        .advanced()
        .attachments()
        .store_for(&user, "file", &[1u8, 2, 3][..], None)?;
    user.write().name = Some("Grisha".to_owned());
    session.save_changes().await?;
    let stored = raw(&store, "users/1").await?.expect("exists");
    assert_eq!(stored["Name"], "Grisha");
    assert_eq!(
        stored["@metadata"]["@attachments"].as_array().map(Vec::len),
        Some(1)
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn put_attachment_then_evict_and_modify_document_in_the_same_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Fitzchak"), "users/1")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    session
        .advanced()
        .attachments()
        .store_for(&user, "file", &[1u8, 2, 3][..], None)?;
    session.save_changes().await?;
    session.advanced().evict(&user);
    let user = session.load::<Person>("users/1").await?.expect("exists");
    user.write().name = Some("Grisha".to_owned());
    session.save_changes().await?;
    let stored = raw(&store, "users/1").await?.expect("exists");
    assert_eq!(stored["Name"], "Grisha");
    assert_eq!(
        stored["@metadata"]["@attachments"].as_array().map(Vec::len),
        Some(1)
    );
    Ok(())
}

/// The batch results of a session's attachment puts update the tracked document's
/// metadata and change vector, so a later change saves without a concurrency conflict or
/// dropping the attachments.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn put_attachment_and_modify_document_in_the_same_session_without_another_load() -> TestResult
{
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let user = session.store_with_id(Person::named("Fitzchak"), "users/1")?;
    session.save_changes().await?;
    session
        .advanced()
        .attachments()
        .store_for(&user, "file", &[1u8, 2, 3][..], None)?;
    session.save_changes().await?;
    let tracked_change_vector = session.advanced().change_vector_for(&user)?;
    assert_eq!(
        tracked_change_vector,
        Some(change_vector(&store, "users/1").await?)
    );
    assert_eq!(attachments_of(&mut session, &user).len(), 1);
    assert!(!session.advanced().has_changes());
    user.write().name = Some("Grisha".to_owned());
    session.save_changes().await?;
    let stored = raw(&store, "users/1").await?.expect("exists");
    assert_eq!(stored["Name"], "Grisha");
    assert_eq!(
        stored["@metadata"]["@attachments"].as_array().map(Vec::len),
        Some(1)
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn put_same_attachment_twice_different_content_type() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        let user = session.store_with_id(Person::named("Fitzchak"), "users/1")?;
        session.advanced().attachments().store_for(
            &user,
            "profile",
            &[1u8, 2, 3][..],
            Some("image/png"),
        )?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let user = session.load::<Person>("users/1").await?.expect("exists");
        session.advanced().attachments().store_for(
            &user,
            "profile",
            &[1u8, 2, 3][..],
            Some("image/jpeg"),
        )?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    let names = session.advanced().attachments().names(&user)?;
    assert_eq!(names.len(), 1);
    assert_eq!(names[0].content_type.as_deref(), Some("image/jpeg"));
    Ok(())
}

// --- rename, move, copy, ranges and many (DocumentSessionAttachmentsAsync) -------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn rename_move_and_copy_attachments() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        let user = session.store_with_id(Person::named("Fitzchak"), "users/1")?;
        session.store_with_id(Person::named("Oren"), "users/2")?;
        session.advanced().attachments().store_for(
            &user,
            "a.txt",
            &b"aaa"[..],
            Some("text/plain"),
        )?;
        session.advanced().attachments().store_for(
            &user,
            "b.txt",
            &b"bbbb"[..],
            Some("text/plain"),
        )?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let first = session.load::<Person>("users/1").await?.expect("exists");
    let second = session.load::<Person>("users/2").await?.expect("exists");
    session
        .advanced()
        .attachments()
        .rename_for(&first, "a.txt", "renamed.txt")?;
    session
        .advanced()
        .attachments()
        .move_for(&first, "b.txt", &second, "moved.txt")?;
    session
        .advanced()
        .attachments()
        .copy("users/1", "renamed.txt", "users/2", "copied.txt")?;
    // A rename followed by another command on the old name fails.
    let error = session
        .advanced()
        .attachments()
        .delete("users/1", "a.txt")
        .unwrap_err();
    assert!(
        error.to_string().contains("registered to rename"),
        "{error}"
    );
    session.save_changes().await?;

    // The tracked documents' metadata follow the batch results.
    let mut first_names: Vec<String> = attachments_of(&mut session, &first)
        .iter()
        .filter_map(|a| a["Name"].as_str().map(str::to_owned))
        .collect();
    first_names.sort();
    assert_eq!(first_names, ["renamed.txt"]);
    let mut second_names: Vec<String> = attachments_of(&mut session, &second)
        .iter()
        .filter_map(|a| a["Name"].as_str().map(str::to_owned))
        .collect();
    second_names.sort();
    assert_eq!(second_names, ["copied.txt", "moved.txt"]);
    assert!(!session.advanced().has_changes());

    let mut attachments = session.advanced().attachments();
    let copied = attachments
        .get("users/2", "copied.txt")
        .await?
        .expect("copied");
    assert_eq!(&copied.stream.bytes().await?[..], b"aaa");
    let moved = attachments
        .get_for(&second, "moved.txt")
        .await?
        .expect("moved");
    assert_eq!(&moved.stream.bytes().await?[..], b"bbbb");
    assert!(attachments.get("users/1", "b.txt").await?.is_none());

    // Ranges and several attachments at once.
    let range = attachments
        .get_range("users/2", "moved.txt", Some(1), Some(2))
        .await?
        .expect("moved");
    assert_eq!(&range.stream.bytes().await?[..], b"bb");
    let mut many = attachments
        .get_many([
            AttachmentRequest::new("users/2", "copied.txt")?,
            AttachmentRequest::new("users/2", "moved.txt")?,
        ])
        .await?;
    let mut contents = Vec::new();
    while let Some(item) = many.next().await? {
        contents.push((item.details.name, item.content.to_vec()));
    }
    contents.sort();
    assert_eq!(
        contents,
        [
            ("copied.txt".to_owned(), b"aaa".to_vec()),
            ("moved.txt".to_owned(), b"bbbb".to_vec())
        ]
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn attachments_of_documents_deleted_in_the_session_cannot_change() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_user_with(&store, &[("file", &[1, 2, 3])]).await?;
    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("exists");
    session.delete(&user)?;
    for error in [
        session
            .advanced()
            .attachments()
            .store("users/1", "other", &[1u8][..], None)
            .unwrap_err(),
        session
            .advanced()
            .attachments()
            .rename("users/1", "file", "new")
            .unwrap_err(),
        session
            .advanced()
            .attachments()
            .copy("users/1", "file", "users/2", "file")
            .unwrap_err(),
    ] {
        assert!(
            error
                .to_string()
                .contains("the document 'users/1' was already deleted in this session"),
            "{error}"
        );
    }
    Ok(())
}
