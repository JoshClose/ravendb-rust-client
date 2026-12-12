//! Ported from the Node.js client's test/Ported/WhatChangedTest.ts (MIT).
//!
//! Node removes properties from loaded objects to make them disappear from the document. A
//! Rust type has a fixed set of fields, so a document is loaded as a type without the field,
//! on a store that doesn't preserve unknown properties (as the C# client's tests do with
//! `PreserveDocumentPropertiesNotFoundOnModel = false`). With the default dirty-flag change
//! tracking, a change is looked for once the entity was borrowed mutably (`modify`), which is
//! what Node's mutations stand for.

use super::common::*;
use ravendb_client::documents::conventions::ChangeTracking;
use ravendb_client::documents::session::{ChangeType, DocumentsChanges};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct BasicName {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct NameAndAge {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    age: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct BasicAge {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    age: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Int {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    number: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Double {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    number: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Arr {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    array: Vec<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct TestObject {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    a: String,
    #[serde(default)]
    b: String,
}

/// Node's `Doc`: a document with nothing but an id.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Plain {
    #[serde(default)]
    id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Entity {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    some_data: HashMap<String, String>,
}

/// A store whose sessions drop the properties a model doesn't have.
fn store_without_unknown_fields(
    db: &ravendb_test_driver::TestDatabase,
) -> Result<DocumentStore, Box<dyn std::error::Error>> {
    store_with(db, |c| {
        c.preserve_document_properties_not_found_on_model(false)
    })
}

fn kinds(changes: &[DocumentsChanges]) -> Vec<ChangeType> {
    changes.iter().map(|c| c.change).collect()
}

/// The change of the property `name`.
fn change_of<'a>(changes: &'a [DocumentsChanges], name: &str) -> &'a DocumentsChanges {
    let found: Vec<_> = changes.iter().filter(|c| c.field_name == name).collect();
    assert_eq!(found.len(), 1, "one change of {name}: {changes:?}");
    found[0]
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn what_changed_new_field() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            BasicName {
                id: None,
                name: "Toli".into(),
            },
            "users/1",
        )?;
        assert_eq!(session.advanced().what_changed()?.len(), 1);
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session
        .load::<NameAndAge>("users/1")
        .await?
        .expect("exists");
    user.modify(|u| u.age = 5);
    let changes = session.advanced().what_changed()?;
    assert_eq!(kinds(&changes["users/1"]), [ChangeType::NewField]);
    assert_eq!(changes["users/1"][0].field_name, "Age");
    assert_eq!(changes["users/1"][0].field_new_value, Some(json!(5)));
    session.save_changes().await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn what_changed_removed_field() -> TestResult {
    let db = database().await?;
    let store = store_without_unknown_fields(&db)?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            NameAndAge {
                id: None,
                name: "Toli".into(),
                age: 5,
            },
            "users/1",
        )?;
        assert_eq!(session.advanced().what_changed()?.len(), 1);
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let age_only = session.load::<BasicAge>("users/1").await?.expect("exists");
    age_only.modify(|_| {});
    let changes = &session.advanced().what_changed()?["users/1"];
    assert_eq!(kinds(changes), [ChangeType::RemovedField]);
    assert_eq!(changes[0].field_name, "Name");
    assert_eq!(changes[0].field_old_value, Some(json!("Toli")));
    session.save_changes().await?;
    assert!(
        raw(&store, "users/1")
            .await?
            .expect("stored")
            .get("Name")
            .is_none(),
        "the property is gone"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn what_changed_change_field() -> TestResult {
    let db = database().await?;
    let store = store_without_unknown_fields(&db)?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(BasicAge { id: None, age: 5 }, "users/1")?;
        assert_eq!(session.advanced().what_changed()?.len(), 1);
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let number = session.load::<Int>("users/1").await?.expect("exists");
    number.modify(|n| n.number = 5); // Node copies the old `age` into `number`
    let changes = &session.advanced().what_changed()?["users/1"];
    assert_eq!(
        kinds(changes),
        [ChangeType::RemovedField, ChangeType::NewField]
    );
    assert_eq!(changes[0].field_name, "Age");
    assert_eq!(changes[1].field_name, "Number");
    session.save_changes().await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn what_changed_array_value_changed() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            Arr {
                id: None,
                array: vec![json!("a"), json!(1), json!("b")],
            },
            "users/1",
        )?;
        let changes = session.advanced().what_changed()?;
        assert_eq!(changes.len(), 1);
        assert_eq!(kinds(&changes["users/1"]), [ChangeType::DocumentAdded]);
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let arr = session.load::<Arr>("users/1").await?.expect("exists");
    arr.modify(|a| a.array = vec![json!("a"), json!(2), json!("c")]);

    let changes = session.advanced().what_changed()?;
    assert_eq!(changes.len(), 1);
    let changes = &changes["users/1"];
    assert_eq!(
        kinds(changes),
        [ChangeType::ArrayValueChanged, ChangeType::ArrayValueChanged]
    );
    assert_eq!(changes[0].field_old_value, Some(json!(1)));
    assert_eq!(changes[0].field_new_value, Some(json!(2)));
    assert_eq!(changes[1].field_old_value, Some(json!("b")));
    assert_eq!(changes[1].field_new_value, Some(json!("c")));
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn what_changed_array_value_added() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            Arr {
                id: None,
                array: vec![json!("a"), json!(1), json!("b")],
            },
            "arr/1",
        )?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let arr = session.load::<Arr>("arr/1").await?.expect("exists");
    arr.modify(|a| {
        a.array = vec![json!("a"), json!(1), json!("b"), json!("c"), json!(2)];
    });

    let changes = session.advanced().what_changed()?;
    assert_eq!(changes.len(), 1);
    let changes = &changes["arr/1"];
    assert_eq!(
        kinds(changes),
        [ChangeType::ArrayValueAdded, ChangeType::ArrayValueAdded]
    );
    assert_eq!(changes[0].field_new_value, Some(json!("c")));
    assert_eq!(changes[0].field_old_value, None);
    assert_eq!(changes[1].field_new_value, Some(json!(2)));
    assert_eq!(changes[1].field_old_value, None);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn what_changed_array_value_removed() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            Arr {
                id: None,
                array: vec![json!("a"), json!(1), json!("b")],
            },
            "arr/1",
        )?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let arr = session.load::<Arr>("arr/1").await?.expect("exists");
    arr.modify(|a| a.array = vec![json!("a")]);

    let changes = session.advanced().what_changed()?;
    assert_eq!(changes.len(), 1);
    let changes = &changes["arr/1"];
    assert_eq!(
        kinds(changes),
        [ChangeType::ArrayValueRemoved, ChangeType::ArrayValueRemoved]
    );
    assert_eq!(changes[0].field_old_value, Some(json!(1)));
    assert_eq!(changes[0].field_new_value, None);
    assert_eq!(changes[1].field_old_value, Some(json!("b")));
    assert_eq!(changes[1].field_new_value, None);
    store.close().await;
    Ok(())
}

/// RavenDB-8169: an integer and a float with the same value are not a change. The full diff
/// compares even untouched entities. Node also loads the `2.0` of num/2 as an integer type;
/// serde refuses to read `2.0` into an integer, so that half loads it as a float.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn ravendb_8169() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            Int {
                id: None,
                number: 1,
            },
            "num/1",
        )?;
        session.save_changes().await?;
        session.store_with_id(
            Double {
                id: None,
                number: 2.0,
            },
            "num/2",
        )?;
        session.save_changes().await?;
    }
    let full_diff = || SessionOptions::new().change_tracking(ChangeTracking::FullDiff);
    {
        let mut session = store.open_session_with(full_diff())?;
        let number = session.load::<Double>("num/1").await?.expect("exists");
        assert_eq!(number.read().number, 1.0);
        assert_eq!(session.advanced().what_changed()?.len(), 0);
    }
    {
        let mut session = store.open_session_with(full_diff())?;
        session.load::<Double>("num/2").await?.expect("exists");
        assert_eq!(session.advanced().what_changed()?.len(), 0);
    }
    store.close().await;
    Ok(())
}

