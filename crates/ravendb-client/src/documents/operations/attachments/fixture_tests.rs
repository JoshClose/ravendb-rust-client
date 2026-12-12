//! Checks every request in `tests/fixtures/commands/requests_attachments.json` against the
//! Rust command built from the same inputs (captured from `RavenDB.Client` 7.2.11; the inputs
//! of each case are repeated here).

use super::*;
use crate::documents::attachments::AttachmentType;
use crate::documents::commands::HeadAttachmentCommand;
use crate::documents::operations::backups::S3StorageClass;
use crate::documents::operations::fixture_support::{Fixtures, maintenance, node, operation};
use crate::exceptions::Error;
use crate::http::StreamBody;
use bytes::Bytes;
use chrono::{TimeZone, Utc};
use futures_util::stream;
use serde_json::Value;

/// The captured requests, without the `Content-Length` .NET computes from a seekable stream
/// (`AttachmentStreamContent.TryComputeLength`): reqwest sets it the same way when it sends a
/// body of known length, and it is not part of the request a command builds.
fn fixtures() -> Fixtures {
    let mut cases: Value = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/commands/requests_attachments.json"
    ))
    .unwrap();
    for case in cases.as_object_mut().unwrap().values_mut() {
        if let Some(headers) = case.get_mut("headers").and_then(Value::as_object_mut) {
            headers.remove("Content-Length");
        }
    }
    Fixtures::new(&cases.to_string())
}

fn text_stream(text: &'static str) -> StreamBody {
    StreamBody::new(stream::iter([Ok(Bytes::from_static(text.as_bytes()))]))
}

