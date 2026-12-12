//! Checks every request in `tests/fixtures/indexes/requests.json` against the Rust command
//! built from the same inputs, and reads the responses in `tests/fixtures/indexes/responses`.
//! The requests were captured from `RavenDB.Client` 7.2.11 (the generator is in
//! `tests/fixtures/indexes/generator`), the responses from a 7.2.11 server (see the README
//! there); the inputs of each case are repeated here.

use super::*;
use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::test_tasks::{DtosByVector, UsersByName, UsersByNameJs};
use crate::documents::indexes::{
    IndexCreation, IndexCreationTask, IndexDefinition, IndexLockMode, IndexPriority,
    IndexResetMode, IndexRunningStatus, IndexType,
};
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Error;
use crate::http::{RavenCommand, ResponseType, ServerNode};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::sync::{LazyLock, Mutex};

static FIXTURES: LazyLock<Map<String, Value>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../tests/fixtures/indexes/requests.json"
    ))
    .unwrap()
});

static CHECKED: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(Mutex::default);

fn node() -> ServerNode {
    ServerNode::new("http://127.0.0.1:8080", "db")
}

fn conventions() -> DocumentConventions {
    DocumentConventions::default()
}

fn command<O: MaintenanceOperation>(operation: O) -> O::Command {
    operation.get_command(&conventions()).unwrap()
}

fn check(case: &str, command: &impl RavenCommand) {
    let expected = FIXTURES
        .get(case)
        .unwrap_or_else(|| panic!("no fixture named {case}"));
    let request = command.create_request(&node()).unwrap();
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
                name.as_str().to_owned(),
                Value::String(value.to_str().unwrap().to_owned()),
            )
        })
        .collect();
    assert_eq!(
        Value::Object(headers),
        expected["headers"],
        "{case}: headers"
    );
    let body = request
        .body
        .as_ref()
        .map(|b| String::from_utf8(b.as_bytes().to_vec()).unwrap());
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
    assert!(command.timeout().is_none() && expected["timeout"].is_null());
    assert_eq!(
        command.raft_unique_request_id().is_some(),
        expected["raft"],
        "{case}: raft"
    );
    CHECKED.lock().unwrap().insert(case.to_owned());
}

/// A case where C# throws: the Rust error has C#'s message (without the exception type).
fn check_error(case: &str, error: Error) {
    let expected = FIXTURES
        .get(case)
        .unwrap_or_else(|| panic!("no fixture named {case}"))["error"]
        .as_str()
        .unwrap();
    let (kind, message) = expected.split_once(": ").unwrap();
    assert_eq!(error.to_string(), message, "{case}: message");
    match kind {
        "ArgumentNullException" | "ArgumentException" => {
            assert!(
                matches!(error, Error::InvalidArgument { .. }),
                "{case}: {error:?}"
            )
        }
        "InvalidOperationException" => {
            assert!(
                matches!(error, Error::InvalidOperation { .. }),
                "{case}: {error:?}"
            )
        }
        other => panic!("{case}: unexpected {other}"),
    }
    CHECKED.lock().unwrap().insert(case.to_owned());
}

fn simple() -> IndexDefinition {
    IndexDefinition::builder("Users/ByName")
        .map("from u in docs.Users select new { u.Name }")
        .build()
        .unwrap()
}

fn js() -> IndexDefinition {
    IndexDefinition::builder("Users/ByNameJs")
        .map("map('Users', function (u) { return { Name: u.Name }; })")
        .build()
        .unwrap()
}

const NAME: &str = "Users/ByName é";
const NAMES: [&str; 2] = ["Users/ByName", "a b+c"];

