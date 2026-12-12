//! Schema validation (RavenDB 7.2): configure JSON schemas per collection, read them back,
//! have the server refuse documents that break them, and validate stored documents in a
//! background operation.
//!
//! Ported from the Node.js client's `test/Ported/SchemaValidationBasicTests.ts` (MIT) and the
//! Python client's `ravendb/tests/operations_tests/test_schema_validation.py` (MIT).
//! Validating stored documents works on an unlicensed server; configuring schemas needs a
//! license.

#![cfg_attr(not(feature = "licensed-tests"), allow(unused_imports, dead_code))]

use ravendb_client::documents::operations::OperationResult;
use ravendb_client::documents::operations::schema_validation::{
    ConfigureSchemaValidationOperation, GetSchemaValidationConfigurationOperation,
    SchemaDefinition, SchemaValidationConfiguration, StartSchemaValidationOperation,
    StartSchemaValidationParameters, ValidateSchemaResult,
};
use ravendb_client::documents::session::TransactionMode;
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::GetDatabaseRecordOperation;
use serde::{Deserialize, Serialize};
use std::time::Duration;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

const TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
struct User {
    #[serde(default, skip_serializing)]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    age: Option<i64>,
}

fn aged(age: i64) -> User {
    User {
        age: Some(age),
        ..User::default()
    }
}

/// `getUserSchema` of the Node.js tests: an integer age from 21 to 67.
fn age_schema() -> String {
    serde_json::json!({
        "type": "object",
        "properties": { "age": { "type": "integer", "minimum": 21, "maximum": 67 } },
        "required": ["age"],
    })
    .to_string()
}

/// `_SCHEMA_REQUIRE_NAME` of the Python tests.
fn name_schema() -> String {
    serde_json::json!({
        "type": "object",
        "properties": { "name": { "type": "string" } },
        "required": ["name"],
    })
    .to_string()
}

async fn store_one(store: &DocumentStore, user: User) -> Result<()> {
    let mut session = store.open_session()?;
    session.store(user).await?;
    session.save_changes().await
}

async fn store_cluster_wide(store: &DocumentStore, user: User, id: &str) -> Result<()> {
    let mut session = store
        .open_session_with(SessionOptions::new().transaction_mode(TransactionMode::ClusterWide))?;
    session.store_with_id(user, id)?;
    session.save_changes().await
}

async fn configure(
    store: &DocumentStore,
    configuration: SchemaValidationConfiguration,
) -> Result<()> {
    store
        .maintenance()
        .send(ConfigureSchemaValidationOperation::new(configuration))
        .await?;
    Ok(())
}

async fn current(store: &DocumentStore) -> Result<SchemaValidationConfiguration> {
    Ok(store
        .maintenance()
        .send(GetSchemaValidationConfigurationOperation::new())
        .await?
        .expect("the server returns the configuration"))
}

fn assert_refused(result: Result<()>, value: &str) {
    match result {
        Err(Error::SchemaValidation { message, .. }) => {
            assert!(message.contains(value), "{message}");
            assert!(message.contains("age"), "{message}");
        }
        other => panic!("expected a schema validation error, got {other:?}"),
    }
}

async fn validate(
    store: &DocumentStore,
    parameters: StartSchemaValidationParameters,
) -> std::result::Result<ValidateSchemaResult, Box<dyn std::error::Error>> {
    let operation = store
        .maintenance()
        .start(StartSchemaValidationOperation::new(parameters)?)
        .await?;
    match operation.wait_for_completion_with_timeout(TIMEOUT).await? {
        Some(OperationResult::ValidateSchema(result)) => Ok(*result),
        other => Err(format!("expected a schema validation result, got {other:?}").into()),
    }
}

// Port of SchemaValidationBasicTests.ts "store - Users collection" and "disable schema after
// creation", plus the configuration in the database record.
// Needs a license: an unlicensed server refuses to configure schema validation.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn the_server_refuses_documents_that_break_the_schema() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let configuration = SchemaValidationConfiguration::new()
        .with_validator("Users", SchemaDefinition::new(age_schema()))
        .with_validator("Orders", SchemaDefinition::new(age_schema()));
    configure(&store, configuration.clone()).await?;

    assert_refused(store_one(&store, aged(17)).await, "17");
    assert_refused(store_one(&store, aged(80)).await, "80");
    store_one(&store, aged(39)).await?;

    let record = store
        .maintenance()
        .server()
        .send(GetDatabaseRecordOperation::new(db.name()))
        .await?
        .expect("the test database exists")
        .record;
    let in_record = record
        .schema_validation
        .expect("the record has the schemas");
    assert!(in_record.has_enabled_configuration());
    assert!(in_record.validator("users").is_some());

    let mut users = configuration.validator("Users").cloned().unwrap();
    users = users.disabled(true);
    configure(&store, configuration.with_validator("Users", users)).await?;
    store_one(&store, aged(80)).await?;
    Ok(())
}