#[test]
fn requests_match_the_csharp_client() {
    let fixtures = fixtures();
    let node = node();

    // ----- put
    let put = || {
        PutAttachmentOperation::new("users/1 é", "photo #1.png", "hello")
            .content_type("image/png")
            .change_vector("A:1-x")
    };
    fixtures.check("put_attachment", &operation(put()), &node);
    fixtures.check(
        "put_attachment",
        &operation(
            PutAttachmentOperation::new("users/1 é", "photo #1.png", text_stream("hello"))
                .content_type("image/png")
                .change_vector("A:1-x"),
        ),
        &node,
    );
    fixtures.check(
        "put_attachment_plain",
        &operation(PutAttachmentOperation::new("users/1", "notes.txt", "abc")),
        &node,
    );
    fixtures.check(
        "put_attachment_blank_content_type",
        &operation(PutAttachmentOperation::new("users/1", "notes.txt", "abc").content_type("  ")),
        &node,
    );
    let error = PutAttachmentCommand::new("users/1", " ", "abc", None, None).unwrap_err();
    assert!(matches!(error, Error::InvalidArgument { .. }));
    assert!(
        fixtures.case("put_attachment_blank_name")["error"]
            .as_str()
            .unwrap()
            .ends_with(&error.to_string())
    );
    fixtures.mark_checked("put_attachment_blank_name");

    // ----- get one
    fixtures.check(
        "get_attachment",
        &operation(GetAttachmentOperation::new("users/1 é", "photo #1.png")),
        &node,
    );
    fixtures.check(
        "get_attachment_document_change_vector",
        &operation(GetAttachmentOperation::new("users/1", "photo.png").change_vector("A:1-x")),
        &node,
    );
    fixtures.check(
        "get_attachment_revision",
        &operation(
            GetAttachmentOperation::new("users/1", "photo.png")
                .attachment_type(AttachmentType::Revision)
                .change_vector("A:3-r"),
        ),
        &node,
    );
    let error = GetAttachmentCommand::new(
        "users/1",
        "photo.png",
        AttachmentType::Revision,
        None,
        None,
        None,
    )
    .unwrap_err();
    assert!(
        fixtures.case("get_attachment_revision_no_change_vector")["error"]
            .as_str()
            .unwrap()
            .ends_with(&error.to_string())
    );
    fixtures.mark_checked("get_attachment_revision_no_change_vector");
    for (case, from, to) in [
        ("get_attachment_range", Some(0), Some(9)),
        ("get_attachment_range_from", Some(5), None),
        ("get_attachment_range_to", None, Some(10)),
    ] {
        fixtures.check(
            case,
            &operation(GetAttachmentOperation::new("users/1", "photo.png").range(from, to)),
            &node,
        );
    }
    let error = GetAttachmentCommand::new(
        "users/1",
        "photo.png",
        AttachmentType::Document,
        None,
        Some(10),
        Some(5),
    )
    .unwrap_err();
    assert!(
        fixtures.case("get_attachment_range_invalid")["error"]
            .as_str()
            .unwrap()
            .contains(&error.to_string())
    );
    fixtures.mark_checked("get_attachment_range_invalid");
    fixtures.check(
        "get_attachment_revision_range",
        &operation(
            GetAttachmentOperation::new("users/1", "photo.png")
                .attachment_type(AttachmentType::Revision)
                .change_vector("A:3-r")
                .range(Some(2), Some(4)),
        ),
        &node,
    );

    // ----- get many
    fixtures.check(
        "get_attachments",
        &operation(GetAttachmentsOperation::new([
            AttachmentRequest::new("users/1", "a.txt").unwrap(),
            AttachmentRequest::new("users/2 é", "b \"q\".png").unwrap(),
        ])),
        &node,
    );
    fixtures.check(
        "get_attachments_revision",
        &operation(
            GetAttachmentsOperation::new([AttachmentRequest::new("users/1", "a.txt").unwrap()])
                .attachment_type(AttachmentType::Revision),
        ),
        &node,
    );
    fixtures.check(
        "get_attachments_empty",
        &operation(GetAttachmentsOperation::new([])),
        &node,
    );

    // ----- delete
    fixtures.check(
        "delete_attachment",
        &operation(
            DeleteAttachmentOperation::new("users/1 é", "photo #1.png").change_vector("A:1-x"),
        ),
        &node,
    );
    fixtures.check(
        "delete_attachment_plain",
        &operation(DeleteAttachmentOperation::new("users/1", "a.txt")),
        &node,
    );

    // ----- 7.2: remote parameters, StoreAttachmentParameters, bulk delete
    let remote_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap()
        + chrono::Duration::nanoseconds(123_456_700);
    fixtures.check(
        "put_attachment_remote",
        &operation(
            PutAttachmentOperation::new("users/1", "a.png", "x").remote_parameters(
                RemoteAttachmentParameters::new("S3 Test&1", remote_at).unwrap(),
            ),
        ),
        &node,
    );
    fixtures.check(
        "put_attachment_store_parameters",
        &operation(PutAttachmentOperation::from_parameters(
            "users/1 é",
            StoreAttachmentParameters::new("doc #1.pdf", "pdf")
                .unwrap()
                .content_type("application/pdf")
                .change_vector("A:2-y")
                .remote_parameters(RemoteAttachmentParameters::new("Azure", remote_at).unwrap()),
        )),
        &node,
    );
    fixtures.check(
        "put_attachment_store_parameters_plain",
        &operation(PutAttachmentOperation::from_parameters(
            "users/1",
            StoreAttachmentParameters::new("a.txt", "abc").unwrap(),
        )),
        &node,
    );
    let error = StoreAttachmentParameters::new(" ", "abc").unwrap_err();
    assert!(matches!(error, Error::InvalidArgument { .. }));
    assert_eq!(
        fixtures.case("store_attachment_parameters_blank_name")["error"],
        format!("ArgumentNullException: {error}")
    );
    fixtures.mark_checked("store_attachment_parameters_blank_name");
    fixtures.check(
        "delete_attachments",
        &operation(DeleteAttachmentsOperation::new([
            AttachmentRequest::new("users/1", "a.txt").unwrap(),
            AttachmentRequest::new("users/2 é", "b \"q\".png").unwrap(),
        ])),
        &node,
    );
    fixtures.check(
        "delete_attachments_empty",
        &operation(DeleteAttachmentsOperation::new([])),
        &node,
    );

    // ----- 7.2: remote attachments configuration
    use crate::documents::attachments::{
        RemoteAttachmentsAzureSettings, RemoteAttachmentsConfiguration,
        RemoteAttachmentsDestinationConfiguration, RemoteAttachmentsS3Settings,
    };
    use remote::{ConfigureRemoteAttachmentsOperation, GetRemoteAttachmentsConfigurationOperation};
    let s3 = |bucket: &str| {
        RemoteAttachmentsS3Settings::new(bucket)
            .credentials("access", "secret")
            .region("us-east-1")
    };
    let mut full_s3 = RemoteAttachmentsS3Settings::new("bucket")
        .credentials("access", "secret")
        .region("eu-west-1")
        .remote_folder_name("folder/sub");
    full_s3.aws_session_token = Some("token".to_owned());
    full_s3.custom_server_url = Some("http://localhost:9000".to_owned());
    full_s3.force_path_style = true;
    full_s3.disable_checksum_validation = true;
    full_s3.storage_class = Some(S3StorageClass::GlacierInstantRetrieval);
    let mut full = RemoteAttachmentsConfiguration::new()
        .with_destination(
            "S3-Users",
            RemoteAttachmentsDestinationConfiguration::s3(full_s3),
        )
        .with_destination(
            "Azure",
            RemoteAttachmentsDestinationConfiguration::azure(
                RemoteAttachmentsAzureSettings::new("container")
                    .remote_folder_name("folder")
                    .account("account", "key"),
            )
            .disabled(true),
        );
    full.destinations["Azure"]
        .azure_settings
        .as_mut()
        .unwrap()
        .sas_token = Some("sas".to_owned());
    full.check_frequency_in_sec = Some(300);
    full.max_items_to_process = Some(1000);
    full.concurrent_uploads = Some(5);
    fixtures.check(
        "configure_remote_attachments",
        &maintenance(ConfigureRemoteAttachmentsOperation::new(full).unwrap()),
        &node,
    );
    fixtures.check(
        "configure_remote_attachments_minimal",
        &maintenance(
            ConfigureRemoteAttachmentsOperation::new(
                RemoteAttachmentsConfiguration::new()
                    .with_destination("s3", RemoteAttachmentsDestinationConfiguration::s3(s3("b"))),
            )
            .unwrap(),
        ),
        &node,
    );
    let mut empty = RemoteAttachmentsConfiguration::new();
    empty.disabled = true;
    fixtures.check(
        "configure_remote_attachments_empty",
        &maintenance(ConfigureRemoteAttachmentsOperation::new(empty).unwrap()),
        &node,
    );
    let invalid = |case: &str, configuration: RemoteAttachmentsConfiguration| {
        let error = ConfigureRemoteAttachmentsOperation::new(configuration).unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }), "{case}");
        assert_eq!(
            fixtures.case(case)["error"],
            format!("InvalidOperationException: {error}"),
            "{case}"
        );
        fixtures.mark_checked(case);
    };
    invalid(
        "configure_remote_attachments_no_uploader",
        RemoteAttachmentsConfiguration::new().with_destination(
            "x",
            RemoteAttachmentsDestinationConfiguration::s3(RemoteAttachmentsS3Settings::new(" ")),
        ),
    );
    let mut both = RemoteAttachmentsDestinationConfiguration::s3(s3("b"));
    both.azure_settings = Some(RemoteAttachmentsAzureSettings::new("c"));
    invalid(
        "configure_remote_attachments_two_uploaders",
        RemoteAttachmentsConfiguration::new().with_destination("x", both),
    );
    let mut bad = RemoteAttachmentsConfiguration::new();
    bad.check_frequency_in_sec = Some(0);
    invalid("configure_remote_attachments_bad_frequency", bad);
    let mut bad = RemoteAttachmentsConfiguration::new();
    bad.max_items_to_process = Some(-1);
    invalid("configure_remote_attachments_bad_max_items", bad);
    let mut bad = RemoteAttachmentsConfiguration::new();
    bad.concurrent_uploads = Some(0);
    invalid("configure_remote_attachments_bad_concurrency", bad);
    fixtures.check(
        "get_remote_attachments_configuration",
        &maintenance(GetRemoteAttachmentsConfigurationOperation::new()),
        &node,
    );

    // ----- head
    fixtures.check(
        "head_attachment",
        &HeadAttachmentCommand::new("users/1 é", "photo #1.png", Some("A:1-x")).unwrap(),
        &node,
    );
    fixtures.check(
        "head_attachment_no_change_vector",
        &HeadAttachmentCommand::new("users/1", "a.txt", None).unwrap(),
        &node,
    );

    fixtures.assert_all_checked();
}
