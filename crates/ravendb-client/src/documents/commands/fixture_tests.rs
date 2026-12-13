//! Checks every request in `tests/fixtures/commands/requests.json` against the Rust command
//! built from the same inputs. The fixtures were captured from `RavenDB.Client` 7.2.11 (the
//! C# client builds each command and records the method, URL, headers, body and command
//! properties); the inputs of each case are repeated here.

use crate::documents::DocumentStore;
use crate::documents::commands::batches::{
    BatchOptions, BatchPatchCommandData, BatchTrackChangesCommandData, CommandData,
    CopyAttachmentCommandData, CopyTimeSeriesCommandData, CountersBatchCommandData,
    DeleteAttachmentCommandData, DeleteCommandData, DeleteCompareExchangeCommandData,
    DeletePrefixedCommandData, ForceRevisionCommandData, IncrementalTimeSeriesBatchCommandData,
    IndexBatchOptions, JsonPatchCommandData, JsonPatchDocument, MoveAttachmentCommandData,
    PatchCommandData, PutAttachmentCommandData, PutCommandData, PutCompareExchangeCommandData,
    ReplicationBatchOptions, ShardedBatchOptions, SingleNodeBatchCommand,
    TimeSeriesBatchCommandData,
};
use crate::documents::commands::{
    ConditionalGetDocumentsCommand, DeleteDocumentCommand, GetDocumentsCommand,
    GetNextOperationIdCommand, HeadDocumentCommand, KillOperationCommand, NextIdentityForCommand,
    PutDocumentCommand, SeedIdentityForCommand,
};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::attachments::RemoteAttachmentParameters;
use crate::documents::operations::counters::CounterOperation;
use crate::documents::operations::identities::GetIdentitiesOperation;
use crate::documents::operations::time_series::{
    AppendOperation, DeleteOperation, IncrementOperation, TimeSeriesCountRange, TimeSeriesRange,
    TimeSeriesRangeType, TimeSeriesTimeRange,
};
use crate::documents::operations::{
    DeleteByQueryOperation, GetOperationStateOperation, GetStatisticsOperation,
    MaintenanceOperation, Operation, PatchByQueryOperation, PatchRequest,
};
use crate::documents::queries::{IndexQuery, QueryOperationOptions};
use crate::documents::session::{ForceRevisionStrategy, ShardedBatchBehavior, TransactionMode};
use crate::http::{HttpCache, RavenCommand, RequestBody, ResponseType, ServerNode, StreamBody};
use crate::serde::format_time_span;
use crate::server_wide::operations::{
    CompactDatabaseOperation, CreateDatabaseOperation, DatabaseRecordBuilder,
    DeleteDatabasesOperation, DeleteDatabasesParameters, GetBuildNumberOperation,
    GetDatabaseNamesOperation, GetDatabaseRecordOperation, GetServerWideOperationStateOperation,
    ServerOperation,
};
use crate::server_wide::{CompactSettings, DatabaseLockMode, DatabaseRecord, DatabaseTopology};
use crate::util::TimeValue;
use bytes::Bytes;
use chrono::{DateTime, Duration as ChronoDuration, TimeZone, Utc};
use futures_util::{FutureExt, TryStreamExt, stream};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

static FIXTURES: LazyLock<Map<String, Value>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../tests/fixtures/commands/requests.json"
    ))
    .unwrap()
});

/// The cases checked so far, to assert at the end that none was skipped by accident.
static CHECKED: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(Mutex::default);

fn node(atomic: bool) -> ServerNode {
    let node = ServerNode::new("http://127.0.0.1:8080", "db");
    if atomic {
        node.update_server_version(Some("6.2"));
    }
    node
}

fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, s).unwrap()
}

fn ticks(value: DateTime<Utc>, ticks: i64) -> DateTime<Utc> {
    value + ChronoDuration::nanoseconds(ticks * 100)
}

