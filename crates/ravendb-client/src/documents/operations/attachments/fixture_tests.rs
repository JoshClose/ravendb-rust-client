//! Checks every request in `tests/fixtures/commands/requests_attachments.json` against the
//! Rust command built from the same inputs (captured from `RavenDB.Client` 6.2.24; the inputs
//! of each case are repeated here).

use super::*;
use crate::documents::attachments::AttachmentType;
use crate::documents::commands::HeadAttachmentCommand;
use crate::documents::operations::fixture_support::{Fixtures, node, operation};
use crate::exceptions::Error;
use crate::http::StreamBody;
use bytes::Bytes;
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