/// RavenDB-9150.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn what_changed_should_be_idempotent_operation() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    session.store(Person::with_id("users/1", "user1")).await?;
    session
        .store(Person {
            age: 1,
            ..Person::with_id("users/2", "user2")
        })
        .await?;
    session
        .store(Person {
            age: 1,
            ..Person::with_id("users/3", "user3")
        })
        .await?;
    assert_eq!(session.advanced().what_changed()?.len(), 3);
    session.save_changes().await?;

    let user1 = session.load::<Person>("users/1").await?.expect("exists");
    let user2 = session.load::<Person>("users/2").await?.expect("exists");
    user1.modify(|u| u.age = 10);
    session.delete(&user2)?;
    assert_eq!(session.advanced().what_changed()?.len(), 2);
    assert_eq!(session.advanced().what_changed()?.len(), 2);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn has_changes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store(Person::with_id("users/1", "user1")).await?;
        session
            .store(Person {
                age: 1,
                ..Person::with_id("users/2", "user2")
            })
            .await?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    assert!(!session.advanced().has_changes());

    let u1 = session.load::<Person>("users/1").await?.expect("exists");
    let u2 = session.load::<Person>("users/2").await?.expect("exists");
    assert!(!session.advanced().has_changed(&u1));
    assert!(!session.advanced().has_changed(&u2));

    u1.modify(|u| u.name = Some("new name".into()));
    assert!(session.advanced().has_changed(&u1));
    assert!(!session.advanced().has_changed(&u2));
    assert!(session.advanced().has_changes());
    store.close().await;
    Ok(())
}

