//! Checks the revisions commands against the requests the C# client builds
//! (`tests/fixtures/commands/requests_revisions.json`).

use super::*;
use crate::documents::DocumentStore;
use crate::documents::commands::{GetRevisionsBinEntryCommand, GetRevisionsCommand};
use crate::documents::operations::fixture_support::{
    Fixtures, conventions, maintenance, node, operation,
};
use crate::documents::operations::{MaintenanceOperation, Operation};
use crate::exceptions::Error;
use crate::http::HttpCache;
use chrono::{Duration as ChronoDuration, TimeZone, Utc};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;

fn fixtures() -> Fixtures {
    Fixtures::new(include_str!(
        "../../../../tests/fixtures/commands/requests_revisions.json"
    ))
}

/// The error an operation fails with when its command is built.
fn operation_error<O: Operation>(operation: O) -> Error {
    let store = DocumentStore::builder()
        .urls(["http://127.0.0.1:8080"])
        .database("db")
        .initialize()
        .unwrap();
    match operation.get_command(&store, &conventions(), &HttpCache::new(1024)) {
        Ok(_) => panic!("expected an error"),
        Err(e) => e,
    }
}

fn maintenance_error<O: MaintenanceOperation>(operation: O) -> Error {
    match operation.get_command(&conventions()) {
        Ok(_) => panic!("expected an error"),
        Err(e) => e,
    }
}

