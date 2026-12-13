//! The `@metadata` of tracked documents: nested values, change detection and the read-only
//! cases (revisions, projections, subscription items, untracked entities).
//!
//! Ported from the Node.js client (MIT): test/Issues/RavenDB_10641.ts (also the Python
//! client's jvm_migrated_tests/metadata_tests/test_RavenDB_10641.py), test/Issues/RDBC_653.ts
//! and test/Ported/Bugs/Metadata/EscapeQuotesLocal.ts. Each of those names its source; the
//! other tests are written for this client, against what C#'s `MetadataAsDictionary` and
//! `InMemoryDocumentSessionOperations` (`UpdateMetadataModifications`, `EntityChanged`) do.
//!
//! The session finds metadata changes by comparing JSON, so the tests that say "nothing is
//! sent" and "a change is sent" run with both change-tracking modes.

use super::common::*;
use ravendb_client::documents::conventions::ChangeTracking;
use ravendb_client::documents::operations::revisions::{
    ConfigureRevisionsOperation, RevisionsCollectionConfiguration, RevisionsConfiguration,
};
use ravendb_client::documents::session::{ChangeType, DocumentsChanges};
use ravendb_client::documents::subscriptions::{
    SubscriptionBatch, SubscriptionCreationOptions, SubscriptionWorkerOptions,
};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc::unbounded_channel;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Item {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
}

/// Node's raw `customer` object of RDBC-653.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Customer {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    balance: i64,
}

const TRACKING_MODES: [ChangeTracking; 2] = [ChangeTracking::DirtyFlags, ChangeTracking::FullDiff];

fn open(
    store: &DocumentStore,
    tracking: ChangeTracking,
) -> ravendb_client::Result<DocumentSession> {
    store.open_session_with(SessionOptions::new().change_tracking(tracking))
}

/// The nested metadata the tests store under `Review`.
fn review() -> Value {
    json!({
        "By": "ayende",
        "Stars": 4,
        "Score": 4.5,
        "Final": false,
        "Note": null,
        "Tags": ["fast", "safe"],
        "History": [
            { "At": "2026-01-01", "Stars": 3 },
            { "At": "2026-02-01", "Stars": 4 }
        ],
        "Deep": { "Deeper": { "Deepest": "x" } }
    })
}

/// Stores `id` with the [`review`] metadata and the flat key `Stage`.
async fn store_reviewed(store: &DocumentStore, id: &str) -> TestResult {
    let mut session = store.open_session()?;
    let item = session.store_with_id(
        Item {
            id: None,
            name: "reviewed".into(),
        },
        id,
    )?;
    let mut metadata = session.advanced().metadata_for(&item)?;
    metadata.insert("Review".into(), review());
    metadata.insert("Stage".into(), json!("draft"));
    session.save_changes().await?;
    Ok(())
}

/// The stored `@metadata` of `id`, read with raw commands.
async fn stored_metadata(store: &DocumentStore, id: &str) -> ravendb_client::Result<Value> {
    let document = raw(store, id).await?.expect("the document exists");
    Ok(document["@metadata"].clone())
}

fn only(changes: &[DocumentsChanges]) -> &DocumentsChanges {
    assert_eq!(changes.len(), 1, "{changes:?}");
    &changes[0]
}