#[test]
fn put_indexes() {
    check(
        "put_indexes",
        &command(PutIndexesOperation::new([simple()])),
    );
    check(
        "put_indexes_mixed",
        &command(PutIndexesOperation::new([simple(), js()])),
    );
    check(
        "put_indexes_javascript",
        &command(PutIndexesOperation::new([js()])),
    );

    let mut no_name = IndexDefinition::new();
    no_name.maps.insert("from u in docs.Users select u".into());
    let get = |op: PutIndexesOperation| op.get_command(&conventions()).unwrap_err();
    check_error(
        "put_indexes_no_name",
        get(PutIndexesOperation::new([no_name])),
    );
    check_error("put_indexes_none", get(PutIndexesOperation::new([])));
    let mut no_maps = IndexDefinition::new();
    no_maps.name = "x".into();
    check_error(
        "put_indexes_no_maps",
        get(PutIndexesOperation::new([no_maps])),
    );

    let tasks: [&dyn IndexCreationTask; 2] = [&UsersByName, &UsersByNameJs];
    let indexes = IndexCreation::create_indexes_to_add(&tasks, &conventions()).unwrap();
    check(
        "index_creation_put",
        &command(PutIndexesOperation::new(indexes)),
    );

    // 7.2: vector fields.
    let tasks: [&dyn IndexCreationTask; 1] = [&DtosByVector];
    let indexes = IndexCreation::create_indexes_to_add(&tasks, &conventions()).unwrap();
    check(
        "index_creation_put_vector",
        &command(PutIndexesOperation::new(indexes)),
    );
}

#[test]
fn get_indexes() {
    check("get_index", &command(GetIndexOperation::new(NAME)));
    check("get_indexes", &command(GetIndexesOperation::new(5, 10)));
    check(
        "get_index_names",
        &command(GetIndexNamesOperation::new(0, 25)),
    );
    check(
        "get_index_statistics",
        &command(GetIndexStatisticsOperation::new(NAME)),
    );
    check(
        "get_indexes_statistics",
        &command(GetIndexesStatisticsOperation::new()),
    );
    check(
        "get_indexing_status",
        &command(GetIndexingStatusOperation::new()),
    );
    check(
        "get_index_performance_statistics",
        &command(GetIndexPerformanceStatisticsOperation::new()),
    );
    check(
        "get_index_performance_statistics_names",
        &command(GetIndexPerformanceStatisticsOperation::for_indexes(NAMES)),
    );
}

#[test]
fn index_errors() {
    check("get_index_errors", &command(GetIndexErrorsOperation::new()));
    check(
        "get_index_errors_names",
        &command(GetIndexErrorsOperation::for_indexes(NAMES)),
    );
    check(
        "get_index_errors_empty_names",
        &command(GetIndexErrorsOperation::for_indexes(Vec::<String>::new())),
    );
    check(
        "delete_index_errors",
        &command(DeleteIndexErrorsOperation::new()),
    );
    check(
        "delete_index_errors_names",
        &command(DeleteIndexErrorsOperation::for_indexes(NAMES)),
    );
}

#[test]
fn index_state() {
    check("delete_index", &command(DeleteIndexOperation::new(NAME)));
    check("disable_index", &command(DisableIndexOperation::new(NAME)));
    check(
        "disable_index_cluster_wide",
        &command(DisableIndexOperation::new("Users/ByName").cluster_wide(true)),
    );
    check("enable_index", &command(EnableIndexOperation::new(NAME)));
    check(
        "enable_index_cluster_wide",
        &command(EnableIndexOperation::new("Users/ByName").cluster_wide(true)),
    );
    check("reset_index", &command(ResetIndexOperation::new(NAME)));
    check(
        "reset_index_in_place",
        &command(ResetIndexOperation::with_mode(
            "Users/ByName",
            IndexResetMode::InPlace,
        )),
    );
    check(
        "reset_index_side_by_side",
        &command(ResetIndexOperation::with_mode(
            "Users/ByName",
            IndexResetMode::SideBySide,
        )),
    );
    check("start_index", &command(StartIndexOperation::new(NAME)));
    check("stop_index", &command(StopIndexOperation::new(NAME)));
    check("start_indexing", &command(StartIndexingOperation::new()));
    check("stop_indexing", &command(StopIndexingOperation::new()));
}

