//! The attachment features RavenDB 7.2 added, against a live server: the remote-attachments
//! configuration, puts with remote parameters (and `StoreAttachmentParameters`, also through
//! the session and bulk insert), and deleting attachments of several documents in one
//! request.
//!
//! Ported from the Node.js client's tests (MIT): `test/Ported/Attachments/
//! RemoteAttachmentsBasicTests.ts`, the server half of `test/Ported/Attachments/
//! PutAttachmentOperationRemoteTest.ts` and `test/Ported/Attachments/
//! DeleteAttachmentsOperationTest.ts`. Each test names its source. Documents are written with
//! raw commands until the session exists. No test uploads anything: the S3 and Azure
//! settings are placeholders, and puts schedule their upload an hour ahead. Remote
//! attachments need a license that includes them; without one, the tests that configure
//! them are skipped with a note.

use chrono::{DateTime, Duration, SubsecRound, Utc};
use ravendb_client::documents::attachments::{
    RemoteAttachmentsAzureSettings, RemoteAttachmentsConfiguration,
    RemoteAttachmentsDestinationConfiguration, RemoteAttachmentsS3Settings,
};
use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::documents::operations::GetDetailedStatisticsOperation;
use ravendb_client::documents::operations::attachments::remote::{
    ConfigureRemoteAttachmentsOperation, GetRemoteAttachmentsConfigurationOperation,
};
use ravendb_client::documents::operations::attachments::{
    AttachmentRequest, DeleteAttachmentsOperation, GetAttachmentOperation, PutAttachmentOperation,
    RemoteAttachmentParameters, StoreAttachmentParameters,
};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::GetDatabaseRecordOperation;
use serde_json::json;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

fn s3(bucket: &str) -> RemoteAttachmentsS3Settings {
    RemoteAttachmentsS3Settings::new(bucket).credentials("test-access-key", "test-secret-key")
}

fn s3_destination(bucket: &str) -> RemoteAttachmentsDestinationConfiguration {
    RemoteAttachmentsDestinationConfiguration::s3(s3(bucket).region("us-east-1"))
}

/// Saves a configuration. `Ok(false)` (after a note) when the server's license doesn't
/// include remote attachments.
async fn configure(
    store: &DocumentStore,
    configuration: RemoteAttachmentsConfiguration,
) -> Result<bool> {
    match store
        .maintenance()
        .send(ConfigureRemoteAttachmentsOperation::new(configuration)?)
        .await
    {
        Ok(result) => {
            assert!(result.raft_command_index.is_some_and(|index| index > 0));
            Ok(true)
        }
        Err(Error::LicenseLimit { .. }) => {
            eprintln!(
                "skipping a remote attachments test: the server's license doesn't include them"
            );
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

async fn read_configuration(store: &DocumentStore) -> Result<RemoteAttachmentsConfiguration> {
    Ok(store
        .maintenance()
        .send(GetRemoteAttachmentsConfigurationOperation::new())
        .await?
        .expect("a remote attachments configuration"))
}

async fn put_user(store: &DocumentStore, id: &str) -> Result<()> {
    let mut command = PutDocumentCommand::new(
        id,
        None,
        &json!({ "Name": id, "@metadata": { "@collection": "Users" } }),
    )?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await
}

async fn attachment_names(store: &DocumentStore, id: &str) -> Result<Vec<String>> {
    let mut command = GetDocumentsCommand::new(id);
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    let result = command.into_result().expect("the document");
    let mut names: Vec<String> = result.results[0]["@metadata"]["@attachments"]
        .as_array()
        .map(|attachments| {
            attachments
                .iter()
                .map(|a| a["Name"].as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    Ok(names)
}

/// An upload time an hour ahead, in whole seconds (the server keeps 100 ns ticks).
fn an_hour_ahead() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(0) + Duration::hours(1)
}

// Node.js RemoteAttachmentsBasicTests "can put and get remote attachments configuration with
// S3", plus the database record and an empty database's answer.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_put_and_get_the_configuration_with_s3() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    assert!(
        store
            .maintenance()
            .send(GetRemoteAttachmentsConfigurationOperation::new())
            .await?
            .is_none()
    );

    if !configure(
        &store,
        RemoteAttachmentsConfiguration::new()
            .with_destination("S3-Users", s3_destination("testS3Bucket-Users")),
    )
    .await?
    {
        return Ok(());
    }

    let configuration = read_configuration(&store).await?;
    assert_eq!(configuration.destinations.len(), 1);
    let destination = &configuration.destinations["S3-Users"];
    assert!(!destination.disabled);
    let settings = destination.s3_settings.as_ref().expect("S3 settings");
    assert_eq!(settings.bucket_name.as_deref(), Some("testS3Bucket-Users"));
    assert_eq!(settings.aws_region_name.as_deref(), Some("us-east-1"));
    assert!(destination.azure_settings.is_none());

    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(db.name()))
        .await?
        .expect("the database record");
    assert_eq!(record.remote_attachments.as_ref(), Some(&configuration));
    Ok(())
}

// Node.js RemoteAttachmentsBasicTests "can put and get remote attachments configuration with
// Azure".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_put_and_get_the_configuration_with_azure() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure(
        &store,
        RemoteAttachmentsConfiguration::new().with_destination(
            "Azure-Users",
            RemoteAttachmentsDestinationConfiguration::azure(
                RemoteAttachmentsAzureSettings::new("test-container")
                    .account("teststorageaccount", "test-account-key"),
            ),
        ),
    )
    .await?
    {
        return Ok(());
    }

    let configuration = read_configuration(&store).await?;
    assert_eq!(configuration.destinations.len(), 1);
    let destination = &configuration.destinations["Azure-Users"];
    assert!(!destination.disabled);
    let settings = destination.azure_settings.as_ref().expect("Azure settings");
    assert_eq!(
        settings.storage_container.as_deref(),
        Some("test-container")
    );
    assert_eq!(settings.account_name.as_deref(), Some("teststorageaccount"));
    Ok(())
}