fn check(case: &str, command: &impl RavenCommand, node: &ServerNode) {
    let expected = FIXTURES
        .get(case)
        .unwrap_or_else(|| panic!("no fixture named {case}"));
    let request = command.create_request(node).unwrap();

    // A multipart boundary is random; the fixture uses BOUNDARY.
    let boundary = request
        .headers
        .get("Content-Type")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("multipart/mixed; boundary=\""))
        .and_then(|v| v.strip_suffix('"'))
        .map(str::to_owned);
    let fix = |text: String| match &boundary {
        Some(boundary) => text.replace(boundary.as_str(), "BOUNDARY"),
        None => text,
    };

    assert_eq!(
        request.method.as_str(),
        expected["method"],
        "{case}: method"
    );
    assert_eq!(
        request.url,
        expected["url"].as_str().unwrap(),
        "{case}: url"
    );
    let headers: Map<String, Value> = request
        .headers
        .iter()
        .map(|(name, value)| {
            (
                canonical_header(name.as_str()),
                Value::String(fix(value.to_str().unwrap().to_owned())),
            )
        })
        .collect();
    assert_eq!(
        Value::Object(headers),
        expected["headers"],
        "{case}: headers"
    );
    let body = request.body.as_ref().map(|body| {
        let bytes = match body {
            // A multipart batch is streamed; its fixture parts are all in memory.
            RequestBody::Stream(stream) => stream
                .take()
                .expect("a body that was not sent")
                .try_collect::<Vec<Bytes>>()
                .now_or_never()
                .expect("a body that is ready")
                .unwrap()
                .concat(),
            other => other.as_bytes().to_vec(),
        };
        fix(String::from_utf8(bytes).unwrap())
    });
    assert_eq!(body.as_deref(), expected["body"].as_str(), "{case}: body");
    assert_eq!(
        command.is_read_request(),
        expected["is_read_request"],
        "{case}: is_read_request"
    );
    let response_type = match command.response_type() {
        ResponseType::Empty => "Empty",
        ResponseType::Object => "Object",
        ResponseType::Raw => "Raw",
    };
    assert_eq!(
        response_type, expected["response_type"],
        "{case}: response_type"
    );
    assert_eq!(
        command.selected_node_tag(),
        expected["selected_node_tag"].as_str(),
        "{case}: selected_node_tag"
    );
    assert_eq!(
        command.timeout().map(|t| format_time_span(&t)).as_deref(),
        expected["timeout"].as_str(),
        "{case}: timeout"
    );
    assert_eq!(
        command.raft_unique_request_id().is_some(),
        expected["raft"],
        "{case}: raft"
    );
    CHECKED.lock().unwrap().insert(case.to_owned());
}

fn canonical_header(name: &str) -> String {
    match name {
        "if-match" => "If-Match".to_owned(),
        "if-none-match" => "If-None-Match".to_owned(),
        "content-type" => "Content-Type".to_owned(),
        other => other.to_owned(),
    }
}

fn conventions() -> DocumentConventions {
    DocumentConventions::default()
}

fn maintenance<O: MaintenanceOperation>(operation: O) -> O::Command {
    operation.get_command(&conventions()).unwrap()
}

fn server<O: ServerOperation>(operation: O) -> O::Command {
    operation.get_command(&conventions()).unwrap()
}

fn operation<O: Operation>(operation: O) -> O::Command {
    let store = DocumentStore::builder()
        .urls(["http://127.0.0.1:8080"])
        .database("db")
        .initialize()
        .unwrap();
    operation
        .get_command(&store, &conventions(), &HttpCache::new(1024 * 1024))
        .unwrap()
}

fn batch(commands: Vec<Box<dyn CommandData>>) -> SingleNodeBatchCommand {
    SingleNodeBatchCommand::new(&conventions(), commands)
}

/// A batch built like the fixtures' (`UseHttpCompression = false`), for the multipart
/// requests, whose commands part the batch compresses itself.
fn uncompressed_batch(commands: Vec<Box<dyn CommandData>>) -> SingleNodeBatchCommand {
    let conventions = DocumentConventions::builder()
        .use_http_compression(false)
        .build()
        .unwrap();
    SingleNodeBatchCommand::new(&conventions, commands)
}

#[derive(Serialize)]
struct Named<'a> {
    #[serde(rename = "Name")]
    name: &'a str,
}

#[derive(Serialize)]
struct NameAge<'a> {
    #[serde(rename = "Name")]
    name: &'a str,
    #[serde(rename = "Age")]
    age: i32,
}

#[derive(Serialize)]
struct Object<'a> {
    #[serde(rename = "Object")]
    object: &'a str,
}