// --- Issues/RavenDB_10641.ts ------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_edit_objects_in_metadata() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        let v = session.store_with_id(Item::default(), "items/first")?;
        session
            .advanced()
            .metadata_for(&v)?
            .insert("Items".into(), json!({ "lang": "en" }));
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let v = session.load::<Item>("items/first").await?.expect("exists");
        let mut metadata = session.advanced().metadata_for(&v)?;
        let lang = |metadata: &ravendb_client::documents::session::MetadataDictionary<'_>| {
            metadata
                .get_object("Items")
                .and_then(|items| items.get_string("lang"))
                .map(str::to_owned)
        };
        assert_eq!(lang(&metadata).as_deref(), Some("en"));

        metadata
            .get_object_mut("Items")
            .expect("an object")
            .insert("lang".into(), json!("sv"));
        assert_eq!(lang(&metadata).as_deref(), Some("sv"));
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let v = session.load::<Item>("items/first").await?.expect("exists");
        session
            .advanced()
            .metadata_for(&v)?
            .insert("test".into(), json!("123"));
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let v = session.load::<Item>("items/first").await?.expect("exists");
        let _metadata = session.advanced().metadata_for(&v)?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let v = session.load::<Item>("items/first").await?.expect("exists");
        let metadata = session.advanced().metadata_for(&v)?;
        assert_eq!(metadata.get_string("test"), Some("123"));
        assert_eq!(
            metadata
                .get_object("Items")
                .and_then(|items| items.get_string("lang")),
            Some("sv")
        );
    }
    store.close().await;
    Ok(())
}

// --- Issues/RDBC_653.ts -----------------------------------------------------------------------

async fn check_metadata_updates(value: Value) -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let key = "myMetadata";
    {
        let mut session = store.open_session()?;
        let customer = session.store_with_id(
            Customer {
                id: None,
                name: "foo".into(),
                balance: 10,
            },
            "customer/1",
        )?;
        session
            .advanced()
            .metadata_for(&customer)?
            .insert(key.into(), value.clone());
        session.save_changes().await?;
    }
    for tracking in TRACKING_MODES {
        let mut session = open(&store, tracking)?;
        let requests = session.advanced().number_of_requests();
        let customer = session
            .load::<Customer>("customer/1")
            .await?
            .expect("exists");
        assert_eq!(session.advanced().number_of_requests(), requests + 1);
        assert_eq!(
            session.advanced().metadata_for(&customer)?.get(key),
            Some(&value)
        );

        customer.modify(|c| c.balance = 10);
        session.save_changes().await?;
        assert_eq!(
            session.advanced().number_of_requests(),
            requests + 1,
            "{tracking:?}: nothing changed, so nothing is sent"
        );
    }
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn raw_object_metadata_wont_be_updated_spuriously() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            Customer {
                id: None,
                name: "foo".into(),
                balance: 10,
            },
            "customer/1",
        )?;
        session.save_changes().await?;
    }
    for tracking in TRACKING_MODES {
        let mut session = open(&store, tracking)?;
        let customer = session
            .load::<Customer>("customer/1")
            .await?
            .expect("exists");
        assert_eq!(session.advanced().number_of_requests(), 1);
        customer.modify(|c| c.balance = 10);
        session.save_changes().await?;
        assert_eq!(session.advanced().number_of_requests(), 1, "{tracking:?}");
    }
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn custom_metadata_wont_be_updated_spuriously_on_falsy_values() -> TestResult {
    check_metadata_updates(json!(0)).await?;
    check_metadata_updates(json!(false)).await?;
    check_metadata_updates(json!("")).await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn custom_metadata_wont_be_updated_spuriously() -> TestResult {
    check_metadata_updates(json!(47_546_921_371_i64)).await
}

// --- Ported/Bugs/Metadata/EscapeQuotesLocal.ts ------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_properly_escape_quotes_in_metadata() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    for (id, value) in [("items/1", "\"Bar\""), ("items/2", "\\\"Bar\\\"")] {
        {
            let mut session = store.open_session()?;
            let item = session.store_with_id(Item::default(), id)?;
            session
                .advanced()
                .metadata_for(&item)?
                .insert("Foo".into(), json!(value));
            session.save_changes().await?;
        }
        let mut session = store.open_session()?;
        let item = session.load::<Item>(id).await?.expect("exists");
        assert_eq!(
            session.advanced().metadata_for(&item)?.get_string("Foo"),
            Some(value)
        );
    }
    store.close().await;
    Ok(())
}