// Node.js RemoteAttachmentsBasicTests "can put and get remote attachments configuration with
// case insensitive identifier" and "can configure destination with lowercase key".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn keys_keep_their_case_and_are_found_ignoring_it() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure(
        &store,
        RemoteAttachmentsConfiguration::new()
            .with_destination("S3-uSeRs", s3_destination("testS3Bucket-Users")),
    )
    .await?
    {
        return Ok(());
    }
    let configuration = read_configuration(&store).await?;
    assert_eq!(configuration.destinations.len(), 1);
    assert!(configuration.destinations.contains_key("S3-uSeRs"));
    let destination = configuration
        .destination("s3-users")
        .expect("found ignoring case");
    assert_eq!(
        destination
            .s3_settings
            .as_ref()
            .unwrap()
            .bucket_name
            .as_deref(),
        Some("testS3Bucket-Users")
    );

    if !configure(
        &store,
        RemoteAttachmentsConfiguration::new().with_destination(
            "s3-backup",
            RemoteAttachmentsDestinationConfiguration::s3(
                s3("test-bucket-lowercase").region("eu-west-1"),
            ),
        ),
    )
    .await?
    {
        return Ok(());
    }
    let configuration = read_configuration(&store).await?;
    assert_eq!(configuration.destinations.len(), 1);
    let destination = &configuration.destinations["s3-backup"];
    assert!(!destination.disabled);
    let settings = destination.s3_settings.as_ref().unwrap();
    assert_eq!(
        settings.bucket_name.as_deref(),
        Some("test-bucket-lowercase")
    );
    assert_eq!(settings.aws_region_name.as_deref(), Some("eu-west-1"));
    Ok(())
}

// Node.js RemoteAttachmentsBasicTests "can update remote attachments configuration".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_new_configuration_replaces_the_old_one() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    if !configure(
        &store,
        RemoteAttachmentsConfiguration::new()
            .with_destination("S3-Users", s3_destination("testS3Bucket-Users")),
    )
    .await?
    {
        return Ok(());
    }
    assert_eq!(read_configuration(&store).await?.destinations.len(), 1);

    if !configure(
        &store,
        RemoteAttachmentsConfiguration::new().with_destination(
            "S3-Orders",
            RemoteAttachmentsDestinationConfiguration::s3(
                RemoteAttachmentsS3Settings::new("testS3Bucket-Orders")
                    .credentials("test-access-key-2", "test-secret-key-2"),
            )
            .disabled(true),
        ),
    )
    .await?
    {
        return Ok(());
    }
    let configuration = read_configuration(&store).await?;
    assert_eq!(configuration.destinations.len(), 1);
    let destination = &configuration.destinations["S3-Orders"];
    assert!(destination.disabled);
    assert_eq!(
        destination
            .s3_settings
            .as_ref()
            .unwrap()
            .bucket_name
            .as_deref(),
        Some("testS3Bucket-Orders")
    );
    Ok(())
}

