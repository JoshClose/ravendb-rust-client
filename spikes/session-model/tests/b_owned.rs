//! Design (b), owned values. The same scenarios, in the same order and with the same names,
//! are in tests/a_tracked.rs, so the two files can be read side by side (or diffed).

use serde_json::{Map, Value, json};
use session_model_spike::common::{ChangeType, Error, SessionOptions};
use session_model_spike::model::{Company, User, seeded};
use session_model_spike::owned::Session;
use session_model_spike::server::Command;

#[tokio::test]
async fn s01_store_new_documents_with_generated_ids() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    // HiLo id, generated on store and written back through `&mut`.
    let mut carol = User::new("Carol");
    let carol_id = session.store(&mut carol).await.unwrap();
    assert_eq!(carol_id, "users/1-A");
    assert_eq!(carol.id.as_deref(), Some("users/1-A"));
    assert_eq!(session.change_vector_for(&carol_id).unwrap(), None);

    // Server-generated id: unknown until save_changes. Company has no id field at all.
    let mut initech = Company {
        name: "Initech".into(),
        employees: 3,
    };
    session.store_with_id(&mut initech, "companies/").unwrap();

    session.save_changes().await.unwrap();

    assert!(session.change_vector_for(&carol_id).unwrap().is_some());
    let stored = server.raw("users/1-A").unwrap();
    assert_eq!(stored["@metadata"]["@collection"], "Users");
    assert!(
        stored.get("Id").is_none(),
        "the identity field is not stored in the body"
    );

    // The generated id never reaches the caller: `initech` has no id field and save_changes
    // can't hand it back. Storing it again under the prefix creates a second document.
    initech.employees += 1;
    session.store_with_id(&mut initech, "companies/").unwrap();
    session.save_changes().await.unwrap();
    assert_eq!(server.len(), 6, "a duplicate Initech");
}

#[tokio::test]
async fn s02_load_modify_save() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let mut alice = session.load::<User>("users/1").await.unwrap().unwrap();
    let _bob = session.load::<User>("users/2").await.unwrap().unwrap();

    alice.name = "Alicia".into();
    session.store(&mut alice).await.unwrap();
    session.save_changes().await.unwrap();

    assert_eq!(
        server.last_batch(),
        vec!["PUT users/1"],
        "only the changed document is sent"
    );
    let saved = server.raw("users/1").unwrap();
    assert_eq!(saved["Name"], "Alicia");
    assert_eq!(
        session.change_vector_for("users/1").unwrap().as_deref(),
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

    let mut first = session.load::<User>("users/1").await.unwrap().unwrap();
    let requests = server.request_count();
    let mut second = session.load::<User>("users/1").await.unwrap().unwrap();
    assert_eq!(
        server.request_count(),
        requests,
        "snapshot hit (but deserialized again)"
    );

    first.name = "Alicia".into();
    second.visits = 5;
    assert_eq!(second.name, "Alice", "independent copies");

    // Ids are case-insensitive, as in C#.
    let third = session.load::<User>("USERS/1").await.unwrap().unwrap();
    assert_eq!(third.name, "Alice");

    session.store(&mut first).await.unwrap();
    session.store(&mut second).await.unwrap(); // last store wins
    session.save_changes().await.unwrap();
    let saved = server.raw("users/1").unwrap();
    assert_eq!(saved["Visits"], 5);
    assert_eq!(saved["Name"], "Alice", "the first edit was silently lost");
}

#[tokio::test]
async fn s04_delete() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let _bob = session.load::<User>("users/2").await.unwrap().unwrap();
    session.delete("users/2").unwrap();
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
    session.delete("companies/1").unwrap();
    session.save_changes().await.unwrap();
    assert!(server.raw("companies/1").is_none());
}

#[tokio::test]
async fn s05_what_changed_and_has_changes() {
    let (_server, store) = seeded();
    let mut session = Session::open(&store);

    let mut alice = session.load::<User>("users/1").await.unwrap().unwrap();
    assert!(!session.has_changes());

    alice.name = "Alicia".into();
    alice.tags.push("ops".into());

    // The session can't see changes to a value it doesn't own.
    assert!(!session.has_changes());
    assert!(session.what_changed().is_empty());

    session.store(&mut alice).await.unwrap();
    assert!(session.has_changes());
    assert!(session.has_changed("users/1"));
    let changes = session.what_changed();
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

    let mut carol = User::new("Carol");
    let carol_id = session.store(&mut carol).await.unwrap();
    assert_eq!(
        session.what_changed_for(&carol_id)[0].change,
        ChangeType::DocumentAdded
    );
}

