//! Design (a), tracked handles. The same scenarios, in the same order and with the same names,
//! are in tests/b_owned.rs, so the two files can be read side by side (or diffed).

use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Map, Value, json};
use session_model_spike::common::{ChangeType, Error, SessionOptions};
use session_model_spike::model::{Company, User, seeded};
use session_model_spike::server::Command;
use session_model_spike::tracked::Session;

#[tokio::test]
async fn s01_store_new_documents_with_generated_ids() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    // HiLo id, generated on store and written back into the entity.
    let carol = session.store(User::new("Carol")).await.unwrap();
    assert_eq!(carol.id().as_deref(), Some("users/1-A"));
    assert_eq!(carol.read().id.as_deref(), Some("users/1-A"));
    assert_eq!(session.change_vector_for(&carol).unwrap(), None);

    // Server-generated id: unknown until save_changes. Company has no id field at all.
    let initech = session
        .store_with_id(
            Company {
                name: "Initech".into(),
                employees: 3,
            },
            "companies/",
        )
        .unwrap();
    assert_eq!(initech.id(), None);

    session.save_changes().await.unwrap();

    assert!(session.change_vector_for(&carol).unwrap().is_some());
    let initech_id = initech
        .id()
        .expect("the handle learns the server-generated id");
    assert_eq!(server.raw(&initech_id).unwrap()["Name"], "Initech");
    let stored = server.raw("users/1-A").unwrap();
    assert_eq!(stored["@metadata"]["@collection"], "Users");
    assert!(
        stored.get("Id").is_none(),
        "the identity field is not stored in the body"
    );

    // Updating it later goes to the generated id, not to a new document.
    initech.modify(|c| c.employees += 1);
    session.save_changes().await.unwrap();
    assert_eq!(server.last_batch(), vec![format!("PUT {initech_id}")]);
    assert_eq!(server.len(), 5);
}

#[tokio::test]
async fn s02_load_modify_save() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let alice = session.load::<User>("users/1").await.unwrap().unwrap();
    let _bob = session.load::<User>("users/2").await.unwrap().unwrap();

    alice.modify(|u| u.name = "Alicia".into());
    session.save_changes().await.unwrap();

    assert_eq!(
        server.last_batch(),
        vec!["PUT users/1"],
        "only the changed document is sent"
    );
    let saved = server.raw("users/1").unwrap();
    assert_eq!(saved["Name"], "Alicia");
    assert_eq!(
        session.change_vector_for(&alice).unwrap().as_deref(),
        saved["@metadata"]["@change-vector"].as_str()
    );

    let requests = server.request_count();
    session.save_changes().await.unwrap();
    assert_eq!(
        server.request_count(),
        requests,
        "nothing changed, no request"
    );
}

#[tokio::test]
async fn s03_load_same_id_twice() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let first = session.load::<User>("users/1").await.unwrap().unwrap();
    let requests = server.request_count();
    let second = session.load::<User>("users/1").await.unwrap().unwrap();
    assert_eq!(server.request_count(), requests, "identity map hit");
    assert!(first.ptr_eq(&second), "the same handle");

    first.modify(|u| u.name = "Alicia".into());
    second.modify(|u| u.visits = 5);
    assert_eq!(second.read().name, "Alicia");

    // Ids are case-insensitive, as in C#.
    let third = session.load::<User>("USERS/1").await.unwrap().unwrap();
    assert!(third.ptr_eq(&first));

    session.save_changes().await.unwrap();
    let saved = server.raw("users/1").unwrap();
    assert_eq!(saved["Name"], "Alicia");
    assert_eq!(saved["Visits"], 5, "both edits were made to the one entity");
}

#[tokio::test]
async fn s04_delete() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let bob = session.load::<User>("users/2").await.unwrap().unwrap();
    session.delete(&bob).unwrap();
    assert!(session.has_changes());
    session.save_changes().await.unwrap();
    assert_eq!(server.last_batch(), vec!["DELETE users/2"]);
    assert!(server.raw("users/2").is_none());

    let requests = server.request_count();
    assert!(session.load::<User>("users/2").await.unwrap().is_none());
    assert_eq!(
        server.request_count(),
        requests,
        "known missing, no request"
    );

    // By id, without loading.
    session.delete_by_id("companies/1").unwrap();
    session.save_changes().await.unwrap();
    assert!(server.raw("companies/1").is_none());
}