// Node.js RemoteAttachmentsBasicTests "can configure multiple destinations", "can configure
// destination with remote folder name" and "can configure with frequency, max items, and
// concurrent uploads".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_configure_several_destinations_and_the_options() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let mut configuration = RemoteAttachmentsConfiguration::new()
        .with_destination(
            "S3-Backup",
            RemoteAttachmentsDestinationConfiguration::s3(
                s3("s3-bucket").remote_folder_name("production/attachments/2024"),
            ),
        )
        .with_destination(
            "Azure-Archive",
            RemoteAttachmentsDestinationConfiguration::azure(
                RemoteAttachmentsAzureSettings::new("azure-container")
                    .account("azureaccount", "azure-key"),
            ),
        );
    configuration.check_frequency_in_sec = Some(300);
    configuration.max_items_to_process = Some(1000);
    configuration.concurrent_uploads = Some(5);
    if !configure(&store, configuration.clone()).await? {
        return Ok(());
    }

    let read = read_configuration(&store).await?;
    assert_eq!(read.destinations.len(), 2);
    assert!(read.destinations["Azure-Archive"].azure_settings.is_some());
    assert_eq!(
        read.destinations["S3-Backup"]
            .s3_settings
            .as_ref()
            .unwrap()
            .remote_folder_name
            .as_deref(),
        Some("production/attachments/2024")
    );
    assert_eq!(read.check_frequency_in_sec, Some(300));
    assert_eq!(read.max_items_to_process, Some(1000));
    assert_eq!(read.concurrent_uploads, Some(5));
    assert_eq!(read, configuration);
    Ok(())
}

// Node.js RemoteAttachmentsBasicTests "validates configuration requires exactly one
// uploader", "validates configuration cannot have both S3 and Azure", "validates check
// frequency must be greater than zero", "validates max items to process must be greater
// than zero" and "validates concurrent uploads must be greater than zero". As in C#, the
// operation checks the configuration before anything is sent.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn invalid_configurations_are_refused_before_sending() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let check = |configuration: RemoteAttachmentsConfiguration, expected: &[&str]| {
        let error = ConfigureRemoteAttachmentsOperation::new(configuration).unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
        for part in expected {
            assert!(error.to_string().contains(part), "{error}");
        }
    };
    check(
        RemoteAttachmentsConfiguration::new().with_destination(
            "Invalid-Destination",
            RemoteAttachmentsDestinationConfiguration::default(),
        ),
        &["must be configured"],
    );
    let mut both = s3_destination("test-bucket");
    both.azure_settings =
        Some(RemoteAttachmentsAzureSettings::new("test-container").account("testaccount", "k"));
    check(
        RemoteAttachmentsConfiguration::new().with_destination("Invalid-Both", both),
        &["Only one uploader"],
    );
    let valid =
        RemoteAttachmentsConfiguration::new().with_destination("S3-Test", s3_destination("b"));
    let mut bad = valid.clone();
    bad.check_frequency_in_sec = Some(0);
    check(bad, &["check frequency", "must be greater than 0"]);
    let mut bad = valid.clone();
    bad.max_items_to_process = Some(-1);
    check(bad, &["Max items to process", "must be greater than 0"]);
    let mut bad = valid;
    bad.concurrent_uploads = Some(0);
    check(
        bad,
        &["Concurrent attachments uploads", "must be greater than 0"],
    );

    assert!(
        store
            .maintenance()
            .send(GetRemoteAttachmentsConfigurationOperation::new())
            .await?
            .is_none()
    );
    Ok(())
}