#[tokio::test]
async fn s06_evict() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let mut alice = session.load::<User>("users/1").await.unwrap().unwrap();
    alice.name = "Alicia".into();
    session.store(&mut alice).await.unwrap();
    session.evict("users/1");
    assert!(!session.has_changes());
    session.save_changes().await.unwrap();
    assert_eq!(server.raw("users/1").unwrap()["Name"], "Alice");

    let requests = server.request_count();
    let reloaded = session.load::<User>("users/1").await.unwrap().unwrap();
    assert_eq!(server.request_count(), requests + 1);
    assert_eq!(reloaded.name, "Alice");
    assert_eq!(alice.name, "Alicia", "the caller's value is untouched");
}

#[tokio::test]
async fn s07_refresh() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let mut alice = session.load::<User>("users/1").await.unwrap().unwrap();
    let elsewhere = alice.clone(); // held by another part of the request

    server.put_raw(
        "users/1",
        "Users",
        json!({ "Name": "Alice (changed by another client)" }),
    );
    alice = session.refresh::<User>("users/1").await.unwrap();

    assert_eq!(alice.name, "Alice (changed by another client)");
    assert_eq!(elsewhere.name, "Alice", "other copies are stale");
    assert_eq!(
        session.change_vector_for("users/1").unwrap().as_deref(),
        server.raw("users/1").unwrap()["@metadata"]["@change-vector"].as_str()
    );
    assert!(!session.has_changes());
}

#[tokio::test]
async fn s08_ignore_changes_for() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let mut alice = session.load::<User>("users/1").await.unwrap().unwrap();
    alice.name = "Alicia".into();
    session.store(&mut alice).await.unwrap();
    session.ignore_changes_for("users/1").unwrap();

    assert!(session.has_changed("users/1"));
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

    let mut alice = session.load::<User>("users/1").await.unwrap().unwrap();
    alice.name = "Alicia".into();
    session.store(&mut alice).await.unwrap();
    session.save_changes().await.unwrap();

    let saved = server.raw("users/1").unwrap();
    assert_eq!(saved["LastModifiedBy"], "audit");
    assert_eq!(saved["@metadata"]["Audited"], true);

    // The event ran on a copy rebuilt from JSON; the caller's value never saw it. Storing that
    // value again (after another edit) shows the event's field as a change back to null.
    assert_eq!(alice.last_modified_by, None);
    alice.visits += 1;
    session.store(&mut alice).await.unwrap();
    let changes = session.what_changed_for("users/1");
    assert_eq!(
        changes.len(),
        2,
        "the new edit and a spurious revert: {changes:?}"
    );
    assert!(changes.iter().any(|c| c.field_name == "LastModifiedBy"));
}

#[tokio::test]
async fn s10_query_results_merge_into_the_identity_map() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let mut alice = session.load::<User>("users/1").await.unwrap().unwrap();
    alice.name = "Alicia".into();
    session.store(&mut alice).await.unwrap(); // not saved
    alice.visits = 9; // not stored either

    let users = session.query::<User>(None).await.unwrap();
    assert_eq!(users.len(), 2);
    let from_query = users
        .iter()
        .find(|u| u.id.as_deref() == Some("users/1"))
        .unwrap();
    assert_eq!(
        from_query.name, "Alicia",
        "the session's pending store wins over the server's"
    );
    assert_eq!(
        from_query.visits, 0,
        "a third copy, without the unstored edit"
    );

    let requests = server.request_count();
    let bob = session.load::<User>("users/2").await.unwrap().unwrap();
    assert_eq!(server.request_count(), requests, "tracked by the query");
    assert_eq!(bob, users[1]);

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

    let company_id = alice.company_id.clone().unwrap();
    let acme = session.load::<Company>(&company_id).await.unwrap().unwrap();
    assert_eq!(server.request_count(), requests, "served from the includes");
    assert_eq!(acme.name, "Acme");
    // `acme` doesn't know its id; the caller has to keep `company_id` next to it.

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
    let mut second = session.load::<User>("users/1").await.unwrap().unwrap();
    assert_eq!(server.request_count(), requests + 2, "no identity map");

    let plain: User = first; // already a plain value
    assert_eq!(plain.name, "Alice");

    let mut carol = User::new("Carol");
    assert!(matches!(
        session.store(&mut carol).await,
        Err(Error::InvalidOperation(_))
    ));
    second.name = "ignored".into();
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
    let mut in_1 = session1.load::<User>("users/1").await.unwrap().unwrap();
    let mut in_2 = session2.load::<User>("users/1").await.unwrap().unwrap();

    in_2.visits = 1;
    session2.store(&mut in_2).await.unwrap();
    session2.save_changes().await.unwrap();

    in_1.visits = 2;
    session1.store(&mut in_1).await.unwrap();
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
    let mut mallory = User::new("Mallory");
    session3
        .store_with_change_vector(&mut mallory, "users/2", "A:999-stale")
        .unwrap();
    assert!(matches!(
        session3.save_changes().await,
        Err(Error::Concurrency { .. })
    ));

    // With optimistic concurrency, a new document must not exist yet.
    let mut session4 = Session::open_with(&store, options);
    let mut impostor = User {
        id: Some("users/2".into()),
        ..User::new("Impostor")
    };
    session4.store(&mut impostor).await.unwrap();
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
    let mut impostor = User {
        id: Some("users/1".into()),
        ..User::new("Impostor")
    };
    // Indistinguishable from an update: there is no NonUniqueObjectException in this design.
    session.store(&mut impostor).await.unwrap();

    session.save_changes().await.unwrap();
    assert_eq!(alice.name, "Alice");
    let saved = server.raw("users/1").unwrap();
    assert_eq!(saved["Name"], "Impostor");
    assert_eq!(
        saved["CompanyId"],
        Value::Null,
        "fields the new object didn't set are wiped"
    );
}