// --- Nested metadata --------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn nested_metadata_survives_a_round_trip() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_reviewed(&store, "items/1").await?;
    assert_eq!(
        stored_metadata(&store, "items/1").await?["Review"],
        review()
    );

    let mut session = store.open_session()?;
    let item = session.load::<Item>("items/1").await?.expect("exists");
    let metadata = session.advanced().metadata_for(&item)?;
    assert_eq!(metadata.get("Review"), Some(&review()));
    assert_eq!(metadata.get_string("Stage"), Some("draft"));
    assert_eq!(metadata.get_string("@collection"), Some("Items"));
    assert_eq!(metadata.get_string("@id"), Some("items/1"));

    let nested = metadata.get_object("Review").expect("an object");
    assert_eq!(nested.get_string("By"), Some("ayende"));
    assert_eq!(nested.get_i64("Stars"), Some(4));
    assert_eq!(nested.get_f64("Score"), Some(4.5));
    assert_eq!(nested.get_bool("Final"), Some(false));
    assert!(nested.contains_key("Note") && nested["Note"].is_null());
    assert_eq!(
        nested.get_array("Tags"),
        Some(&vec![json!("fast"), json!("safe")])
    );
    assert!(nested.get_objects("Tags").is_none(), "strings, not objects");
    let history = nested.get_objects("History").expect("objects");
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].get_string("At"), Some("2026-01-01"));
    assert_eq!(history[1].get_i64("Stars"), Some(4));
    assert_eq!(
        nested
            .get_object("Deep")
            .and_then(|deep| deep.get_object("Deeper"))
            .and_then(|deeper| deeper.get_string("Deepest")),
        Some("x")
    );
    assert!(!metadata.is_changed());
    assert!(!session.advanced().has_changes());
    store.close().await;
    Ok(())
}

/// C#: a change of a nested dictionary marks its parents changed, so `SaveChanges` sends the
/// document though the entity is what it was.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_nested_change_alone_is_saved() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    for (tracking, id) in TRACKING_MODES.into_iter().zip(["items/1", "items/2"]) {
        store_reviewed(&store, id).await?;
        let before = change_vector(&store, id).await?;

        let mut session = open(&store, tracking)?;
        let item = session.load::<Item>(id).await?.expect("exists");
        assert!(!session.advanced().has_changes());
        {
            let mut metadata = session.advanced().metadata_for(&item)?;
            metadata
                .get_object_mut("Review")
                .expect("an object")
                .insert("Stars".into(), json!(5));
            assert!(metadata.is_changed());
        }
        assert!(session.advanced().has_changes(), "{tracking:?}");
        assert!(session.advanced().has_changed(&item), "{tracking:?}");

        let changes = session.advanced().what_changed()?;
        assert_eq!(changes.len(), 1, "{changes:?}");
        let change = only(&changes[id]);
        assert_eq!(change.change, ChangeType::FieldChanged);
        assert_eq!(change.field_path, "@metadata.Review");
        assert_eq!(change.field_name, "Stars");
        assert_eq!(change.field_full_name(), "@metadata.Review.Stars");
        assert_eq!(change.field_old_value, Some(json!(4)));
        assert_eq!(change.field_new_value, Some(json!(5)));
        assert_eq!(session.advanced().what_changed_for(&item)?, changes[id]);

        let requests = session.advanced().number_of_requests();
        session.save_changes().await?;
        assert_eq!(session.advanced().number_of_requests(), requests + 1);
        assert_ne!(change_vector(&store, id).await?, before, "{tracking:?}");
        assert!(!session.advanced().has_changes());
        assert!(!session.advanced().metadata_for(&item)?.is_changed());

        let mut expected = review();
        expected["Stars"] = json!(5);
        assert_eq!(stored_metadata(&store, id).await?["Review"], expected);
    }
    store.close().await;
    Ok(())
}