#[test]
fn lock_and_priority() {
    check(
        "set_indexes_lock",
        &command(SetIndexesLockOperation::new(
            "Users/ByName",
            IndexLockMode::LockedIgnore,
        )),
    );
    check(
        "set_indexes_lock_parameters",
        &command(SetIndexesLockOperation::for_indexes(
            ["Users/ByName", "Orders/Totals"],
            IndexLockMode::LockedError,
        )),
    );
    check_error(
        "set_indexes_lock_auto",
        SetIndexesLockOperation::new("auto/Users/ByName", IndexLockMode::Unlock)
            .get_command(&conventions())
            .unwrap_err(),
    );
    check_error(
        "set_indexes_lock_empty",
        SetIndexesLockOperation::for_indexes(Vec::<String>::new(), IndexLockMode::Unlock)
            .get_command(&conventions())
            .unwrap_err(),
    );
    check(
        "set_indexes_priority",
        &command(SetIndexesPriorityOperation::new(
            "Users/ByName",
            IndexPriority::Low,
        )),
    );
    check(
        "set_indexes_priority_parameters",
        &command(SetIndexesPriorityOperation::for_indexes(
            ["Users/ByName", "Auto/Users/ByAge"],
            IndexPriority::High,
        )),
    );
    check_error(
        "set_indexes_priority_empty",
        SetIndexesPriorityOperation::for_indexes(Vec::<String>::new(), IndexPriority::Low)
            .get_command(&conventions())
            .unwrap_err(),
    );
}

#[test]
fn terms_and_has_changed() {
    check(
        "get_terms",
        &command(GetTermsOperation::new(NAME, "Name x")),
    );
    check(
        "get_terms_from",
        &command(
            GetTermsOperation::new("Users/ByName", "Name")
                .from_value("a b/c")
                .page_size(128),
        ),
    );
    check(
        "index_has_changed",
        &command(IndexHasChangedOperation::new(simple())),
    );
    let mut blank = IndexDefinition::new();
    blank.name = " ".into();
    blank.maps.insert("from u in docs.Users select u".into());
    check_error(
        "index_has_changed_no_name",
        IndexHasChangedOperation::new(blank)
            .get_command(&conventions())
            .unwrap_err(),
    );
}

#[test]
fn every_fixture_is_checked() {
    put_indexes();
    get_indexes();
    index_errors();
    index_state();
    lock_and_priority();
    terms_and_has_changed();
    let checked = CHECKED.lock().unwrap();
    let missing: Vec<&String> = FIXTURES.keys().filter(|k| !checked.contains(*k)).collect();
    assert!(missing.is_empty(), "unchecked fixtures: {missing:?}");
}

// ----- responses captured from a 7.2.11 server -----