#[tokio::test]
async fn s15_patch_result_flows_into_the_entity() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let mut alice = session.load::<User>("users/1").await.unwrap().unwrap();
    let mut set = Map::new();
    set.insert("Visits".into(), json!(5));
    session.defer(Command::Patch {
        id: "users/1".into(),
        change_vector: None,
        set,
    });
    session.save_changes().await.unwrap();

    assert_eq!(alice.visits, 0, "the caller's copy is stale");

    alice.name = "Alicia".into();
    session.store(&mut alice).await.unwrap();
    session.save_changes().await.unwrap();
    let saved = server.raw("users/1").unwrap();
    assert_eq!(saved["Name"], "Alicia");
    assert_eq!(
        saved["Visits"], 0,
        "storing the stale copy reverted the patch"
    );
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

    let mut user = session.load::<User>("users/9").await.unwrap().unwrap();
    user.name = "Modern".into();
    session.store(&mut user).await.unwrap();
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
    let mut user = session.load::<User>("users/9").await.unwrap().unwrap();
    session.store(&mut user).await.unwrap(); // store without changing anything: the diff runs
    assert!(!session.has_changes());
    session.save_changes().await.unwrap();
    assert_eq!(server.batch_count(), 0);
}

#[tokio::test]
async fn s18_same_id_loaded_as_another_type() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let _alice = session.load::<User>("users/1").await.unwrap().unwrap();
    // No identity, no type check: serde decides, and a Company happily deserializes from a user.
    let mut company = session.load::<Company>("users/1").await.unwrap().unwrap();
    assert_eq!(company.name, "Alice");

    // Storing it writes a Company-shaped document over the user.
    company.employees = 1;
    session.store_with_id(&mut company, "users/1").unwrap();
    assert_eq!(
        session.pending_type("users/1"),
        Some(std::any::type_name::<Company>())
    );
    session.save_changes().await.unwrap();
    assert!(
        server.raw("users/1").unwrap().get("Email").is_none(),
        "user fields are gone"
    );
}

#[tokio::test]
async fn s19_borrowing_while_calling_the_session() {
    let (_server, store) = seeded();
    let mut session = Session::open(&store);
    let alice = session.load::<User>("users/1").await.unwrap().unwrap();

    // Plain values: borrowing one doesn't involve the session, so nothing can deadlock.
    let name = &alice.name;
    session.save_changes().await.unwrap();
    assert_eq!(name, "Alice");
}

#[tokio::test]
async fn s20_metadata() {
    let (server, store) = seeded();
    let mut session = Session::open(&store);

    let _alice = session.load::<User>("users/1").await.unwrap().unwrap();
    session
        .metadata_for("users/1")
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

    // A loaded value is never serialized unless it is stored, so nothing is saved.
    let mut session = Session::open(&store);
    let mut bob = session.load::<User>("users/2").await.unwrap().unwrap();
    assert!(!session.has_changes());

    // Storing it unchanged shows the defaults as new fields, and save_changes rewrites it.
    session.store(&mut bob).await.unwrap();
    let changes = session.what_changed_for("users/2");
    assert!(
        changes.iter().all(|c| c.change == ChangeType::NewField),
        "{changes:?}"
    );
    assert!(changes.iter().any(|c| c.field_name == "Visits"));
    session.save_changes().await.unwrap();
    assert_eq!(server.last_batch(), vec!["PUT users/2"]);
}