/// Objects in arrays and objects several levels down change in place and are saved. (C#
/// replaces the array with the changed element: see the module docs of `metadata.rs`.)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn deep_and_array_changes_are_saved() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_reviewed(&store, "items/1").await?;

    let mut session = store.open_session()?;
    let item = session.load::<Item>("items/1").await?.expect("exists");
    {
        let mut metadata = session.advanced().metadata_for(&item)?;
        let nested = metadata.get_object_mut("Review").expect("an object");
        let mut history = nested.get_objects_mut("History").expect("objects");
        history[1].insert("Stars".into(), json!(5));
        nested
            .get_object_mut("Deep")
            .and_then(|deep| deep.get_object_mut("Deeper"))
            .expect("objects")
            .insert("Deepest".into(), json!("y"));
    }
    let changes = session.advanced().what_changed_for(&item)?;
    assert_eq!(changes.len(), 2, "{changes:?}");
    let stars = changes
        .iter()
        .find(|c| c.field_name == "Stars")
        .expect("the array element's change");
    assert_eq!(stars.change, ChangeType::FieldChanged);
    assert_eq!(stars.field_path, "@metadata.Review.History[1]");
    let deepest = changes
        .iter()
        .find(|c| c.field_name == "Deepest")
        .expect("the deep change");
    assert_eq!(deepest.change, ChangeType::FieldChanged);
    assert_eq!(deepest.field_path, "@metadata.Review.Deep.Deeper");
    session.save_changes().await?;

    let mut expected = review();
    expected["History"][1]["Stars"] = json!(5);
    expected["Deep"]["Deeper"]["Deepest"] = json!("y");
    assert_eq!(
        stored_metadata(&store, "items/1").await?["Review"],
        expected
    );
    store.close().await;
    Ok(())
}

/// C#: setting a key to the value it has doesn't mark the dictionary changed, and a changed
/// dictionary whose values are what they were isn't sent either, because the documents are
/// compared.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn an_unchanged_document_sends_nothing() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_reviewed(&store, "items/1").await?;
    let before = change_vector(&store, "items/1").await?;

    for tracking in TRACKING_MODES {
        let mut session = open(&store, tracking)?;
        let item = session.load::<Item>("items/1").await?.expect("exists");
        let requests = session.advanced().number_of_requests();
        {
            // Reading.
            let metadata = session.advanced().metadata_for(&item)?;
            assert_eq!(metadata.get_string("Stage"), Some("draft"));
            assert!(metadata.get_object("Review").is_some());
            assert!(!metadata.is_changed());
        }
        {
            // The same values, at the top and nested; a key that isn't there.
            let mut metadata = session.advanced().metadata_for(&item)?;
            metadata.insert("Stage".into(), json!("draft"));
            metadata.insert("Review".into(), review());
            assert_eq!(metadata.remove("Missing"), None);
            assert!(!metadata.is_changed());
        }
        assert!(!session.advanced().has_changes(), "{tracking:?}");
        {
            // Mutable access that changes nothing, and a change that is taken back.
            let mut metadata = session.advanced().metadata_for(&item)?;
            let nested = metadata.get_object_mut("Review").expect("an object");
            nested.insert("Stars".into(), json!(4));
            nested.insert("Temporary".into(), json!(true));
            nested.remove("Temporary");
            metadata.insert("Extra".into(), json!(1));
            metadata.remove("Extra");
            assert!(metadata.get_mut("Stage").is_some());
            assert!(metadata.is_changed(), "it was handed out mutably");
        }
        assert!(!session.advanced().has_changes(), "{tracking:?}");
        assert!(!session.advanced().has_changed(&item), "{tracking:?}");
        assert!(session.advanced().what_changed()?.is_empty());
        assert!(session.advanced().what_changed_for(&item)?.is_empty());

        session.save_changes().await?;
        assert_eq!(
            session.advanced().number_of_requests(),
            requests,
            "{tracking:?}"
        );
    }
    assert_eq!(change_vector(&store, "items/1").await?, before);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn removed_keys_are_saved() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    for (tracking, id) in TRACKING_MODES.into_iter().zip(["items/1", "items/2"]) {
        store_reviewed(&store, id).await?;

        let mut session = open(&store, tracking)?;
        let item = session.load::<Item>(id).await?.expect("exists");
        {
            let mut metadata = session.advanced().metadata_for(&item)?;
            assert_eq!(metadata.remove("Stage"), Some(json!("draft")));
            assert!(metadata.is_changed());
            let nested = metadata.get_object_mut("Review").expect("an object");
            assert_eq!(nested.remove("By"), Some(json!("ayende")));
            assert!(!metadata.contains_key("Stage"));
        }
        let changes = session.advanced().what_changed_for(&item)?;
        assert_eq!(changes.len(), 2, "{changes:?}");
        let stage = changes
            .iter()
            .find(|c| c.field_name == "Stage")
            .expect("the top-level removal");
        assert_eq!(stage.change, ChangeType::RemovedField);
        assert_eq!(stage.field_path, "@metadata");
        assert_eq!(stage.field_old_value, Some(json!("draft")));
        assert_eq!(stage.field_new_value, None);
        let by = changes
            .iter()
            .find(|c| c.field_name == "By")
            .expect("the nested removal");
        assert_eq!(by.change, ChangeType::RemovedField);
        assert_eq!(by.field_path, "@metadata.Review");
        session.save_changes().await?;

        let stored = stored_metadata(&store, id).await?;
        assert!(stored.get("Stage").is_none(), "{stored}");
        assert!(stored["Review"].get("By").is_none(), "{stored}");
        assert_eq!(stored["Review"]["Stars"], json!(4));

        let mut session = store.open_session()?;
        let item = session.load::<Item>(id).await?.expect("exists");
        let metadata = session.advanced().metadata_for(&item)?;
        assert!(!metadata.contains_key("Stage"));
        assert_eq!(
            metadata.get_object("Review").map(|r| r.contains_key("By")),
            Some(false)
        );
    }
    store.close().await;
    Ok(())
}