#[tokio::test]
async fn s05_what_changed_and_has_changes() {
    let (_server, store) = seeded();
    let mut session = Session::open(&store);

    let alice = session.load::<User>("users/1").await.unwrap().unwrap();
    assert!(!session.has_changes());

    alice.modify(|u| {
        u.name = "Alicia".into();
        u.tags.push("ops".into());
    });

    // The session sees the change without being told.
    assert!(session.has_changes());
    assert!(session.has_changed(&alice));
    let changes = session.what_changed().unwrap();
    let alice_changes = &changes["users/1"];
    assert!(
        alice_changes
            .iter()
            .any(|c| c.change == ChangeType::FieldChanged
                && c.field_name == "Name"
                && c.field_old_value == Some(json!("Alice"))
                && c.field_new_value == Some(json!("Alicia")))
    );
    assert!(
        alice_changes
            .iter()
            .any(|c| c.change == ChangeType::ArrayValueAdded && c.field_name == "Tags")
    );

    let carol = session.store(User::new("Carol")).await.unwrap();
    assert_eq!(
        session.what_changed_for(&carol).unwrap()[0].change,
        ChangeType::DocumentAdded
    );
}

#[tokio::test]
async fn s06_evict() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let alice = session.load::<User>("users/1").await.unwrap().unwrap();
    alice.modify(|u| u.name = "Alicia".into());
    session.evict(&alice);
    assert!(!session.has_changes());
    session.save_changes().await.unwrap();
    assert_eq!(server.raw("users/1").unwrap()["Name"], "Alice");

    let requests = server.request_count();
    let reloaded = session.load::<User>("users/1").await.unwrap().unwrap();
    assert_eq!(server.request_count(), requests + 1);
    assert!(!reloaded.ptr_eq(&alice), "a fresh handle");
    assert_eq!(reloaded.read().name, "Alice");
    assert_eq!(
        alice.read().name,
        "Alicia",
        "the evicted handle still works, detached"
    );
}

#[tokio::test]
async fn s07_refresh() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let alice = session.load::<User>("users/1").await.unwrap().unwrap();
    let elsewhere = alice.clone(); // held by another part of the request

    server.put_raw(
        "users/1",
        "Users",
        json!({ "Name": "Alice (changed by another client)" }),
    );
    session.refresh(&alice).await.unwrap();

    assert_eq!(
        elsewhere.read().name,
        "Alice (changed by another client)",
        "every holder sees it"
    );
    assert_eq!(
        session.change_vector_for(&alice).unwrap().as_deref(),
        server.raw("users/1").unwrap()["@metadata"]["@change-vector"].as_str()
    );
    assert!(!session.has_changes());
}

#[tokio::test]
async fn s08_ignore_changes_for() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let alice = session.load::<User>("users/1").await.unwrap().unwrap();
    alice.modify(|u| u.name = "Alicia".into());
    session.ignore_changes_for(&alice).unwrap();

    // As in C#, what_changed/has_changed still report it; only save_changes skips it.
    assert!(session.has_changed(&alice));
    session.save_changes().await.unwrap();
    assert_eq!(server.raw("users/1").unwrap()["Name"], "Alice");
    assert_eq!(server.batch_count(), 0);
}

#[tokio::test]
async fn s09_on_before_store_mutates_the_entity() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);
    session.on_before_store(|event| {
        if let Some(user) = event.entity_mut::<User>() {
            user.last_modified_by = Some("audit".into());
        }
        event.metadata_mut().insert("Audited".into(), json!(true));
    });

    let alice = session.load::<User>("users/1").await.unwrap().unwrap();
    alice.modify(|u| u.name = "Alicia".into());
    session.save_changes().await.unwrap();

    let saved = server.raw("users/1").unwrap();
    assert_eq!(saved["LastModifiedBy"], "audit");
    assert_eq!(saved["@metadata"]["Audited"], true);

    // The event changed the entity the caller holds, and the snapshot matches it.
    assert_eq!(alice.read().last_modified_by.as_deref(), Some("audit"));
    alice.modify(|u| u.visits += 1);
    let changes = session.what_changed_for(&alice).unwrap();
    assert_eq!(changes.len(), 1, "only the new edit: {changes:?}");
    assert_eq!(changes[0].field_name, "Visits");
}

#[tokio::test]
async fn s10_query_results_merge_into_the_identity_map() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let alice = session.load::<User>("users/1").await.unwrap().unwrap();
    alice.modify(|u| {
        u.name = "Alicia".into();
        u.visits = 9;
    }); // not saved

    let users = session.query::<User>(None).await.unwrap();
    assert_eq!(users.len(), 2);
    let from_query = users
        .iter()
        .find(|u| u.id().as_deref() == Some("users/1"))
        .unwrap();
    assert!(
        from_query.ptr_eq(&alice),
        "the tracked handle, not a new copy"
    );
    assert_eq!(
        from_query.read().name,
        "Alicia",
        "the session's version wins over the server's"
    );
    assert_eq!(from_query.read().visits, 9);

    let requests = server.request_count();
    let bob = session.load::<User>("users/2").await.unwrap().unwrap();
    assert_eq!(server.request_count(), requests, "tracked by the query");
    assert!(bob.ptr_eq(&users[1]));

    let bobs = session
        .query::<User>(Some(("Name", json!("Bob"))))
        .await
        .unwrap();
    assert_eq!(bobs.len(), 1);
}