#[test]
fn document_commands() {
    let legacy = node(false);
    check(
        "get_documents_by_id",
        &GetDocumentsCommand::new("users/1 é")
            .includes(["Address.City", "Friends[]"])
            .metadata_only(true),
        &legacy,
    );
    check(
        "get_documents_by_id_plain",
        &GetDocumentsCommand::new("users/1"),
        &legacy,
    );
    check(
        "get_documents_by_ids",
        &GetDocumentsCommand::with_ids(["users/1", "users/2", "users/1", "a b/ü"])
            .unwrap()
            .includes(["Company"]),
        &legacy,
    );
    let long: Vec<String> = (0..120)
        .map(|i| format!("users/{i}-A"))
        .chain(["users/0-A".to_owned()])
        .collect();
    check(
        "get_documents_by_ids_long",
        &GetDocumentsCommand::with_ids(long).unwrap(),
        &legacy,
    );
    check(
        "get_documents_by_ids_1023",
        &GetDocumentsCommand::with_ids(["a".repeat(1023)]).unwrap(),
        &legacy,
    );
    check(
        "get_documents_by_ids_1024",
        &GetDocumentsCommand::with_ids(["a".repeat(1024)]).unwrap(),
        &legacy,
    );
    check(
        "get_documents_by_ids_unicode_long",
        &GetDocumentsCommand::with_ids((0..60).map(|i| format!("użytkownicy/{i}-ż"))).unwrap(),
        &legacy,
    );
    check(
        "get_documents_by_ids_with_includes",
        &GetDocumentsCommand::with_ids(["users/1"])
            .unwrap()
            .includes(["Company"])
            .counter_includes(["likes", "dis likes"])
            .revisions_include_by_change_vector(["A:1-x"])
            .revisions_include_before(ticks(utc(2024, 1, 2, 3, 4, 5), 1_234_567))
            .compare_exchange_value_includes(["key/1"])
            .metadata_only(true),
        &legacy,
    );
    check(
        "get_documents_by_ids_all_counters",
        &GetDocumentsCommand::with_ids(["users/1"])
            .unwrap()
            .include_all_counters(true),
        &legacy,
    );
    check(
        "get_documents_by_ids_time_series",
        &GetDocumentsCommand::with_ids(["users/1"])
            .unwrap()
            .time_series_includes([
                TimeSeriesRange::new("Heart Rate")
                    .from(utc(2024, 1, 1, 0, 0, 0))
                    .into(),
                TimeSeriesTimeRange::new(
                    "BloodPressure",
                    TimeValue::from_minutes(5),
                    TimeSeriesRangeType::Last,
                )
                .into(),
                TimeSeriesCountRange::new("Temperature", 3, TimeSeriesRangeType::Last).into(),
            ]),
        &legacy,
    );
    check(
        "get_documents_starts_with",
        &GetDocumentsCommand::starts_with("users/", 10, 25)
            .start_after("users/5")
            .matches("j*|k?")
            .exclude("x*")
            .metadata_only(true),
        &legacy,
    );
    check(
        "get_documents_starts_with_only",
        &GetDocumentsCommand::starts_with("users/", 0, 25),
        &legacy,
    );
    check(
        "get_documents_paging",
        &GetDocumentsCommand::page(0, 25),
        &legacy,
    );
    let mut cluster_wide = GetDocumentsCommand::new("users/1");
    cluster_wide.set_transaction_mode(TransactionMode::ClusterWide);
    check("get_documents_cluster_wide", &cluster_wide, &legacy);

    check(
        "head_document",
        &HeadDocumentCommand::new("users/1", Some("A:1-x")),
        &legacy,
    );
    check(
        "head_document_no_change_vector",
        &HeadDocumentCommand::new("users/1 é", None),
        &legacy,
    );
    check(
        "conditional_get_documents",
        &ConditionalGetDocumentsCommand::new("users/1 é", "A:1-x"),
        &legacy,
    );
    check(
        "put_document",
        &PutDocumentCommand::new("users/1 ü", Some("A:1-x"), &Named { name: "Marcin" }).unwrap(),
        &legacy,
    );
    check(
        "delete_document",
        &DeleteDocumentCommand::new("users/1 ü", Some("A:1-x")),
        &legacy,
    );
    check(
        "next_identity_for",
        &NextIdentityForCommand::new("users|/ é"),
        &legacy,
    );
    check(
        "seed_identity_for",
        &SeedIdentityForCommand::new("users", 5, false),
        &legacy,
    );
    check(
        "seed_identity_for_forced",
        &SeedIdentityForCommand::new("users", 5, true),
        &legacy,
    );
    check(
        "get_next_operation_id",
        &GetNextOperationIdCommand::new(),
        &legacy,
    );
    check(
        "kill_operation",
        &KillOperationCommand::new(5, Some("A")),
        &legacy,
    );
}