/// RavenDB-13501.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn what_changed_for_delete_after_change_value() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let id = "ABC";
    session
        .store(TestObject {
            id: Some(id.into()),
            a: "A".into(),
            b: "B".into(),
        })
        .await?;
    session.save_changes().await?;
    assert!(!session.advanced().has_changes());

    let o = session.load::<TestObject>(id).await?.expect("exists");
    o.modify(|o| {
        o.a = "B".into();
        o.b = "C".into();
    });
    session.delete(&o)?;

    let what_changed_for = session.advanced().what_changed_for(&o)?;
    assert_eq!(kinds(&what_changed_for), [ChangeType::DocumentDeleted]);
    session.save_changes().await?;

    assert!(session.load::<TestObject>(id).await?.is_none());
    store.close().await;
    Ok(())
}

/// Stores d/1 with the metadata arrays `Test-A` and `Test-C`.
async fn store_plain_with_metadata(store: &DocumentStore, id: &str) -> TestResult {
    let mut session = store.open_session()?;
    let d = session.store_with_id(Plain::default(), id)?;
    let mut metadata = session.advanced().metadata_for(&d)?;
    metadata.insert("Test-A".into(), json!(["a", "a", "a"]));
    metadata.insert("Test-C".into(), json!(["c", "c", "c"]));
    session.save_changes().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn what_changed_for_removing_and_adding_same_amount_of_fields_to_object_should_work()
-> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let doc_id = "d/1";
    store_plain_with_metadata(&store, doc_id).await?;
    {
        let mut session = store.open_session()?;
        let d = session.load::<Plain>(doc_id).await?.expect("exists");
        session
            .advanced()
            .metadata_for(&d)?
            .insert("Test-A".into(), json!(["b", "a", "c"]));

        let changes = session.advanced().what_changed_for(&d)?;
        assert_eq!(
            kinds(&changes),
            [ChangeType::ArrayValueChanged, ChangeType::ArrayValueChanged]
        );
        assert!(
            changes.iter().all(|c| c.field_name == "Test-A"),
            "{changes:?}"
        );
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let d = session.load::<Plain>(doc_id).await?.expect("exists");
        session.advanced().metadata_for(&d)?.remove("Test-A");

        let changes = session.advanced().what_changed_for(&d)?;
        assert_eq!(kinds(&changes), [ChangeType::RemovedField]);
    }
    {
        let mut session = store.open_session()?;
        let d = session.load::<Plain>(doc_id).await?.expect("exists");
        let mut metadata = session.advanced().metadata_for(&d)?;
        metadata.remove("Test-A");
        metadata.remove("Test-C");
        metadata.insert("Test-B".into(), json!(["b", "b", "b"]));
        metadata.insert("Test-D".into(), json!(["d", "d", "d"]));

        let changes = session.advanced().what_changed_for(&d)?;
        assert_eq!(changes.len(), 4, "{changes:?}");
        assert_eq!(
            change_of(&changes, "Test-A").change,
            ChangeType::RemovedField
        );
        assert_eq!(
            change_of(&changes, "Test-C").change,
            ChangeType::RemovedField
        );
        assert_eq!(change_of(&changes, "Test-B").change, ChangeType::NewField);
        assert_eq!(change_of(&changes, "Test-D").change, ChangeType::NewField);
    }
    {
        let mut session = store.open_session()?;
        let d = session.load::<Plain>(doc_id).await?.expect("exists");
        let mut metadata = session.advanced().metadata_for(&d)?;
        metadata.remove("Test-A");
        metadata.insert("Test-B".into(), json!(["b", "b", "b"]));

        let changes = session.advanced().what_changed_for(&d)?;
        assert_eq!(
            change_of(&changes, "Test-A").change,
            ChangeType::RemovedField
        );
        assert_eq!(change_of(&changes, "Test-B").change, ChangeType::NewField);
    }
    store.close().await;
    Ok(())
}