/// C# hands out one dictionary per document until `SaveChanges` completes, and a new one
/// afterwards. Here every `metadata_for` is a view of the session's own metadata, so the
/// one asked for after a save sees what the save wrote and its changes are saved again.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn metadata_for_before_and_after_save_changes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    for (tracking, id) in TRACKING_MODES.into_iter().zip(["items/1", "items/2"]) {
        let mut session = open(&store, tracking)?;
        let item = session.store_with_id(Item::default(), id)?;
        {
            let mut metadata = session.advanced().metadata_for(&item)?;
            assert_eq!(metadata.get_string("@collection"), Some("Items"));
            assert!(!metadata.contains_key("@change-vector"), "not saved yet");
            assert!(!metadata.is_changed());
            metadata.insert("Step".into(), json!(1));
            metadata.insert("Trail".into(), json!({ "Steps": [1] }));
            assert!(metadata.is_changed());
        }
        {
            // Asking again before the save gives the same metadata.
            let metadata = session.advanced().metadata_for(&item)?;
            assert_eq!(metadata.get_i64("Step"), Some(1));
            assert!(metadata.is_changed());
        }
        session.save_changes().await?;

        let first = change_vector(&store, id).await?;
        {
            let metadata = session.advanced().metadata_for(&item)?;
            assert!(!metadata.is_changed(), "{tracking:?}: saved");
            assert_eq!(metadata.get_i64("Step"), Some(1));
            assert_eq!(metadata.get_string("@id"), Some(id));
            assert_eq!(metadata.get_string("@change-vector"), Some(first.as_str()));
            assert!(metadata.get_string("@last-modified").is_some());
            assert_eq!(metadata.get_string("@collection"), Some("Items"));
        }
        assert!(!session.advanced().has_changes());
        let requests = session.advanced().number_of_requests();
        session.save_changes().await?;
        assert_eq!(session.advanced().number_of_requests(), requests);

        {
            let mut metadata = session.advanced().metadata_for(&item)?;
            metadata.insert("Step".into(), json!(2));
            metadata
                .get_object_mut("Trail")
                .expect("an object")
                .insert("Steps".into(), json!([1, 2]));
        }
        let changes = session.advanced().what_changed_for(&item)?;
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert!(
            changes.iter().any(|c| c.field_name == "Step"
                && c.field_path == "@metadata"
                && c.change == ChangeType::FieldChanged),
            "{changes:?}"
        );
        assert!(
            changes.iter().any(|c| c.field_name == "Steps"
                && c.field_path == "@metadata.Trail.Steps"
                && c.change == ChangeType::ArrayValueAdded),
            "{changes:?}"
        );
        session.save_changes().await?;

        let second = change_vector(&store, id).await?;
        assert_ne!(second, first, "{tracking:?}: the second change was sent");
        {
            let metadata = session.advanced().metadata_for(&item)?;
            assert!(!metadata.is_changed());
            assert_eq!(metadata.get_i64("Step"), Some(2));
            assert_eq!(metadata.get_string("@change-vector"), Some(second.as_str()));
        }
        assert_eq!(
            session.advanced().change_vector_for(&item)?.as_deref(),
            Some(second.as_str())
        );

        let stored = stored_metadata(&store, id).await?;
        assert_eq!(stored["Step"], json!(2));
        assert_eq!(stored["Trail"], json!({ "Steps": [1, 2] }));
    }
    store.close().await;
    Ok(())
}