#[test]
fn requests_match_csharp() {
    let fixtures = fixtures();
    let node = node();
    let utc = |y, mo, d, h, mi, s| Utc.with_ymd_and_hms(y, mo, d, h, mi, s).unwrap();

    // Configuration.
    fixtures.check(
        "configure_revisions",
        &maintenance(ConfigureRevisionsOperation::new(
            RevisionsConfiguration::new()
                .default_config(
                    RevisionsCollectionConfiguration::new()
                        .minimum_revisions_to_keep(5)
                        .minimum_revision_age_to_keep(
                            Duration::from_secs(93_784) + Duration::from_nanos(500),
                        ),
                )
                .collection(
                    "Comments",
                    RevisionsCollectionConfiguration::new().disabled(true),
                )
                .collection(
                    "Users",
                    RevisionsCollectionConfiguration::new()
                        .purge_on_delete(true)
                        .minimum_revisions_to_keep(123)
                        .maximum_revisions_to_delete_upon_document_update(10),
                ),
        )),
        &node,
    );
    fixtures.check(
        "configure_revisions_empty",
        &maintenance(ConfigureRevisionsOperation::new(
            RevisionsConfiguration::new(),
        )),
        &node,
    );
    fixtures.check(
        "configure_revisions_bin_cleaner",
        &maintenance(ConfigureRevisionsBinCleanerOperation::new(
            RevisionsBinConfiguration::new()
                .disabled(true)
                .minimum_entries_age_to_keep_in_min(10)
                .cleaner_frequency_in_sec(100),
        )),
        &node,
    );
    fixtures.check(
        "configure_revisions_bin_cleaner_default",
        &maintenance(ConfigureRevisionsBinCleanerOperation::new(
            RevisionsBinConfiguration::new(),
        )),
        &node,
    );

    // Raw commands.
    fixtures.check(
        "get_revisions_by_id",
        &GetRevisionsCommand::by_id("users/1 é", None, None),
        &node,
    );
    fixtures.check(
        "get_revisions_by_id_paging",
        &GetRevisionsCommand::by_id("users/1", Some(5), Some(10)).metadata_only(true),
        &node,
    );
    fixtures.check(
        "get_revisions_before",
        &GetRevisionsCommand::before(
            "users/1",
            utc(2024, 1, 2, 3, 4, 5) + ChronoDuration::nanoseconds(123_456_700),
        ),
        &node,
    );
    fixtures.check(
        "get_revisions_by_change_vector",
        &GetRevisionsCommand::by_change_vector("A:1-x/y"),
        &node,
    );
    fixtures.check(
        "get_revisions_by_change_vector_metadata",
        &GetRevisionsCommand::by_change_vector("A:1-x").metadata_only(true),
        &node,
    );
    fixtures.check(
        "get_revisions_by_change_vectors",
        &GetRevisionsCommand::by_change_vectors(["A:1-x", "B:2-y"]).metadata_only(true),
        &node,
    );
    fixtures.check(
        "get_revisions_bin_entry",
        &GetRevisionsBinEntryCommand::new(0, Some(20)),
        &node,
    );
    fixtures.check(
        "get_revisions_bin_entry_no_page_size",
        &GetRevisionsBinEntryCommand::new(5, None),
        &node,
    );
    fixtures.check(
        "get_revisions_bin_entry_continuation",
        &GetRevisionsBinEntryCommand::from_continuation_token("token+/="),
        &node,
    );

    // Store operations.
    fixtures.check(
        "get_revisions_operation",
        &operation(GetRevisionsOperation::<Value>::new("users/1")),
        &node,
    );
    fixtures.check(
        "get_revisions_operation_paging",
        &operation(
            GetRevisionsOperation::<Value>::new("users/1")
                .start(1)
                .page_size(2),
        ),
        &node,
    );
    fixtures.check(
        "delete_revisions_ids",
        &maintenance(
            DeleteRevisionsOperation::new(["users/1", "users/2"])
                .remove_force_created_revisions(true),
        ),
        &node,
    );
    fixtures.check(
        "delete_revisions_range",
        &maintenance(DeleteRevisionsOperation::for_document("users/1").range(
            Some(utc(2024, 1, 1, 0, 0, 0)),
            Some(utc(2024, 2, 1, 0, 0, 0) + ChronoDuration::nanoseconds(123_456_700)),
        )),
        &node,
    );
    fixtures.check(
        "delete_revisions_from_only",
        &maintenance(
            DeleteRevisionsOperation::new(["users/1"]).range(Some(utc(2024, 1, 1, 0, 0, 0)), None),
        ),
        &node,
    );
    fixtures.check(
        "delete_revisions_change_vectors",
        &maintenance(
            DeleteRevisionsOperation::for_document("users/1").change_vectors(["A:1-x", "A:2-x"]),
        ),
        &node,
    );
    fixtures.mark_checked("delete_revisions_no_ids");
    assert!(matches!(
        maintenance_error(DeleteRevisionsOperation::new(Vec::<String>::new())),
        Error::InvalidArgument { .. }
    ));
    fixtures.mark_checked("delete_revisions_bad_range");
    assert!(matches!(
        maintenance_error(DeleteRevisionsOperation::for_document("users/1").range(
            Some(utc(2024, 2, 1, 0, 0, 0)),
            Some(utc(2024, 1, 1, 0, 0, 0))
        )),
        Error::InvalidArgument { .. }
    ));
    fixtures.check(
        "revert_revisions_by_id",
        &operation(RevertRevisionsByIdOperation::new([
            ("users/1", "A:1-x"),
            ("users/2", "A:2-x"),
        ])),
        &node,
    );
    fixtures.check(
        "revert_revisions_by_id_single",
        &operation(RevertRevisionsByIdOperation::for_document(
            "users/1 é",
            "A:1-x",
        )),
        &node,
    );
    fixtures.mark_checked("revert_revisions_by_id_empty");
    assert!(matches!(
        operation_error(RevertRevisionsByIdOperation::new(
            BTreeMap::<String, String>::new()
        )),
        Error::InvalidArgument { .. }
    ));

    // Long-running operations.
    fixtures.check(
        "enforce_revisions_configuration",
        &operation(EnforceRevisionsConfigurationOperation::new()),
        &node,
    );
    fixtures.check(
        "enforce_revisions_configuration_parameters",
        &operation(EnforceRevisionsConfigurationOperation::with_parameters(
            EnforceRevisionsConfigurationParameters::new()
                .include_force_created(true)
                .collections(["Users", "Orders"])
                .continuation_parameters(
                    RevisionsOperationContinuationParameters::new()
                        .start_from_etags(BTreeMap::from([("db".to_owned(), 10)]))
                        .etag_barriers(BTreeMap::from([("db".to_owned(), 100)]))
                        .node_tags(BTreeMap::from([("db".to_owned(), "A".to_owned())])),
                ),
        )),
        &node,
    );
    // 7.2: MaxOpsPerSecond.
    fixtures.check(
        "enforce_revisions_configuration_max_ops",
        &operation(EnforceRevisionsConfigurationOperation::with_parameters(
            EnforceRevisionsConfigurationParameters::new()
                .max_ops_per_second(Some(100))
                .unwrap(),
        )),
        &node,
    );
    let error = EnforceRevisionsConfigurationParameters::new()
        .max_ops_per_second(Some(0))
        .unwrap_err();
    assert_eq!(
        fixtures.case("enforce_revisions_configuration_bad_max_ops")["error"],
        format!("InvalidOperationException: {error}")
    );
    let mut direct = EnforceRevisionsConfigurationParameters::new();
    direct.max_ops_per_second = Some(0);
    assert_eq!(
        operation_error(EnforceRevisionsConfigurationOperation::with_parameters(
            direct
        ))
        .to_string(),
        error.to_string()
    );
    fixtures.mark_checked("enforce_revisions_configuration_bad_max_ops");
    fixtures.check(
        "get_collection_revisions_statistics",
        &maintenance(
            crate::documents::operations::GetCollectionRevisionsStatisticsOperation::new(),
        ),
        &node,
    );
    fixtures.check(
        "adopt_orphaned_revisions",
        &operation(AdoptOrphanedRevisionsOperation::new()),
        &node,
    );
    fixtures.check(
        "adopt_orphaned_revisions_parameters",
        &operation(AdoptOrphanedRevisionsOperation::with_parameters(
            AdoptOrphanedRevisionsParameters::new()
                .collections(["Users"])
                .continuation_parameters(
                    RevisionsOperationContinuationParameters::new()
                        .node_tags(BTreeMap::from([("db".to_owned(), "B".to_owned())])),
                ),
        )),
        &node,
    );

    fixtures.assert_all_checked();
}

#[test]
fn get_revisions_operation_requires_an_id() {
    assert!(matches!(
        operation_error(GetRevisionsOperation::<Value>::new("")),
        Error::InvalidArgument { .. }
    ));
    assert!(matches!(
        operation_error(GetRevisionsOperation::<Value>::with_parameters(
            GetRevisionsParameters::default().start(1).page_size(2)
        )),
        Error::InvalidArgument { .. }
    ));
}
