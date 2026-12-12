//! Compare exchange operations against a live server.
//!
//! Ported from the Node.js client's `test/Ported/UniqueValuesTest.ts` (MIT); the tests that
//! need cluster-wide sessions wait for the session.

use ravendb_client::documents::operations::GetDetailedStatisticsOperation;
use ravendb_client::documents::operations::compare_exchange::{
    DeleteCompareExchangeValueOperation, GetCompareExchangeValueOperation,
    GetCompareExchangeValuesOperation, PutCompareExchangeValueOperation,
};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct User {
    name: String,
}

fn user(name: &str) -> User {
    User { name: name.into() }
}

// UniqueValuesTest: canReadNotExistingKey
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reads_a_missing_key_as_none() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let value = store
        .operations()
        .send(GetCompareExchangeValueOperation::<String>::new("test")?)
        .await?;
    assert!(value.is_none());
    Ok(())
}

// UniqueValuesTest: canWorkWithPrimitiveTypes, canPutUniqueString
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn stores_primitive_values() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    store
        .operations()
        .send(PutCompareExchangeValueOperation::new("test", 5_i64, 0))
        .await?;
    let number = store
        .operations()
        .send(GetCompareExchangeValueOperation::<i64>::new("test")?)
        .await?
        .expect("the value");
    assert_eq!(number.value, Some(5));
    assert!(number.index > 0);

    store
        .operations()
        .send(PutCompareExchangeValueOperation::new(
            "test2",
            "Karmel".to_owned(),
            0,
        ))
        .await?;
    let text = store
        .operations()
        .send(GetCompareExchangeValueOperation::<String>::new("test2")?)
        .await?
        .expect("the value");
    assert_eq!(text.value.as_deref(), Some("Karmel"));
    Ok(())
}

// UniqueValuesTest: canPutMultiDifferentValues, canGetMultipleCompareExchangeItemsByKeys,
// canListCompareExchange
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reads_several_values() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    for (key, name) in [
        ("users/1", "Name1"),
        ("users/2", "Name2"),
        ("users/3", "Name3"),
    ] {
        let result = store
            .operations()
            .send(PutCompareExchangeValueOperation::new(key, user(name), 0))
            .await?;
        assert!(result.successful);
        assert_eq!(result.value, Some(user(name)));
    }

    let values = store
        .operations()
        .send(GetCompareExchangeValuesOperation::<User>::new([
            "users/1", "users/3",
        ])?)
        .await?;
    assert_eq!(values.len(), 2);
    assert_eq!(values["users/1"].value, Some(user("Name1")));
    assert_eq!(values["users/3"].value, Some(user("Name3")));

    let listed = store
        .operations()
        .send(GetCompareExchangeValuesOperation::<User>::starts_with(
            "users/",
        ))
        .await?;
    assert_eq!(listed.len(), 3);
    assert_eq!(listed["users/2"].value, Some(user("Name2")));

    let paged = store
        .operations()
        .send(
            GetCompareExchangeValuesOperation::<User>::starts_with("users/")
                .start(1)
                .page_size(1),
        )
        .await?;
    assert_eq!(paged.len(), 1);
    assert!(paged.contains_key("users/2"));

    // A key that doesn't exist comes back without a value when asking for several keys.
    let with_missing = store
        .operations()
        .send(GetCompareExchangeValuesOperation::<User>::new([
            "users/1",
            "users/404",
        ])?)
        .await?;
    assert_eq!(with_missing["users/1"].value, Some(user("Name1")));
    if let Some(missing) = with_missing.get("users/404") {
        assert!(missing.value.is_none());
    }
    Ok(())
}

// UniqueValuesTest: canRemoveUnique, removeUniqueFailed
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn deletes_values_with_an_index_check() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let put = store
        .operations()
        .send(PutCompareExchangeValueOperation::new(
            "test",
            "Karmel".to_owned(),
            0,
        ))
        .await?;
    assert!(put.successful);

    let failed = store
        .operations()
        .send(DeleteCompareExchangeValueOperation::<String>::new(
            "test", 0,
        ))
        .await?;
    assert!(!failed.successful);
    assert_eq!(failed.value.as_deref(), Some("Karmel"));
    assert!(failed.index > 0);
    let still_there = store
        .operations()
        .send(GetCompareExchangeValueOperation::<String>::new("test")?)
        .await?;
    assert_eq!(still_there.and_then(|v| v.value).as_deref(), Some("Karmel"));

    let deleted = store
        .operations()
        .send(DeleteCompareExchangeValueOperation::<String>::new(
            "test", put.index,
        ))
        .await?;
    assert!(deleted.successful);
    assert!(
        store
            .operations()
            .send(GetCompareExchangeValueOperation::<String>::new("test")?)
            .await?
            .is_none()
    );
    Ok(())
}