/// A metadata change and an entity change are one PUT, and a metadata change of a new
/// document is part of the document's first PUT.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn metadata_and_entity_changes_are_saved_together() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_reviewed(&store, "items/1").await?;

    let mut session = store.open_session()?;
    let item = session.load::<Item>("items/1").await?.expect("exists");
    item.modify(|item| item.name = "renamed".into());
    session
        .advanced()
        .metadata_for(&item)?
        .insert("Stage".into(), json!("final"));
    let changes = session.advanced().what_changed_for(&item)?;
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert!(
        changes
            .iter()
            .any(|c| c.field_name == "Name" && c.field_path.is_empty()),
        "{changes:?}"
    );
    assert!(
        changes
            .iter()
            .any(|c| c.field_name == "Stage" && c.field_path == "@metadata"),
        "{changes:?}"
    );
    let requests = session.advanced().number_of_requests();
    session.save_changes().await?;
    assert_eq!(session.advanced().number_of_requests(), requests + 1);

    let stored = raw(&store, "items/1").await?.expect("exists");
    assert_eq!(stored["Name"], json!("renamed"));
    assert_eq!(stored["@metadata"]["Stage"], json!("final"));
    assert_eq!(stored["@metadata"]["Review"], review());
    store.close().await;
    Ok(())
}

/// C#'s `Clear` keeps `@collection`, `@id`, `@change-vector`, `@last-modified` and the type.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn clear_keeps_the_document_in_its_collection() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_reviewed(&store, "items/1").await?;
    let type_name = stored_metadata(&store, "items/1").await?["Raven-Rust-Type"].clone();
    assert!(type_name.is_string(), "{type_name}");

    let mut session = store.open_session()?;
    let item = session.load::<Item>("items/1").await?.expect("exists");
    {
        let mut metadata = session.advanced().metadata_for(&item)?;
        metadata.clear();
        assert!(metadata.is_changed());
        assert!(!metadata.contains_key("Review"));
        assert!(!metadata.contains_key("Stage"));
        assert_eq!(metadata.get_string("@collection"), Some("Items"));
        assert_eq!(metadata.get_string("@id"), Some("items/1"));
        assert!(metadata.contains_key("@change-vector"));
        assert!(metadata.contains_key("@last-modified"));
        assert_eq!(metadata.get("Raven-Rust-Type"), Some(&type_name));
    }
    let changes = session.advanced().what_changed_for(&item)?;
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert!(
        changes
            .iter()
            .all(|c| c.change == ChangeType::RemovedField && c.field_path == "@metadata"),
        "{changes:?}"
    );
    session.save_changes().await?;

    let stored = stored_metadata(&store, "items/1").await?;
    assert!(stored.get("Review").is_none(), "{stored}");
    assert!(stored.get("Stage").is_none(), "{stored}");
    assert_eq!(stored["@collection"], json!("Items"));
    assert_eq!(stored["Raven-Rust-Type"], type_name);

    let mut session = store.open_session()?;
    let items = session.raw_query::<Item>("from Items").await?;
    assert_eq!(items.len(), 1, "still in its collection");
    store.close().await;
    Ok(())
}