#[test]
fn operations() {
    let legacy = node(false);
    check(
        "get_operation_state",
        &maintenance(GetOperationStateOperation::new(5, Some("A"))),
        &legacy,
    );
    check(
        "get_server_wide_operation_state",
        &server(GetServerWideOperationStateOperation::new(5)),
        &legacy,
    );
    check(
        "get_statistics",
        &maintenance(GetStatisticsOperation::new()),
        &legacy,
    );
    check(
        "get_statistics_debug",
        &maintenance(GetStatisticsOperation::with_debug_tag(
            "failure=check",
            Some("A"),
        )),
        &legacy,
    );
    check(
        "get_identities",
        &maintenance(GetIdentitiesOperation::new()),
        &legacy,
    );
    check(
        "delete_by_query",
        &operation(DeleteByQueryOperation::new("from Users")),
        &legacy,
    );
    check(
        "delete_by_query_options",
        &operation(
            DeleteByQueryOperation::new(
                IndexQuery::new("from Users where Name = $name")
                    .with_parameter("name", "John")
                    .unwrap(),
            )
            .options(
                QueryOperationOptions::new()
                    .allow_stale(true)
                    .max_ops_per_second(100)
                    .unwrap()
                    .retrieve_details(true)
                    .stale_timeout(Duration::from_secs(10)),
            ),
        ),
        &legacy,
    );
    check(
        "patch_by_query",
        &operation(PatchByQueryOperation::new(
            "from Users update { this.X = 1 }",
        )),
        &legacy,
    );
}