// Node.js PutAttachmentOperationRemoteTest "can put attachment with remote parameters", "can
// put attachment with StoreAttachmentParameters" and "put attachment without remote
// parameters has none". Node's "rejects remote parameters without upload time" has no Rust
// counterpart: RemoteAttachmentParameters always has a time.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn puts_attachments_with_remote_parameters() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let identifier = "S3-Test";
    if !configure(
        &store,
        RemoteAttachmentsConfiguration::new()
            .with_destination(identifier, s3_destination("test-bucket")),
    )
    .await?
    {
        return Ok(());
    }
    put_user(&store, "users/1").await?;
    let at = an_hour_ahead();

    let details = store
        .operations()
        .send(
            PutAttachmentOperation::new("users/1", "profile.png", vec![1, 2, 3])
                .content_type("image/png")
                .remote_parameters(RemoteAttachmentParameters::new(identifier, at)?),
        )
        .await?;
    assert_eq!(details.name, "profile.png");

    store
        .operations()
        .send(PutAttachmentOperation::from_parameters(
            "users/1",
            StoreAttachmentParameters::new("doc.pdf", vec![4, 5, 6])?
                .content_type("application/pdf")
                .remote_parameters(RemoteAttachmentParameters::new(identifier, at)?),
        ))
        .await?;

    for (name, content) in [("profile.png", [1, 2, 3]), ("doc.pdf", [4, 5, 6])] {
        let attachment = store
            .operations()
            .send(GetAttachmentOperation::new("users/1", name))
            .await?
            .expect("the attachment");
        let remote = attachment
            .details
            .remote_parameters
            .as_ref()
            .expect("remote parameters");
        assert_eq!(remote.identifier, identifier);
        assert_eq!(remote.at, at);
        // Not uploaded yet: the content is still in the database.
        assert_eq!(&attachment.stream.bytes().await?[..], content);
    }

    store
        .operations()
        .send(PutAttachmentOperation::new("users/1", "local.bin", vec![7]))
        .await?;
    let attachment = store
        .operations()
        .send(GetAttachmentOperation::new("users/1", "local.bin"))
        .await?
        .expect("the attachment");
    assert!(attachment.details.remote_parameters.is_none());

    let stats = store
        .maintenance()
        .send(GetDetailedStatisticsOperation::new())
        .await?;
    assert_eq!(stats.count_of_attachments, 3);
    assert_eq!(stats.count_of_remote_attachments, 0);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn the_session_stores_attachments_with_parameters() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let identifier = "S3-Test";
    if !configure(
        &store,
        RemoteAttachmentsConfiguration::new()
            .with_destination(identifier, s3_destination("test-bucket")),
    )
    .await?
    {
        return Ok(());
    }
    put_user(&store, "users/1").await?;
    let at = an_hour_ahead();

    let mut session = store.open_session()?;
    let mut attachments = session.advanced().attachments();
    attachments.store_with_parameters(
        "users/1",
        StoreAttachmentParameters::new("doc.pdf", vec![4, 5, 6])?
            .content_type("application/pdf")
            .remote_parameters(RemoteAttachmentParameters::new(identifier, at)?),
    )?;
    // Content from a stream is read while `save_changes` sends the batch.
    let stream = ravendb_client::http::StreamBody::from_reader(&b"\x07\x08"[..]);
    attachments.store_with_parameters(
        "users/1",
        StoreAttachmentParameters::new("local.bin", stream.clone())?,
    )?;
    assert!(!stream.is_consumed());
    session.save_changes().await?;
    assert!(stream.is_consumed());
    // A stream is sent once.
    let reused = session
        .advanced()
        .attachments()
        .store_with_parameters(
            "users/1",
            StoreAttachmentParameters::new("again.bin", stream)?,
        )
        .unwrap_err();
    assert!(matches!(reused, Error::InvalidOperation { .. }), "{reused}");

    for (name, content, content_type, remote) in [
        ("doc.pdf", &[4u8, 5, 6][..], "application/pdf", true),
        ("local.bin", &[7, 8][..], "", false),
    ] {
        let attachment = store
            .operations()
            .send(GetAttachmentOperation::new("users/1", name))
            .await?
            .expect("the attachment");
        assert_eq!(
            attachment
                .details
                .content_type
                .as_deref()
                .unwrap_or_default(),
            content_type,
            "{name}"
        );
        match &attachment.details.remote_parameters {
            Some(parameters) if remote => {
                assert_eq!(parameters.identifier, identifier);
                assert_eq!(parameters.at, at);
            }
            None if !remote => {}
            other => panic!("{name}: {other:?}"),
        }
        assert_eq!(&attachment.stream.bytes().await?[..], content, "{name}");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn bulk_insert_stores_attachments_with_remote_parameters() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let identifier = "S3-Test";
    if !configure(
        &store,
        RemoteAttachmentsConfiguration::new()
            .with_destination(identifier, s3_destination("test-bucket")),
    )
    .await?
    {
        return Ok(());
    }
    put_user(&store, "users/1").await?;
    let at = an_hour_ahead();

    let mut bulk_insert = store.bulk_insert()?;
    let mut attachments = bulk_insert.attachments_for("users/1")?;
    attachments
        .store("remote.bin", vec![1, 2, 3])
        .content_type("application/octet-stream")
        .remote_parameters(RemoteAttachmentParameters::new(identifier, at)?)
        .await?;
    let stream = ravendb_client::http::StreamBody::from_reader(&b"\x04\x05"[..]);
    attachments
        .store_stream("streamed.bin", stream, 2)
        .remote_parameters(RemoteAttachmentParameters::new(identifier, at)?)
        .await?;
    attachments.store("local.bin", vec![6]).await?;
    bulk_insert.finish().await?;

    for (name, content, remote) in [
        ("remote.bin", &[1u8, 2, 3][..], true),
        ("streamed.bin", &[4, 5][..], true),
        ("local.bin", &[6][..], false),
    ] {
        let attachment = store
            .operations()
            .send(GetAttachmentOperation::new("users/1", name))
            .await?
            .expect("the attachment");
        match &attachment.details.remote_parameters {
            Some(parameters) if remote => {
                assert_eq!(parameters.identifier, identifier);
                assert_eq!(parameters.at, at);
            }
            None if !remote => {}
            other => panic!("{name}: {other:?}"),
        }
        assert_eq!(&attachment.stream.bytes().await?[..], content, "{name}");
    }
    Ok(())
}