// --- Read-only cases --------------------------------------------------------------------------

/// C#'s `GetMetadataFor` throws for an entity the session doesn't track: one from another
/// session, an evicted one, one from a no-tracking session, and a projection.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn metadata_of_an_entity_the_session_doesnt_track_is_an_error() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_reviewed(&store, "items/1").await?;

    let mut other = store.open_session()?;
    let foreign = other.load::<Item>("items/1").await?.expect("exists");

    let mut session = store.open_session()?;
    assert!(session.advanced().metadata_for(&foreign).is_err());

    let item = session.load::<Item>("items/1").await?.expect("exists");
    assert!(session.advanced().metadata_for(&item).is_ok());
    session.advanced().evict(&item);
    assert!(session.advanced().metadata_for(&item).is_err());

    // A projection isn't tracked, though the query returns handles.
    let projected = session.raw_query::<Item>("from Items select Name").await?;
    assert_eq!(projected.len(), 1);
    assert_eq!(projected[0].read().name, "reviewed");
    assert!(session.advanced().metadata_for(&projected[0]).is_err());
    assert!(!session.advanced().has_changed(&projected[0]));

    let mut no_tracking = store.open_session_with(SessionOptions::new().no_tracking(true))?;
    let untracked = no_tracking.load::<Item>("items/1").await?.expect("exists");
    assert!(no_tracking.advanced().metadata_for(&untracked).is_err());
    store.close().await;
    Ok(())
}