#[test]
fn batches() {
    let legacy = node(false);
    let atomic = node(true);
    check(
        "batch_put",
        &batch(vec![Box::new(
            PutCommandData::new(
                "users/1",
                None,
                &NameAge {
                    name: "John",
                    age: 30,
                },
            )
            .unwrap(),
        )]),
        &legacy,
    );
    let full_put = || -> Box<dyn CommandData> {
        Box::new(
            PutCommandData::new("users/1", Some("A:1-x"), &Named { name: "John" })
                .unwrap()
                .original_change_vector(Some("A:0-y"))
                .force_revision_creation_strategy(ForceRevisionStrategy::Before),
        )
    };
    check("batch_put_full_legacy", &batch(vec![full_put()]), &legacy);
    check("batch_put_full_atomic", &batch(vec![full_put()]), &atomic);
    let delete =
        || -> Box<dyn CommandData> { Box::new(DeleteCommandData::new("users/2", Some("A:1-x"))) };
    check("batch_delete_legacy", &batch(vec![delete()]), &legacy);
    check("batch_delete_atomic", &batch(vec![delete()]), &atomic);
    check(
        "batch_delete_prefixed",
        &batch(vec![Box::new(DeletePrefixedCommandData::new("orders/"))]),
        &legacy,
    );
    check(
        "batch_patch",
        &batch(vec![Box::new(
            PatchCommandData::new(
                "users/3",
                Some("A:3-z"),
                PatchRequest::new("this.Name = args.name;")
                    .with_value("name", "Jane")
                    .with_value("tags", vec!["a", "b"])
                    .with_value("n", 5)
                    .with_value("d", 1.5)
                    .with_value("nothing", Value::Null),
            )
            .patch_if_missing(PatchRequest::new("this.Name = 'x'"))
            .create_if_missing(&Named { name: "Created" })
            .unwrap(),
        )]),
        &legacy,
    );
    check(
        "batch_patch_simple",
        &batch(vec![Box::new(PatchCommandData::new(
            "users/3",
            None,
            PatchRequest::new("this.X = 1"),
        ))]),
        &legacy,
    );
    check(
        "batch_batch_patch",
        &batch(vec![Box::new(
            BatchPatchCommandData::with_change_vectors(
                [
                    ("users/1".to_owned(), None),
                    ("users/2".to_owned(), Some("A:2-x".to_owned())),
                ],
                PatchRequest::new("this.X = 1"),
                None,
            )
            .unwrap(),
        )]),
        &legacy,
    );
    check(
        "batch_copy_attachment",
        &batch(vec![Box::new(
            CopyAttachmentCommandData::new(
                "users/1",
                "photo.png",
                "users/2",
                "copy.png",
                Some("A:1-x"),
            )
            .unwrap(),
        )]),
        &legacy,
    );
    check(
        "batch_move_attachment",
        &batch(vec![Box::new(
            MoveAttachmentCommandData::new("users/1", "photo.png", "users/2", "moved.png", None)
                .unwrap(),
        )]),
        &legacy,
    );
    check(
        "batch_delete_attachment",
        &batch(vec![Box::new(
            DeleteAttachmentCommandData::new("users/1", "photo.png", None).unwrap(),
        )]),
        &legacy,
    );
    check(
        "batch_put_attachment",
        &uncompressed_batch(vec![Box::new(
            PutAttachmentCommandData::new(
                "users/1",
                "photo.png",
                vec![1u8, 2, 3, 4],
                Some("image/png"),
                None,
            )
            .unwrap(),
        )]),
        &legacy,
    );
    // The second attachment is a stream, as every attachment is in C#.
    check(
        "batch_put_attachments",
        &uncompressed_batch(vec![
            Box::new(PutCommandData::new("users/1", None, &Named { name: "John" }).unwrap()),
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
                    StreamBody::new(stream::iter([Ok(Bytes::from_static(b"hello"))])),
                    None,
                    Some("A:5-q"),
                )
                .unwrap(),
            ),
        ]),
        &legacy,
    );
    check(
        "batch_counters",
        &batch(vec![Box::new(
            CountersBatchCommandData::new(
                "users/1",
                vec![
                    CounterOperation::increment("likes", 5),
                    CounterOperation::delete("dislikes"),
                ],
            )
            .unwrap(),
        )]),
        &legacy,
    );
    check(
        "batch_time_series",
        &batch(vec![Box::new(
            TimeSeriesBatchCommandData::new(
                "users/1",
                "Heartrate",
                vec![
                    AppendOperation::new(utc(2024, 1, 1, 0, 0, 1), vec![61.0]),
                    AppendOperation::new(
                        ticks(utc(2024, 1, 1, 0, 0, 0), 1_234_567),
                        vec![59.0, 60.5],
                    )
                    .with_tag("watches/fitbit"),
                ],
                vec![DeleteOperation::new(Some(utc(2024, 1, 1, 0, 0, 0)), None)],
            )
            .unwrap(),
        )]),
        &legacy,
    );
    check(
        "batch_incremental_time_series",
        &batch(vec![Box::new(
            IncrementalTimeSeriesBatchCommandData::new(
                "users/1",
                "INC:Downloads",
                vec![
                    IncrementOperation::new(utc(2024, 1, 1, 0, 0, 0), vec![1.0]),
                    IncrementOperation::new(utc(2024, 1, 1, 0, 0, 0), vec![2.0]),
                ],
            )
            .unwrap(),
        )]),
        &legacy,
    );
    check(
        "batch_copy_time_series",
        &batch(vec![Box::new(
            CopyTimeSeriesCommandData::new(
                "users/1",
                "Heartrate",
                "users/2",
                "Heartrate2",
                Some(utc(2024, 1, 1, 0, 0, 0)),
                None,
            )
            .unwrap(),
        )]),
        &legacy,
    );
    check(
        "batch_put_compare_exchange",
        &batch(vec![Box::new(
            PutCompareExchangeCommandData::new("emails/a@b.c", &Object { object: "users/1" }, 0)
                .unwrap(),
        )]),
        &legacy,
    );
    check(
        "batch_delete_compare_exchange",
        &batch(vec![Box::new(DeleteCompareExchangeCommandData::new(
            "emails/a@b.c",
            5,
        ))]),
        &legacy,
    );
    check(
        "batch_force_revision",
        &batch(vec![Box::new(ForceRevisionCommandData::new("users/1"))]),
        &legacy,
    );
    check(
        "batch_json_patch",
        &batch(vec![Box::new(JsonPatchCommandData::new(
            "users/1",
            JsonPatchDocument::new()
                .add("/Name", "x")
                .unwrap()
                .remove("/Age"),
        ))]),
        &legacy,
    );
    check(
        "batch_put_attachment_remote",
        &uncompressed_batch(vec![Box::new(
            PutAttachmentCommandData::new(
                "users/1",
                "photo.png",
                vec![1u8, 2, 3, 4],
                Some("image/png"),
                None,
            )
            .unwrap()
            .with_remote_parameters(
                RemoteAttachmentParameters::new(
                    "my-s3",
                    ticks(utc(2025, 1, 2, 3, 4, 5), 1_234_567),
                )
                .unwrap(),
            ),
        )]),
        &legacy,
    );
    check(
        "batch_put_skip_overwrite_if_unchanged",
        &batch(vec![Box::new(
            PutCommandData::new("users/1", None, &Named { name: "John" })
                .unwrap()
                .skip_overwrite_if_unchanged(true),
        )]),
        &legacy,
    );
    check(
        "batch_track_changes",
        &batch(vec![
            Box::new(PutCommandData::new("users/1", None, &Named { name: "John" }).unwrap()),
            Box::new(BatchTrackChangesCommandData::new(
                vec![
                    ("users/1".to_owned(), Some("A:1-x".to_owned())),
                    ("users/2".to_owned(), Some("A:2-y".to_owned())),
                    ("users/3".to_owned(), Some("A:3-z".to_owned())),
                ],
                ["users/2".to_owned()],
            )),
        ]),
        &legacy,
    );
    let force = || -> Vec<Box<dyn CommandData>> {
        vec![Box::new(ForceRevisionCommandData::new("users/1"))]
    };
    check(
        "batch_options",
        &batch(force()).options(
            BatchOptions::new()
                .with_request_timeout(Duration::from_secs(30))
                .with_replication(
                    ReplicationBatchOptions::new(Duration::from_secs(30))
                        .replicas(2)
                        .throw_on_timeout(true),
                )
                .with_indexes(
                    IndexBatchOptions::new(Duration::from_secs(15))
                        .throw_on_timeout(false)
                        .indexes(["Users/ByName", "Orders Totals"]),
                )
                .with_sharding(ShardedBatchOptions::new(
                    ShardedBatchBehavior::NonTransactionalMultiBucket,
                )),
        ),
        &legacy,
    );
    check(
        "batch_options_majority",
        &batch(force()).options(
            BatchOptions::new().with_replication(
                ReplicationBatchOptions::new(Duration::from_millis(60_500))
                    .majority(true)
                    .throw_on_timeout(false),
            ),
        ),
        &legacy,
    );
    check(
        "batch_options_indexes_days",
        &batch(force()).options(
            BatchOptions::new()
                .with_indexes(
                    IndexBatchOptions::new(Duration::from_secs(26 * 3600)).throw_on_timeout(true),
                )
                .with_sharding(ShardedBatchOptions::new(ShardedBatchBehavior::Default)),
        ),
        &legacy,
    );
    check(
        "batch_transaction_mode",
        &batch(vec![Box::new(
            PutCommandData::new("users/1", None, &Named { name: "John" }).unwrap(),
        )])
        .transaction_mode(TransactionMode::ClusterWide),
        &legacy,
    );
    let cluster_commands = || -> Vec<Box<dyn CommandData>> {
        vec![
            Box::new(PutCommandData::new("users/1", None, &Named { name: "John" }).unwrap()),
            Box::new(
                PutCompareExchangeCommandData::new(
                    "emails/a@b.c",
                    &Object { object: "users/1" },
                    0,
                )
                .unwrap(),
            ),
        ]
    };
    check(
        "batch_cluster_wide",
        &SingleNodeBatchCommand::cluster_wide(&conventions(), cluster_commands(), None, Some(true)),
        &legacy,
    );
    check(
        "batch_cluster_wide_default",
        &SingleNodeBatchCommand::cluster_wide(&conventions(), cluster_commands(), None, None),
        &atomic,
    );
}