// Node.js DeleteAttachmentsOperationTest "deletes attachments of several documents in a single
// request", "keeps the id and name exactly as given" and "ignores an attachment that does not
// exist". Node rejects an empty list; C# sends it, and so does this port.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn deletes_attachments_of_several_documents() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let odd_id = "Users/With Space/1";
    let odd_name = "Sprawozdanie żółć #1.txt";
    for (id, names) in [
        ("users/1", &["a", "b", "c"][..]),
        ("users/2", &["d", "e"][..]),
        (odd_id, &[odd_name, "other"][..]),
    ] {
        put_user(&store, id).await?;
        for name in names {
            store
                .operations()
                .send(
                    PutAttachmentOperation::new(id, *name, name.as_bytes().to_vec())
                        .content_type("text/plain"),
                )
                .await?;
        }
    }

    store
        .operations()
        .send(DeleteAttachmentsOperation::new([
            AttachmentRequest::new("users/1", "a")?,
            AttachmentRequest::new("users/1", "c")?,
            AttachmentRequest::new("users/2", "d")?,
        ]))
        .await?;
    assert_eq!(attachment_names(&store, "users/1").await?, ["b"]);
    assert_eq!(attachment_names(&store, "users/2").await?, ["e"]);

    store
        .operations()
        .send(DeleteAttachmentsOperation::new([AttachmentRequest::new(
            odd_id, odd_name,
        )?]))
        .await?;
    assert_eq!(attachment_names(&store, odd_id).await?, ["other"]);

    store
        .operations()
        .send(DeleteAttachmentsOperation::new([
            AttachmentRequest::new("users/1", "missing")?,
            AttachmentRequest::new("users/1", "b")?,
        ]))
        .await?;
    assert!(attachment_names(&store, "users/1").await?.is_empty());

    store
        .operations()
        .send(DeleteAttachmentsOperation::new([]))
        .await?;
    assert_eq!(attachment_names(&store, "users/2").await?, ["e"]);
    Ok(())
}