/// Node serializes a `Map` as an array of pairs; a Rust `HashMap` is a JSON object, so the
/// removed entry is a removed property of `SomeData`.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn what_changed_removed_field_from_dictionary() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(
            Entity {
                id: None,
                some_data: HashMap::from([("Key".to_owned(), "Value".to_owned())]),
            },
            "entities/1",
        )?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let entity = session.load::<Entity>("entities/1").await?.expect("exists");
    entity.modify(|e| e.some_data.remove("Key"));

    let changes = &session.advanced().what_changed()?["entities/1"];
    assert_eq!(kinds(changes), [ChangeType::RemovedField]);
    assert_eq!(changes[0].field_path, "SomeData");
    assert_eq!(changes[0].field_name, "Key");
    assert_eq!(changes[0].field_full_name(), "SomeData.Key");
    assert_eq!(changes[0].field_old_value, Some(json!("Value")));
    assert_eq!(changes[0].field_new_value, None);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn removing_and_adding_same_amount_of_fields_to_object_should_work() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let doc_id = "d/1";
    store_plain_with_metadata(&store, doc_id).await?;
    {
        let mut session = store.open_session()?;
        let d = session.load::<Plain>(doc_id).await?.expect("exists");
        session
            .advanced()
            .metadata_for(&d)?
            .insert("Test-A".into(), json!(["b", "a", "c"]));

        let changes = session.advanced().what_changed()?;
        assert_eq!(changes.len(), 1);
        let changes = &changes[doc_id];
        assert_eq!(
            kinds(changes),
            [ChangeType::ArrayValueChanged, ChangeType::ArrayValueChanged]
        );
        assert!(
            changes.iter().all(|c| c.field_name == "Test-A"),
            "{changes:?}"
        );
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session()?;
        let d = session.load::<Plain>(doc_id).await?.expect("exists");
        session.advanced().metadata_for(&d)?.remove("Test-A");

        let changes = session.advanced().what_changed()?;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[doc_id][0].change, ChangeType::RemovedField);
    }
    {
        let mut session = store.open_session()?;
        let d = session.load::<Plain>(doc_id).await?.expect("exists");
        let mut metadata = session.advanced().metadata_for(&d)?;
        metadata.remove("Test-A");
        metadata.remove("Test-C");
        metadata.insert("Test-B".into(), json!(["b", "b", "b"]));
        metadata.insert("Test-D".into(), json!(["d", "d", "d"]));

        let changes = session.advanced().what_changed()?;
        assert_eq!(changes.len(), 1);
        let changes = &changes[doc_id];
        assert_eq!(changes.len(), 4, "{changes:?}");
        assert_eq!(
            change_of(changes, "Test-A").change,
            ChangeType::RemovedField
        );
        assert_eq!(
            change_of(changes, "Test-C").change,
            ChangeType::RemovedField
        );
        assert_eq!(change_of(changes, "Test-B").change, ChangeType::NewField);
        assert_eq!(change_of(changes, "Test-D").change, ChangeType::NewField);
    }
    {
        let mut session = store.open_session()?;
        let d = session.load::<Plain>(doc_id).await?.expect("exists");
        let mut metadata = session.advanced().metadata_for(&d)?;
        metadata.remove("Test-A");
        metadata.insert("Test-B".into(), json!(["b", "b", "b"]));

        let changes = session.advanced().what_changed()?;
        assert_eq!(changes.len(), 1);
        let changes = &changes[doc_id];
        assert_eq!(
            change_of(changes, "Test-A").change,
            ChangeType::RemovedField
        );
        assert_eq!(change_of(changes, "Test-B").change, ChangeType::NewField);
    }
    store.close().await;
    Ok(())
}