/// Revisions for the items, keeping two (what an unlicensed server allows). The server
/// applies the configuration a moment after it answers, so this writes a probe document
/// until a write produces a revision.
async fn enable_revisions(store: &DocumentStore) -> TestResult {
    let configuration = RevisionsCollectionConfiguration::new().minimum_revisions_to_keep(2);
    store
        .maintenance()
        .send(ConfigureRevisionsOperation::new(
            RevisionsConfiguration::new().collection("Items", configuration),
        ))
        .await?;
    for attempt in 0..100 {
        let mut session = store.open_session()?;
        session.store_with_id(
            Item {
                id: None,
                name: format!("probe {attempt}"),
            },
            "items/probe",
        )?;
        session.save_changes().await?;
        if session
            .advanced()
            .revisions()
            .get_count_for("items/probe")
            .await?
            > 0
        {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the revisions configuration was not applied within 10 seconds");
}

/// C# tracks a revision with `IgnoreChanges`: its metadata can be read with
/// `GetMetadataFor`, nested values included, and changing it saves nothing.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn metadata_of_a_revision_is_read_only() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    enable_revisions(&store).await?;
    store_reviewed(&store, "items/1").await?;
    {
        let mut session = store.open_session()?;
        let item = session.load::<Item>("items/1").await?.expect("exists");
        session
            .advanced()
            .metadata_for(&item)?
            .get_object_mut("Review")
            .expect("an object")
            .insert("Stars".into(), json!(5));
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    let revisions = session
        .advanced()
        .revisions()
        .get_for::<Item>("items/1")
        .await?;
    assert_eq!(revisions.len(), 2);
    let stars = |session: &mut DocumentSession, revision: &Doc<Item>| {
        session.advanced().metadata_for(revision).map(|metadata| {
            (
                metadata
                    .get_object("Review")
                    .and_then(|review| review.get_i64("Stars")),
                metadata.get_string("@flags").unwrap_or_default().to_owned(),
            )
        })
    };
    let (newest, flags) = stars(&mut session, &revisions[0])?;
    assert_eq!(newest, Some(5));
    assert!(flags.contains("Revision"), "{flags}");
    let (oldest, _) = stars(&mut session, &revisions[1])?;
    assert_eq!(oldest, Some(4));

    // Changing a revision's metadata saves nothing.
    session
        .advanced()
        .metadata_for(&revisions[1])?
        .insert("Stage".into(), json!("rewritten"));
    let requests = session.advanced().number_of_requests();
    let before = change_vector(&store, "items/1").await?;
    session.save_changes().await?;
    assert_eq!(session.advanced().number_of_requests(), requests);
    assert_eq!(change_vector(&store, "items/1").await?, before);

    // The metadata of the revisions alone: plain maps with the typed getters.
    let metadata = session
        .advanced()
        .revisions()
        .get_metadata_for("items/1")
        .await?;
    assert_eq!(metadata.len(), 2);
    assert_eq!(metadata[0].get_string("@id"), Some("items/1"));
    assert_eq!(metadata[0].get_string("Stage"), Some("draft"));
    assert_eq!(
        metadata
            .iter()
            .map(|revision| revision
                .get_object("Review")
                .and_then(|review| review.get_i64("Stars")))
            .collect::<Vec<_>>(),
        [Some(5), Some(4)]
    );
    assert!(
        metadata[1]
            .get_string("@flags")
            .is_some_and(|flags| flags.contains("Revision"))
    );
    store.close().await;
    Ok(())
}

/// C#: a subscription item's `Metadata` is an `IMetadataDictionary`, and the session opened
/// from the batch saves changes to it. Here the item's metadata is a plain map (with the
/// typed getters), and changes go through the batch session's `metadata_for`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn metadata_of_a_subscription_item() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_reviewed(&store, "items/1").await?;

    let name = store
        .subscriptions()
        .create(SubscriptionCreationOptions::new().query("from Items"))
        .await?;
    let worker = store.subscriptions().subscription_worker::<Item>(
        SubscriptionWorkerOptions::new(&name)
            .time_to_wait_before_connection_retry(Duration::from_millis(500))
            .max_erroneous_period(Duration::from_secs(3)),
    )?;
    let (sender, mut done) = unbounded_channel();
    let mut run = worker.run(move |batch: SubscriptionBatch<Item>| {
        let sender = sender.clone();
        async move {
            let mut session = batch.open_session()?;
            for item in batch.items() {
                let metadata = item.metadata();
                let read = (
                    metadata.get_string("@id").map(str::to_owned),
                    metadata.get_string("@collection").map(str::to_owned),
                    metadata
                        .get_object("Review")
                        .and_then(|review| review.get_objects("History"))
                        .map(|history| history.len()),
                    metadata
                        .get_object("Review")
                        .and_then(|review| review.get_i64("Stars")),
                );
                let doc = item.result()?;
                session
                    .advanced()
                    .metadata_for(doc)?
                    .get_object_mut("Review")
                    .expect("an object")
                    .insert("Stars".into(), json!(5));
                let _ = sender.send(read);
            }
            session.save_changes().await?;
            let _ = sender.send((None, None, None, None));
            Ok::<(), Error>(())
        }
    });
    let wait = Duration::from_secs(15);
    let mut next = async || {
        tokio::select! {
            value = done.recv() => value.expect("the batch processor is gone"),
            result = &mut run => panic!("the worker stopped: {result:?}"),
            () = tokio::time::sleep(wait) => panic!("nothing arrived within {wait:?}"),
        }
    };
    assert_eq!(
        next().await,
        (
            Some("items/1".to_owned()),
            Some("Items".to_owned()),
            Some(2),
            Some(4)
        )
    );
    assert_eq!(
        next().await,
        (None, None, None, None),
        "the batch was saved"
    );
    assert_eq!(
        stored_metadata(&store, "items/1").await?["Review"]["Stars"],
        json!(5)
    );
    Ok(())
}