#[tokio::test]
async fn s11_includes() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let alice = session
        .load_with_includes::<User>("users/1", &["CompanyId"])
        .await
        .unwrap()
        .unwrap();
    let requests = server.request_count();

    let company_id = alice.read().company_id.clone().unwrap();
    let acme = session.load::<Company>(&company_id).await.unwrap().unwrap();
    assert_eq!(server.request_count(), requests, "served from the includes");
    assert_eq!(acme.read().name, "Acme");
    assert_eq!(acme.id().as_deref(), Some("companies/1"));

    session
        .load_with_includes::<User>("users/1", &["CompanyId"])
        .await
        .unwrap();
    assert_eq!(
        server.request_count(),
        requests,
        "user and include both tracked"
    );
}

#[tokio::test]
async fn s12_no_tracking() {
    let (server, store) = seeded();
    let options = SessionOptions {
        no_tracking: true,
        ..SessionOptions::default()
    };
    let mut session = Session::open_with(&store, options);

    let requests = server.request_count();
    let first = session.load::<User>("users/1").await.unwrap().unwrap();
    let second = session.load::<User>("users/1").await.unwrap().unwrap();
    assert_eq!(server.request_count(), requests + 2, "no identity map");
    assert!(!first.ptr_eq(&second));

    let plain: User = first
        .try_into_inner()
        .expect("an untracked handle is the only one");
    assert_eq!(plain.name, "Alice");

    assert!(matches!(
        session.store(User::new("Carol")).await,
        Err(Error::InvalidOperation(_))
    ));
    second.modify(|u| u.name = "ignored".into());
    session.save_changes().await.unwrap();
    assert_eq!(server.raw("users/1").unwrap()["Name"], "Alice");
}

#[tokio::test]
async fn s13_optimistic_concurrency_conflict() {
    let (server, store) = seeded();
    let options = SessionOptions {
        optimistic_concurrency: true,
        ..SessionOptions::default()
    };

    let mut session1 = Session::open_with(&store, options.clone());
    let mut session2 = Session::open_with(&store, options.clone());
    let in_1 = session1.load::<User>("users/1").await.unwrap().unwrap();
    let in_2 = session2.load::<User>("users/1").await.unwrap().unwrap();

    in_2.modify(|u| u.visits = 1);
    session2.save_changes().await.unwrap();

    in_1.modify(|u| u.visits = 2);
    let err = session1.save_changes().await.unwrap_err();
    assert!(
        matches!(err, Error::Concurrency { ref id, .. } if id == "users/1"),
        "{err}"
    );
    assert_eq!(server.raw("users/1").unwrap()["Visits"], 1);
    assert!(
        session1.has_changes(),
        "the failed save leaves the change pending"
    );

    // Without optimistic concurrency, an explicit change vector still forces the check.
    let mut session3 = Session::open(&store);
    session3
        .store_with_change_vector(User::new("Mallory"), "users/2", "A:999-stale")
        .unwrap();
    assert!(matches!(
        session3.save_changes().await,
        Err(Error::Concurrency { .. })
    ));

    // With optimistic concurrency, a new document must not exist yet.
    let mut session4 = Session::open_with(&store, options);
    let impostor = User {
        id: Some("users/2".into()),
        ..User::new("Impostor")
    };
    session4.store(impostor).await.unwrap();
    assert!(matches!(
        session4.save_changes().await,
        Err(Error::Concurrency { .. })
    ));
}

#[tokio::test]
async fn s14_new_object_with_an_id_already_loaded() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let alice = session.load::<User>("users/1").await.unwrap().unwrap();
    let impostor = User {
        id: Some("users/1".into()),
        ..User::new("Impostor")
    };
    let err = session.store(impostor).await.unwrap_err();
    assert!(matches!(err, Error::NonUniqueObject { .. }), "{err}");

    session.save_changes().await.unwrap();
    assert_eq!(alice.read().name, "Alice");
    assert_eq!(server.raw("users/1").unwrap()["Name"], "Alice");
}

#[tokio::test]
async fn s15_patch_result_flows_into_the_entity() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let alice = session.load::<User>("users/1").await.unwrap().unwrap();
    let mut set = Map::new();
    set.insert("Visits".into(), json!(5));
    session.defer(Command::Patch {
        id: "users/1".into(),
        change_vector: None,
        set,
    });
    session.save_changes().await.unwrap();

    assert_eq!(
        alice.read().visits,
        5,
        "repopulated from the patched document"
    );

    alice.modify(|u| u.name = "Alicia".into());
    session.save_changes().await.unwrap();
    let saved = server.raw("users/1").unwrap();
    assert_eq!(saved["Name"], "Alicia");
    assert_eq!(saved["Visits"], 5, "the patch survives the next save");
}