// Port of SchemaValidationBasicTests.ts "store cluster transaction": cluster-wide sessions
// are checked too, and a changed configuration applies to them.
// Needs a license: an unlicensed server refuses to configure schema validation.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn cluster_wide_sessions_are_validated() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    configure(
        &store,
        SchemaValidationConfiguration::new()
            .with_validator("Users", SchemaDefinition::new(age_schema())),
    )
    .await?;

    assert_refused(store_cluster_wide(&store, aged(17), "users/1").await, "17");
    assert_refused(store_cluster_wide(&store, aged(80), "users/1").await, "80");
    store_cluster_wide(&store, aged(39), "users/1").await?;

    let configuration = current(&store).await?;
    let users = configuration.validator("Users").cloned().unwrap();
    assert!(users.last_modified_time.timestamp() > 0);
    let configuration = configuration
        .with_validator("Companies", SchemaDefinition::new(age_schema()))
        .with_validator("Users", users.disabled(true));
    configure(&store, configuration).await?;
    store_cluster_wide(&store, aged(20), "users/2").await?;
    Ok(())
}

// Port of SchemaValidationBasicTests.ts "can start with disabled schema", "can get schema
// validation configuration", "can update schema validation configuration" and the
// case-insensitive lookup.
// Needs a license: an unlicensed server refuses to configure schema validation.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn configurations_round_trip_and_replace_each_other() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let configuration = SchemaValidationConfiguration::new()
        .with_validator("Users", SchemaDefinition::new(age_schema()).disabled(true))
        .with_validator("Orders", SchemaDefinition::new(age_schema()));
    configure(&store, configuration.clone()).await?;
    store_one(&store, aged(17)).await?;

    let read = current(&store).await?;
    assert_eq!(read.validators_per_collection.len(), 2);
    let users = read.validator("uSeRs").expect("lookups ignore case");
    assert!(users.disabled);
    assert!(users.schema.is_some());
    assert!(!read.validator("Orders").unwrap().disabled);

    configure(
        &store,
        configuration.with_validator("Users", SchemaDefinition::new(age_schema())),
    )
    .await?;
    assert_refused(store_one(&store, aged(80)).await, "80");

    configure(
        &store,
        SchemaValidationConfiguration::new()
            .with_validator("Orders", SchemaDefinition::new(age_schema()).disabled(true)),
    )
    .await?;
    let read = current(&store).await?;
    assert_eq!(read.validators_per_collection.len(), 1);
    assert!(read.validator("Orders").unwrap().disabled);
    Ok(())
}

// Port of test_schema_validation.py test_start_schema_validation_operation_returns_result,
// _reports_errors and _with_max_error_messages.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn validating_stored_documents_reports_the_ones_that_break_the_schema() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            User {
                name: Some("Alice".into()),
                ..User::default()
            },
            "users/1",
        )?;
        session.store_with_id(aged(30), "users/2")?;
        for i in 3..=6 {
            session.store_with_id(aged(i), format!("users/{i}"))?;
        }
        session.save_changes().await?;
    }

    let result = validate(
        &store,
        StartSchemaValidationParameters::new(name_schema(), "Users"),
    )
    .await?;
    assert_eq!(result.validated_count, 6);
    assert_eq!(result.error_count, 5);
    assert!(result.errors.contains_key("users/2"));
    assert!(!result.errors.contains_key("users/1"));

    let capped = validate(
        &store,
        StartSchemaValidationParameters::new(name_schema(), "Users").max_error_messages(2),
    )
    .await?;
    assert_eq!(capped.error_count, 5);
    assert!(capped.errors.len() <= 2);
    Ok(())
}

// Port of test_schema_validation.py test_validate_schema_start_etag_skips_earlier_docs and
// test_validate_schema_max_documents_to_validate_caps_scan.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn validation_can_stop_early_and_resume_from_an_etag() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(aged(1), "users/1")?;
        session.store_with_id(aged(2), "users/2")?;
        session.save_changes().await?;
    }

    let first = validate(
        &store,
        StartSchemaValidationParameters::new(name_schema(), "Users").max_documents_to_validate(1),
    )
    .await?;
    assert_eq!(first.validated_count, 1);
    assert_eq!(first.error_count, 1);
    assert!(first.last_etag > 0);

    let second = validate(
        &store,
        StartSchemaValidationParameters::new(name_schema(), "Users")
            .start_etag(first.last_etag + 1),
    )
    .await?;
    assert_eq!(second.validated_count, 1);
    assert_eq!(second.error_count, 1);
    assert!(second.errors.contains_key("users/2"));
    assert!(!second.errors.contains_key("users/1"));
    Ok(())
}
