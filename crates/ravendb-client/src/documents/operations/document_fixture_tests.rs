//! The statistics, patch and other document commands against the requests the C# client
//! builds (`tests/fixtures/commands/requests_document_operations.json`).

use super::fixture_support::{Fixtures, maintenance, node, operation};
use super::*;
use crate::documents::commands::batches::JsonPatchDocument;
use crate::documents::commands::{
    GetCollectionFieldsCommand, GetConflictsCommand, GetDocumentSizeCommand,
    GetNextServerOperationIdCommand, PreviewCollectionCommand,
};

#[test]
fn document_operation_requests_match_csharp() {
    let fixtures = Fixtures::new(include_str!(
        "../../../tests/fixtures/commands/requests_document_operations.json"
    ));
    let node = node();

    fixtures.check(
        "get_essential_statistics",
        &maintenance(GetEssentialStatisticsOperation::new()),
        &node,
    );
    fixtures.check(
        "get_essential_statistics_debug",
        &maintenance(GetEssentialStatisticsOperation::with_debug_tag(
            "failure=check",
        )),
        &node,
    );
    fixtures.check(
        "get_detailed_statistics",
        &maintenance(GetDetailedStatisticsOperation::new()),
        &node,
    );
    fixtures.check(
        "get_detailed_statistics_debug",
        &maintenance(GetDetailedStatisticsOperation::with_debug_tag(
            "failure=check",
        )),
        &node,
    );
    fixtures.check(
        "get_collection_statistics",
        &maintenance(GetCollectionStatisticsOperation::new()),
        &node,
    );
    fixtures.check(
        "get_detailed_collection_statistics",
        &maintenance(GetDetailedCollectionStatisticsOperation::new()),
        &node,
    );

    fixtures.check(
        "patch",
        &operation(
            PatchOperation::new(
                "users/1 é",
                PatchRequest::new("this.Name = args.name;")
                    .with_value("name", "Jane")
                    .with_value("n", 5),
            )
            .unwrap()
            .change_vector("A:1-x")
            .patch_if_missing(PatchRequest::new("this.Name = 'created';"))
            .skip_patch_if_change_vector_mismatch(true),
        ),
        &node,
    );
    fixtures.check(
        "patch_simple",
        &operation(PatchOperation::new("users/1", PatchRequest::new("this.X = 1")).unwrap()),
        &node,
    );
    fixtures.check(
        "patch_debug_test",
        &operation(
            PatchOperation::new("users/1", PatchRequest::new("this.X = 1"))
                .unwrap()
                .return_debug_information(true)
                .test(true),
        ),
        &node,
    );
    fixtures.check(
        "json_patch",
        &operation(JsonPatchOperation::new(
            "users/1 é+x",
            JsonPatchDocument::new()
                .add("/Name", "x")
                .unwrap()
                .remove("/Age")
                .replace("/Tags/0", &[1, 2])
                .unwrap(),
        )),
        &node,
    );

    fixtures.check(
        "get_conflicts",
        &GetConflictsCommand::new("users/1 é"),
        &node,
    );
    fixtures.check(
        "get_document_size",
        &GetDocumentSizeCommand::new("users/1 é"),
        &node,
    );
    let fields = |collection: Option<&str>, prefix: Option<&str>| {
        GetCollectionFieldsCommand::new(collection.map(Into::into), prefix.map(Into::into))
    };
    fixtures.check(
        "get_collection_fields",
        &fields(Some("Users é"), Some("Na me")),
        &node,
    );
    fixtures.check(
        "get_collection_fields_collection",
        &fields(Some("Users"), None),
        &node,
    );
    fixtures.check(
        "get_collection_fields_prefix",
        &fields(None, Some("Name")),
        &node,
    );
    fixtures.check("get_collection_fields_all", &fields(None, None), &node);
    fixtures.check(
        "preview_collection",
        &PreviewCollectionCommand::new(Some("Users é".into())),
        &node,
    );
    fixtures.check(
        "preview_collection_all",
        &PreviewCollectionCommand::new(None),
        &node,
    );
    fixtures.check(
        "get_next_server_operation_id",
        &GetNextServerOperationIdCommand::new(),
        &node,
    );

    fixtures.assert_all_checked();
}