#[tokio::test]
async fn s16_unknown_fields_survive_a_save() {
    let (server, store) = seeded();
    server.put_raw(
        "users/9",
        "Users",
        json!({ "Name": "Legacy", "LegacyCode": "X-1",
                "Address": { "Street": "s", "City": "c", "Zip": "z", "Floor": 3 } }),
    );
    let mut session = Session::open(&store);

    let user = session.load::<User>("users/9").await.unwrap().unwrap();
    user.modify(|u| u.name = "Modern".into());
    session.save_changes().await.unwrap();

    let saved = server.raw("users/9").unwrap();
    assert_eq!(saved["Name"], "Modern");
    assert_eq!(saved["LegacyCode"], "X-1");
    assert_eq!(saved["Address"]["Floor"], 3);
}

#[tokio::test]
async fn s17_numbers_written_by_other_clients_are_not_changes() {
    let (server, store) = seeded();
    // A complete User document whose f64 field was written as an integer.
    server.put_raw(
        "users/9",
        "Users",
        json!({ "Name": "Int", "Email": "", "CompanyId": null, "Visits": 0, "Score": 1,
                "LastModifiedBy": null, "Address": { "Street": "", "City": "", "Zip": "" },
                "Tags": [] }),
    );
    assert_ne!(
        json!(1),
        json!(1.0),
        "serde_json's own equality would see a change"
    );

    let mut session = Session::open(&store);
    let user = session.load::<User>("users/9").await.unwrap().unwrap();
    user.modify(|_| {}); // borrow mutably without changing anything: the diff runs
    assert!(!session.has_changes());
    session.save_changes().await.unwrap();
    assert_eq!(server.batch_count(), 0);
}

#[tokio::test]
async fn s18_same_id_loaded_as_another_type() {
    let (_server, store) = seeded();
    let mut session = Session::open(&store);

    let _alice = session.load::<User>("users/1").await.unwrap().unwrap();
    let err = session.load::<Company>("users/1").await.unwrap_err();
    assert!(matches!(err, Error::TypeMismatch { .. }), "{err}");
}

#[tokio::test]
async fn s19_borrowing_while_calling_the_session() {
    let (_server, store) = seeded();
    let mut session = Session::open(&store);
    let alice = session.load::<User>("users/1").await.unwrap().unwrap();

    // The session never blocks on an entity; an outstanding guard is reported instead.
    let guard = alice.write();
    assert!(matches!(
        session.what_changed(),
        Err(Error::EntityLocked { .. })
    ));
    assert!(session.has_changes(), "a locked entity may have changed");
    drop(guard);
    assert!(session.what_changed().is_ok());

    // But user code does block: the same id loaded twice is the same lock, so a write guard
    // and a second borrow on one thread never complete (std may also panic instead).
    let (done_tx, done_rx) = mpsc::channel();
    let other_handle = session.load::<User>("users/1").await.unwrap().unwrap();
    std::thread::spawn(move || {
        let _w = alice.write();
        let _r = other_handle.read();
        let _ = done_tx.send(());
    });
    assert!(
        done_rx.recv_timeout(Duration::from_millis(200)).is_err(),
        "self-deadlock (the thread is leaked)"
    );
}

#[tokio::test]
async fn s20_metadata() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let alice = session.load::<User>("users/1").await.unwrap().unwrap();
    session
        .metadata_for(&alice)
        .unwrap()
        .insert("Flag".into(), Value::Bool(true));
    assert!(session.has_changes());
    session.save_changes().await.unwrap();
    assert_eq!(server.raw("users/1").unwrap()["@metadata"]["Flag"], true);
}

#[tokio::test]
async fn s21_model_fields_missing_from_the_document() {
    let (server, store) = seeded();
    // users/2 was written without most of User's fields; serde fills in defaults.

    // With dirty flags, an untouched entity is never serialized, so nothing is saved.
    let mut session = Session::open(&store);
    let _bob = session.load::<User>("users/2").await.unwrap().unwrap();
    assert!(!session.has_changes());

    // With the full diff (what C# does), loading is enough: the defaults show up as new fields
    // and save_changes rewrites the document.
    let options = SessionOptions {
        dirty_tracking: false,
        ..SessionOptions::default()
    };
    let mut session = Session::open_with(&store, options);
    let bob = session.load::<User>("users/2").await.unwrap().unwrap();
    let changes = session.what_changed_for(&bob).unwrap();
    assert!(
        changes.iter().all(|c| c.change == ChangeType::NewField),
        "{changes:?}"
    );
    assert!(changes.iter().any(|c| c.field_name == "Visits"));
    session.save_changes().await.unwrap();
    assert_eq!(server.last_batch(), vec!["PUT users/2"]);
}