// UniqueValuesTest: tryingToDeleteNonExistingKeyShouldThrow
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn deleting_a_missing_key_does_not_succeed() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    store
        .operations()
        .send(PutCompareExchangeValueOperation::new(
            "key/1",
            "Name".to_owned(),
            0,
        ))
        .await?;
    let result = store
        .operations()
        .send(DeleteCompareExchangeValueOperation::<String>::new(
            "key/2", 0,
        ))
        .await;
    // Newer servers fail; 6.2 answers with an unsuccessful result and no value.
    match result {
        Err(_) => {}
        Ok(result) => {
            assert!(!result.successful);
            assert!(result.value.is_none());
        }
    }
    Ok(())
}

// UniqueValuesTest: returnCurrentValueWhenPuttingConcurrently, canGetIndexValue
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn returns_the_current_value_on_concurrent_puts() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let first = store
        .operations()
        .send(PutCompareExchangeValueOperation::new(
            "test",
            user("Karmel"),
            0,
        ))
        .await?;
    let second = store
        .operations()
        .send(PutCompareExchangeValueOperation::new(
            "test",
            user("Karmel2"),
            0,
        ))
        .await?;
    assert!(first.successful);
    assert!(!second.successful);
    assert_eq!(second.value, Some(user("Karmel")));

    let current = store
        .operations()
        .send(GetCompareExchangeValueOperation::<User>::new("test")?)
        .await?
        .expect("the value");
    assert_eq!(current.index, second.index);

    let third = store
        .operations()
        .send(PutCompareExchangeValueOperation::new(
            "test",
            user("Karmel2"),
            current.index,
        ))
        .await?;
    assert!(third.successful);
    assert_eq!(third.value, Some(user("Karmel2")));
    Ok(())
}

// UniqueValuesTest: canAddMetadataToSimpleCompareExchange (with the operation instead of a
// cluster-wide session)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn stores_metadata() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let key = "egr/test/cmp/x/change/simple";
    let metadata: Map<String, Value> = json!({ "TestString": "Test", "TestNumber": 123.456 })
        .as_object()
        .cloned()
        .unwrap();
    store
        .operations()
        .send(PutCompareExchangeValueOperation::new(key, 322_i64, 0).metadata(metadata))
        .await?;

    let value = store
        .operations()
        .send(GetCompareExchangeValueOperation::<i64>::new(key)?)
        .await?
        .expect("the value");
    assert_eq!(value.value, Some(322));
    let metadata = value.metadata.expect("metadata");
    assert_eq!(metadata["TestString"], "Test");
    assert_eq!(metadata["TestNumber"], 123.456);

    let stats = store
        .maintenance()
        .send(GetDetailedStatisticsOperation::new())
        .await?;
    assert_eq!(stats.count_of_compare_exchange, 1);
    Ok(())
}

// The server deletes an entry once its `@expires` metadata time has passed; only the
// metadata round trip and the client-side check are tested, since the deletion runs on the
// server's schedule.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn stores_expiring_values() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let mut metadata = Map::new();
    metadata.insert("@expires".into(), json!("2099-01-01T00:00:00.0000000Z"));
    store
        .operations()
        .send(
            PutCompareExchangeValueOperation::new("expiring", "x".to_owned(), 0).metadata(metadata),
        )
        .await?;
    let value = store
        .operations()
        .send(GetCompareExchangeValueOperation::<String>::new("expiring")?)
        .await?
        .expect("the value");
    assert_eq!(
        value.metadata.expect("metadata")["@expires"],
        "2099-01-01T00:00:00.0000000Z"
    );

    let mut invalid = Map::new();
    invalid.insert("@expires".into(), Value::Null);
    let result = store
        .operations()
        .send(PutCompareExchangeValueOperation::new("invalid", "x".to_owned(), 0).metadata(invalid))
        .await;
    assert!(matches!(result, Err(Error::InvalidArgument { .. })));
    Ok(())
}