#[test]
fn server_operations() {
    let legacy = node(false);
    check(
        "create_database",
        &server(CreateDatabaseOperation::new(DatabaseRecord::new("db")).unwrap()),
        &legacy,
    );
    let mut record = DatabaseRecord::new("db");
    record
        .settings
        .insert("Indexing.MapBatchSize".into(), "1".into());
    record.topology = Some(DatabaseTopology {
        members: vec!["A".into()],
        ..DatabaseTopology::new()
    });
    check(
        "create_database_replication_factor",
        &server(CreateDatabaseOperation::with_replication_factor(record, 3).unwrap()),
        &legacy,
    );
    check(
        "create_database_builder",
        &server(
            CreateDatabaseOperation::new(
                DatabaseRecordBuilder::regular("db")
                    .unwrap()
                    .with_topology(|t| {
                        t.add_node("A")?
                            .add_node("B")?
                            .enable_dynamic_nodes_distribution()
                    })
                    .unwrap()
                    .encrypted()
                    .with_lock_mode(DatabaseLockMode::PreventDeletesError)
                    .with_settings([("a", "b")])
                    .disabled(),
            )
            .unwrap(),
        ),
        &legacy,
    );
    check(
        "create_database_builder_replication_factor",
        &server(
            CreateDatabaseOperation::new(
                DatabaseRecordBuilder::regular("db")
                    .unwrap()
                    .with_replication_factor(2),
            )
            .unwrap(),
        ),
        &legacy,
    );
    check(
        "delete_databases",
        &server(
            DeleteDatabasesOperation::new("db", true)
                .from_node("A")
                .time_to_wait_for_confirmation(Duration::from_secs(30)),
        ),
        &legacy,
    );
    check(
        "delete_databases_parameters",
        &server(
            DeleteDatabasesOperation::with_parameters(DeleteDatabasesParameters::new(
                ["a", "b"],
                false,
            ))
            .unwrap(),
        ),
        &legacy,
    );
    check(
        "get_database_record",
        &server(GetDatabaseRecordOperation::new("db")),
        &legacy,
    );
    check(
        "get_build_number",
        &server(GetBuildNumberOperation::new()),
        &legacy,
    );
    check(
        "get_database_names",
        &server(GetDatabaseNamesOperation::new(0, 25)),
        &legacy,
    );
    check(
        "compact_database",
        &server(CompactDatabaseOperation::new(
            CompactSettings::new("db")
                .documents(true)
                .indexes(["Users/ByName"])
                .skip_optimize_indexes(false),
        )),
        &legacy,
    );
}