fn response(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/indexes/responses/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn respond<C: RavenCommand>(mut command: C, name: &str) -> C::Result {
    command.set_response(Some(&response(name)), false).unwrap();
    command.into_result()
}

#[test]
fn reads_server_responses() {
    let results = respond(
        command(PutIndexesOperation::new([simple()])),
        "put_indexes_result",
    );
    assert_eq!(results[0].index.as_deref(), Some("Users/ByName"));
    assert!(results[0].raft_command_index > 0);

    let definition = respond(command(GetIndexOperation::new("Users/ByName")), "get_index").unwrap();
    assert_eq!(definition.name, "Users/ByName");
    assert_eq!(definition.index_type().unwrap(), IndexType::Map);

    let definitions = respond(command(GetIndexesOperation::new(0, 100)), "get_indexes");
    assert!(definitions.len() >= 5);
    assert!(definitions.iter().any(|d| d.name == "Users/CountByLastName"
        && d.index_type().unwrap() == IndexType::MapReduce
        && d.output_reduce_to_collection.as_deref() == Some("LastNameCounts")));
    assert!(
        definitions
            .iter()
            .any(|d| d.source_type().unwrap()
                == crate::documents::indexes::IndexSourceType::Counters)
    );

    let names = respond(
        command(GetIndexNamesOperation::new(0, 100)),
        "get_index_names",
    );
    assert!(names.contains(&"Users/ByName".to_owned()));

    let stats = respond(
        command(GetIndexStatisticsOperation::new("Users/CountByLastName")),
        "get_index_statistics",
    );
    assert_eq!(stats.name.as_deref(), Some("Users/CountByLastName"));

    let all_stats = respond(
        command(GetIndexesStatisticsOperation::new()),
        "get_indexes_statistics",
    );
    assert!(all_stats.len() >= 5);
    assert!(
        all_stats
            .iter()
            .any(|s| s.index_type == IndexType::JavaScriptMap)
    );

    let status = respond(
        command(GetIndexingStatusOperation::new()),
        "get_indexing_status",
    );
    assert_eq!(status.status, IndexRunningStatus::Running);
    assert!(!status.indexes.is_empty());

    let errors = respond(command(GetIndexErrorsOperation::new()), "get_index_errors");
    let failing = errors
        .iter()
        .find(|e| e.name.as_deref() == Some("Users/Failing"))
        .unwrap();
    assert!(!failing.errors.is_empty());
    assert!(failing.errors[0].to_string().contains("Document: users/2"));

    let terms = respond(
        command(GetTermsOperation::new("Users/ByName", "Name")),
        "get_terms",
    );
    assert_eq!(terms, ["arek", "fitzchak"]);

    let performance = respond(
        command(GetIndexPerformanceStatisticsOperation::new()),
        "get_index_performance_statistics",
    );
    assert!(!performance[0].performance.is_empty());
    assert!(performance[0].performance[0].details.is_some());

    assert!(respond(
        command(IndexHasChangedOperation::new(simple())),
        "index_has_changed"
    ));
}

#[test]
fn reads_vector_fields_and_schema_definitions_from_the_server() {
    use crate::documents::indexes::vector::VectorEmbeddingType;
    // The server writes NumberOfEdges and NumberOfCandidatesForIndexing as strings here.
    let definition = respond(
        command(GetIndexOperation::new("Dtos/ByVector")),
        "get_index_vector",
    )
    .unwrap();
    let vector = definition.fields["Embedding"].vector.as_ref().unwrap();
    assert_eq!(vector.dimensions, Some(3));
    assert_eq!(vector.source_embedding_type, VectorEmbeddingType::Single);
    assert_eq!(vector.destination_embedding_type, VectorEmbeddingType::Int8);
    assert_eq!(vector.number_of_edges, Some(10));
    assert_eq!(vector.number_of_candidates_for_indexing, Some(20));
    let plain = definition.fields["Plain"].vector.as_ref().unwrap();
    assert_eq!(
        *plain,
        crate::documents::indexes::vector::VectorOptions::new()
    );
    assert_eq!(definition.schema_definitions, None);

    let definition = respond(
        command(GetIndexOperation::new("Users/SchemaErrors")),
        "get_index_schema_definitions",
    )
    .unwrap();
    let schemas = definition.schema_definitions.as_ref().unwrap();
    assert_eq!(
        schemas.value("Users"),
        Some(r#"{"properties": {"Name": {"maxLength": 5}}}"#)
    );
    assert_eq!(definition.fields["Errors"].vector, None);
}

#[test]
fn rejects_invalid_responses() {
    let mut stats = command(GetIndexStatisticsOperation::new("x"));
    assert!(stats.set_response(None, false).is_err());
    assert!(
        stats
            .set_response(Some(br#"{"Results":[]}"#), false)
            .is_err()
    );

    let mut get = command(GetIndexOperation::new("x"));
    get.set_response(None, false).unwrap();
    assert!(get.into_result().is_none());

    let mut changed = command(IndexHasChangedOperation::new(simple()));
    assert!(changed.set_response(Some(b"{}"), false).is_err());
}