macro_rules! response {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../tests/fixtures/commands/responses/",
            $name
        ))
    };
}

/// Feeds the responses captured from a 6.2.24 server to the commands that read them.
#[tokio::test]
async fn reads_captured_responses() {
    use crate::http::RavenResponse;
    use http::{HeaderMap, HeaderValue, StatusCode};

    let mut get = GetDocumentsCommand::with_ids(["users/1"]).unwrap();
    get.set_response(Some(response!("get_documents_with_includes.json")), false)
        .unwrap();
    let result = get.into_result().unwrap();
    assert_eq!(result.results.len(), 1);
    assert!(result.includes.contains_key("companies/1"));
    for name in [
        &response!("get_documents_post.json")[..],
        &response!("get_documents_by_ids.json")[..],
        &response!("get_documents_starts_with.json")[..],
    ] {
        let mut get = GetDocumentsCommand::page(0, 25);
        get.set_response(Some(name), false).unwrap();
        assert!(!get.into_result().unwrap().results.is_empty());
    }

    let mut put = PutDocumentCommand::new("users/1", None, &Named { name: "John" }).unwrap();
    put.set_response(Some(response!("put_document.json")), false)
        .unwrap();
    let put = put.into_result();
    assert_eq!(put.id, "users/1");
    assert_eq!(
        put.change_vector.as_deref(),
        Some("A:1-pE9REhZYG0W4NjaJBLHQsg")
    );

    // HEAD: the change vector comes from the ETag header (head_document.headers.txt).
    let mut headers = HeaderMap::new();
    headers.insert(
        "ETag",
        HeaderValue::from_static("\"A:6-pE9REhZYG0W4NjaJBLHQsg\""),
    );
    let mut head = HeadDocumentCommand::new("users/1", None);
    head.process_response(
        &HttpCache::new(1024),
        RavenResponse::from_bytes("u", StatusCode::OK, headers.clone(), Vec::new()),
        "u",
    )
    .await
    .unwrap();
    assert_eq!(
        head.into_result().as_deref(),
        Some("A:6-pE9REhZYG0W4NjaJBLHQsg")
    );

    let mut conditional = ConditionalGetDocumentsCommand::new("users/1", "A:1-x");
    conditional
        .process_response(
            &HttpCache::new(1024),
            RavenResponse::from_bytes(
                "u",
                StatusCode::OK,
                headers,
                &response!("conditional_get.json")[..],
            ),
            "u",
        )
        .await
        .unwrap();
    let conditional = conditional.into_result().unwrap();
    assert_eq!(conditional.results.len(), 1);
    assert_eq!(
        conditional.change_vector.as_deref(),
        Some("\"A:6-pE9REhZYG0W4NjaJBLHQsg\"")
    );

    let mut next = NextIdentityForCommand::new("users");
    next.set_response(Some(response!("next_identity.json")), false)
        .unwrap();
    assert_eq!(next.into_result(), 1);
    let mut seed = SeedIdentityForCommand::new("users", 50, false);
    seed.set_response(Some(response!("seed_identity.json")), false)
        .unwrap();
    assert_eq!(seed.into_result(), 50);
    let mut next_id = GetNextOperationIdCommand::new();
    next_id
        .set_response(Some(response!("next_operation_id.json")), false)
        .unwrap();
    assert_eq!(next_id.node_tag(), Some("A"));
    assert_eq!(next_id.into_result(), 1);

    let mut cluster = SingleNodeBatchCommand::cluster_wide(&conventions(), Vec::new(), None, None);
    cluster
        .set_response(Some(response!("batch_cluster_wide.json")), false)
        .unwrap();
    let cluster = cluster.into_result();
    assert_eq!(cluster.transaction_index, Some(10));
    assert_eq!(cluster.results[1]["Type"], "CompareExchangePUT");

    let mut compact = server(CompactDatabaseOperation::new(CompactSettings::new("db")));
    compact
        .set_response(Some(response!("compact_operation_id_result.json")), false)
        .unwrap();
    let compact = compact.into_result();
    assert_eq!(compact.operation_id, 1);
    assert_eq!(compact.operation_node_tag.as_deref(), Some("A"));

    // A missing operation state is a 404 with an empty body (operation_state_missing.txt);
    // the executor turns a 404 into set_response(None).
    let mut state = maintenance(GetOperationStateOperation::new(999_999, None));
    state.set_response(None, false).unwrap();
    assert!(state.into_result().is_none());

    let mut names = server(GetDatabaseNamesOperation::new(0, 25));
    names
        .set_response(Some(response!("database_names.json")), false)
        .unwrap();
    assert_eq!(names.into_result(), ["fixtures"]);
    let mut created =
        server(CreateDatabaseOperation::new(DatabaseRecord::new("fixtures2")).unwrap());
    created
        .set_response(Some(response!("database_put_result.json")), false)
        .unwrap();
    let created = created.into_result();
    assert_eq!(created.raft_command_index, 4);
    assert_eq!(created.nodes_added_to, ["http://127.0.0.1:20080"]);
    assert_eq!(created.topology.unwrap().members, ["A"]);
    let mut deleted = server(DeleteDatabasesOperation::new("fixtures2", true));
    deleted
        .set_response(Some(response!("delete_database_result.json")), false)
        .unwrap();
    assert_eq!(deleted.into_result().raft_command_index, 6);
}

/// Every fixture is checked by one of the tests above.
#[test]
fn every_fixture_has_a_check() {
    document_commands();
    operations();
    batches();
    server_operations();
    let checked = CHECKED.lock().unwrap();
    let missing: Vec<_> = FIXTURES
        .keys()
        .filter(|case| !checked.contains(*case))
        .collect();
    assert!(missing.is_empty(), "fixtures without a check: {missing:?}");
}
