//! The 21 scenarios of the session-model spike (`spikes/session-model/tests/a_tracked.rs`),
//! against a live server. Same names and order as the spike; where the spike counted requests
//! or batches on its fake server, these use the session's request count and the documents'
//! change vectors. s10 used a query; it uses `load_starting_with` here, which goes through
//! the same identity-map merge (queries merge results the same way, tested in
//! `tests/queries`).

use super::common::*;
use ravendb_client::documents::commands::batches::PatchCommandData;
use ravendb_client::documents::conventions::ChangeTracking;
use ravendb_client::documents::operations::PatchRequest;
use ravendb_client::documents::session::{ChangeType, OptimisticConcurrencyMode, SessionOptions};
use ravendb_client::prelude::*;
use serde_json::{Value, json};
use std::sync::mpsc;
use std::time::Duration;

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s01_store_new_documents_with_generated_ids() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    // HiLo id, generated on store and written back into the entity.
    let carol = session.store(User::new("Carol")).await?;
    assert_eq!(carol.id().as_deref(), Some("users/1-A"));
    assert_eq!(carol.read().id.as_deref(), Some("users/1-A"));
    assert_eq!(session.advanced().change_vector_for(&carol)?, None);

    // Server-generated id: unknown until save_changes. Company has no id field at all.
    let initech = session.store_with_id(
        Company {
            name: "Initech".into(),
            employees: 3,
        },
        "companies/",
    )?;
    assert_eq!(initech.id(), None);

    session.save_changes().await?;

    assert!(session.advanced().change_vector_for(&carol)?.is_some());
    let initech_id = initech
        .id()
        .expect("the handle learns the server-generated id");
    assert_eq!(
        raw(&store, &initech_id).await?.expect("stored")["Name"],
        "Initech"
    );
    let stored = raw(&store, "users/1-A").await?.expect("stored");
    assert_eq!(stored["@metadata"]["@collection"], "Users");
    assert!(
        stored.get("Id").is_none(),
        "the identity field is not stored in the body"
    );
    assert!(
        stored["@metadata"]["Raven-Rust-Type"]
            .as_str()
            .is_some_and(|t| t.ends_with("::User")),
        "{stored}"
    );

    // Updating it later goes to the generated id, not to a new document.
    let before = change_vector(&store, &initech_id).await?;
    initech.modify(|c| c.employees += 1);
    session.save_changes().await?;
    assert_ne!(change_vector(&store, &initech_id).await?, before);
    assert_eq!(
        raw(&store, &initech_id).await?.expect("stored")["Employees"],
        4
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s02_load_modify_save() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let alice = session.load::<User>("users/1").await?.expect("exists");
    let _bob = session.load::<User>("users/2").await?.expect("exists");
    let bob_before = change_vector(&store, "users/2").await?;

    alice.modify(|u| u.name = "Alicia".into());
    session.save_changes().await?;

    assert_eq!(
        change_vector(&store, "users/2").await?,
        bob_before,
        "only the changed document is sent"
    );
    let saved = raw(&store, "users/1").await?.expect("stored");
    assert_eq!(saved["Name"], "Alicia");
    assert_eq!(
        session.advanced().change_vector_for(&alice)?.as_deref(),
        saved["@metadata"]["@change-vector"].as_str()
    );

    let requests = session.advanced().number_of_requests();
    session.save_changes().await?;
    assert_eq!(
        session.advanced().number_of_requests(),
        requests,
        "nothing changed, no request"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s03_load_same_id_twice() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let first = session.load::<User>("users/1").await?.expect("exists");
    let requests = session.advanced().number_of_requests();
    let second = session.load::<User>("users/1").await?.expect("exists");
    assert_eq!(
        session.advanced().number_of_requests(),
        requests,
        "identity map hit"
    );
    assert!(first.ptr_eq(&second), "the same handle");

    first.modify(|u| u.name = "Alicia".into());
    second.modify(|u| u.visits = 5);
    assert_eq!(second.read().name, "Alicia");

    // Ids are case-insensitive, as in C#.
    let third = session.load::<User>("USERS/1").await?.expect("exists");
    assert!(third.ptr_eq(&first));

    session.save_changes().await?;
    let saved = raw(&store, "users/1").await?.expect("stored");
    assert_eq!(saved["Name"], "Alicia");
    assert_eq!(saved["Visits"], 5, "both edits were made to the one entity");
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s04_delete() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let bob = session.load::<User>("users/2").await?.expect("exists");
    session.delete(&bob)?;
    assert!(session.advanced().has_changes());
    session.save_changes().await?;
    assert!(raw(&store, "users/2").await?.is_none());

    let requests = session.advanced().number_of_requests();
    assert!(session.load::<User>("users/2").await?.is_none());
    assert_eq!(
        session.advanced().number_of_requests(),
        requests,
        "known missing, no request"
    );

    // By id, without loading.
    session.delete_by_id("companies/1")?;
    session.save_changes().await?;
    assert!(raw(&store, "companies/1").await?.is_none());
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s05_what_changed_and_has_changes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let alice = session.load::<User>("users/1").await?.expect("exists");
    assert!(!session.advanced().has_changes());

    alice.modify(|u| {
        u.name = "Alicia".into();
        u.tags.push("ops".into());
    });

    // The session sees the change without being told.
    assert!(session.advanced().has_changes());
    assert!(session.advanced().has_changed(&alice));
    let changes = session.advanced().what_changed()?;
    let alice_changes = &changes["users/1"];
    assert!(
        alice_changes
            .iter()
            .any(|c| c.change == ChangeType::FieldChanged
                && c.field_name == "Name"
                && c.field_old_value == Some(json!("Alice"))
                && c.field_new_value == Some(json!("Alicia"))),
        "{alice_changes:?}"
    );
    assert!(
        alice_changes
            .iter()
            .any(|c| c.change == ChangeType::ArrayValueAdded && c.field_name == "Tags"),
        "{alice_changes:?}"
    );

    let carol = session.store(User::new("Carol")).await?;
    assert_eq!(
        session.advanced().what_changed_for(&carol)?[0].change,
        ChangeType::DocumentAdded
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s06_evict() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let alice = session.load::<User>("users/1").await?.expect("exists");
    alice.modify(|u| u.name = "Alicia".into());
    session.advanced().evict(&alice);
    assert!(!session.advanced().has_changes());
    session.save_changes().await?;
    assert_eq!(
        raw(&store, "users/1").await?.expect("stored")["Name"],
        "Alice"
    );

    let requests = session.advanced().number_of_requests();
    let reloaded = session.load::<User>("users/1").await?.expect("exists");
    assert_eq!(session.advanced().number_of_requests(), requests + 1);
    assert!(!reloaded.ptr_eq(&alice), "a fresh handle");
    assert_eq!(reloaded.read().name, "Alice");
    assert_eq!(
        alice.read().name,
        "Alicia",
        "the evicted handle still works, detached"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s07_refresh() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let alice = session.load::<User>("users/1").await?.expect("exists");
    let elsewhere = alice.clone(); // held by another part of the request

    put_raw(
        &store,
        "users/1",
        "Users",
        json!({ "Name": "Alice (changed by another client)" }),
    )
    .await?;
    session.advanced().refresh(&alice).await?;

    assert_eq!(
        elsewhere.read().name,
        "Alice (changed by another client)",
        "every holder sees it"
    );
    assert_eq!(
        session.advanced().change_vector_for(&alice)?,
        Some(change_vector(&store, "users/1").await?)
    );
    assert!(!session.advanced().has_changes());
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s08_ignore_changes_for() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let alice = session.load::<User>("users/1").await?.expect("exists");
    alice.modify(|u| u.name = "Alicia".into());
    session.advanced().ignore_changes_for(&alice)?;

    // As in C#, what_changed/has_changed still report it; only save_changes skips it.
    assert!(session.advanced().has_changed(&alice));
    let requests = session.advanced().number_of_requests();
    session.save_changes().await?;
    assert_eq!(
        raw(&store, "users/1").await?.expect("stored")["Name"],
        "Alice"
    );
    assert_eq!(
        session.advanced().number_of_requests(),
        requests,
        "no batch"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s09_on_before_store_mutates_the_entity() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;
    let _audit = session.advanced().on_before_store(|event| {
        if let Some(user) = event.entity_mut::<User>() {
            user.last_modified_by = Some("audit".into());
        }
        event.metadata_mut().insert("Audited".into(), json!(true));
    });

    let alice = session.load::<User>("users/1").await?.expect("exists");
    alice.modify(|u| u.name = "Alicia".into());
    session.save_changes().await?;

    let saved = raw(&store, "users/1").await?.expect("stored");
    assert_eq!(saved["LastModifiedBy"], "audit");
    assert_eq!(saved["@metadata"]["Audited"], true);

    // The event changed the entity the caller holds, and the snapshot matches it.
    assert_eq!(alice.read().last_modified_by.as_deref(), Some("audit"));
    alice.modify(|u| u.visits += 1);
    let changes = session.advanced().what_changed_for(&alice)?;
    assert_eq!(changes.len(), 1, "only the new edit: {changes:?}");
    assert_eq!(changes[0].field_name, "Visits");
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s10_load_results_merge_into_the_identity_map() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let alice = session.load::<User>("users/1").await?.expect("exists");
    alice.modify(|u| {
        u.name = "Alicia".into();
        u.visits = 9;
    }); // not saved

    let users = session
        .advanced()
        .load_starting_with::<User>("users/")
        .await?;
    assert_eq!(users.len(), 2);
    let from_server = users
        .iter()
        .find(|u| u.id().as_deref() == Some("users/1"))
        .expect("users/1");
    assert!(
        from_server.ptr_eq(&alice),
        "the tracked handle, not a new copy"
    );
    assert_eq!(
        from_server.read().name,
        "Alicia",
        "the session's version wins over the server's"
    );
    assert_eq!(from_server.read().visits, 9);

    let requests = session.advanced().number_of_requests();
    let bob = session.load::<User>("users/2").await?.expect("exists");
    assert_eq!(
        session.advanced().number_of_requests(),
        requests,
        "tracked by the prefix load"
    );
    assert!(bob.ptr_eq(&users[1]));

    let bobs = session
        .advanced()
        .load_starting_with::<User>("users/")
        .matches("2")
        .await?;
    assert_eq!(bobs.len(), 1);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s11_includes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let alice = session
        .load::<User>("users/1")
        .include("CompanyId")
        .await?
        .expect("exists");
    let requests = session.advanced().number_of_requests();

    let company_id = alice.read().company_id.clone().expect("a company");
    let acme = session.load::<Company>(company_id).await?.expect("exists");
    assert_eq!(
        session.advanced().number_of_requests(),
        requests,
        "served from the includes"
    );
    assert_eq!(acme.read().name, "Acme");
    assert_eq!(acme.id().as_deref(), Some("companies/1"));

    session.load::<User>("users/1").include("CompanyId").await?;
    assert_eq!(
        session.advanced().number_of_requests(),
        requests,
        "user and include both tracked"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s12_no_tracking() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session_with(SessionOptions::new().no_tracking(true))?;

    let requests = session.advanced().number_of_requests();
    let first = session.load::<User>("users/1").await?.expect("exists");
    let second = session.load::<User>("users/1").await?.expect("exists");
    assert_eq!(
        session.advanced().number_of_requests(),
        requests + 2,
        "no identity map"
    );
    assert!(!first.ptr_eq(&second));

    let plain: User = first
        .try_into_inner()
        .expect("an untracked handle is the only one");
    assert_eq!(plain.name, "Alice");

    assert!(matches!(
        session.store(User::new("Carol")).await,
        Err(Error::InvalidOperation { .. })
    ));
    second.modify(|u| u.name = "ignored".into());
    session.save_changes().await?;
    assert_eq!(
        raw(&store, "users/1").await?.expect("stored")["Name"],
        "Alice"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s13_optimistic_concurrency_conflict() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;

    let mut session1 = store.open_session()?;
    session1
        .advanced()
        .set_optimistic_concurrency_mode(OptimisticConcurrencyMode::Writes)?;
    let mut session2 = store.open_session()?;
    session2
        .advanced()
        .set_optimistic_concurrency_mode(OptimisticConcurrencyMode::Writes)?;
    let in_1 = session1.load::<User>("users/1").await?.expect("exists");
    let in_2 = session2.load::<User>("users/1").await?.expect("exists");

    in_2.modify(|u| u.visits = 1);
    session2.save_changes().await?;

    in_1.modify(|u| u.visits = 2);
    let err = session1.save_changes().await.expect_err("conflict");
    assert!(
        matches!(err, Error::Concurrency { ref id, .. } if id.as_deref() == Some("users/1")),
        "{err}"
    );
    assert_eq!(raw(&store, "users/1").await?.expect("stored")["Visits"], 1);
    assert!(
        session1.advanced().has_changes(),
        "the failed save leaves the change pending"
    );

    // Without optimistic concurrency, an explicit change vector still forces the check.
    let mut session3 = store.open_session()?;
    session3.store_with_change_vector(User::new("Mallory"), "users/2", Some("A:999-stale"))?;
    assert!(matches!(
        session3.save_changes().await,
        Err(Error::Concurrency { .. })
    ));

    // With optimistic concurrency, a new document must not exist yet.
    let mut session4 = store.open_session()?;
    session4
        .advanced()
        .set_optimistic_concurrency_mode(OptimisticConcurrencyMode::Writes)?;
    let impostor = User {
        id: Some("users/2".into()),
        ..User::new("Impostor")
    };
    session4.store(impostor).await?;
    assert!(matches!(
        session4.save_changes().await,
        Err(Error::Concurrency { .. })
    ));
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s14_new_object_with_an_id_already_loaded() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let alice = session.load::<User>("users/1").await?.expect("exists");
    let impostor = User {
        id: Some("users/1".into()),
        ..User::new("Impostor")
    };
    let err = session.store(impostor).await.expect_err("not unique");
    assert!(matches!(err, Error::NonUniqueObject { .. }), "{err}");

    session.save_changes().await?;
    assert_eq!(alice.read().name, "Alice");
    assert_eq!(
        raw(&store, "users/1").await?.expect("stored")["Name"],
        "Alice"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s15_patch_result_flows_into_the_entity() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let alice = session.load::<User>("users/1").await?.expect("exists");
    session.advanced().defer(PatchCommandData::new(
        "users/1",
        None,
        PatchRequest::new("this.Visits = 5"),
    ));
    session.save_changes().await?;

    assert_eq!(
        alice.read().visits,
        5,
        "repopulated from the patched document"
    );

    alice.modify(|u| u.name = "Alicia".into());
    session.save_changes().await?;
    let saved = raw(&store, "users/1").await?.expect("stored");
    assert_eq!(saved["Name"], "Alicia");
    assert_eq!(saved["Visits"], 5, "the patch survives the next save");
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s16_unknown_fields_survive_a_save() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    put_raw(
        &store,
        "users/9",
        "Users",
        json!({ "Name": "Legacy", "LegacyCode": "X-1",
                "Address": { "Street": "s", "City": "c", "Zip": "z", "Floor": 3 } }),
    )
    .await?;
    let mut session = store.open_session()?;

    let user = session.load::<User>("users/9").await?.expect("exists");
    user.modify(|u| u.name = "Modern".into());
    session.save_changes().await?;

    let saved = raw(&store, "users/9").await?.expect("stored");
    assert_eq!(saved["Name"], "Modern");
    assert_eq!(saved["LegacyCode"], "X-1");
    assert_eq!(saved["Address"]["Floor"], 3);
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s17_numbers_written_by_other_clients_are_not_changes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    // A complete User document whose f64 field was written as an integer.
    put_raw(
        &store,
        "users/9",
        "Users",
        json!({ "Name": "Int", "Email": "", "CompanyId": null, "Visits": 0, "Score": 1,
                "LastModifiedBy": null, "Address": { "Street": "", "City": "", "Zip": "" },
                "Tags": [] }),
    )
    .await?;
    assert_ne!(
        json!(1),
        json!(1.0),
        "serde_json's own equality would see a change"
    );

    let mut session = store.open_session()?;
    let user = session.load::<User>("users/9").await?.expect("exists");
    user.modify(|_| {}); // borrow mutably without changing anything: the diff runs
    assert!(!session.advanced().has_changes());
    let requests = session.advanced().number_of_requests();
    session.save_changes().await?;
    assert_eq!(
        session.advanced().number_of_requests(),
        requests,
        "no batch"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s18_same_id_loaded_as_another_type() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let _alice = session.load::<User>("users/1").await?.expect("exists");
    let err = session
        .load::<Company>("users/1")
        .await
        .expect_err("another type");
    assert!(matches!(err, Error::TypeMismatch { .. }), "{err}");
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s19_borrowing_while_calling_the_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;
    let alice = session.load::<User>("users/1").await?.expect("exists");

    // The session never blocks on an entity; an outstanding guard is reported instead.
    let guard = alice.write();
    assert!(matches!(
        session.advanced().what_changed(),
        Err(Error::EntityLocked { .. })
    ));
    assert!(
        session.advanced().has_changes(),
        "a locked entity may have changed"
    );
    drop(guard);
    assert!(session.advanced().what_changed().is_ok());

    // But user code does block: the same id loaded twice is the same lock, so a write guard
    // and a second borrow on one thread never complete (std may also panic instead).
    let (done_tx, done_rx) = mpsc::channel();
    let other_handle = session.load::<User>("users/1").await?.expect("exists");
    std::thread::spawn(move || {
        let _w = alice.write();
        let _r = other_handle.read();
        let _ = done_tx.send(());
    });
    assert!(
        done_rx.recv_timeout(Duration::from_millis(200)).is_err(),
        "self-deadlock (the thread is leaked)"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s20_metadata() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;

    let alice = session.load::<User>("users/1").await?.expect("exists");
    session
        .advanced()
        .metadata_for(&alice)?
        .insert("Flag".into(), Value::Bool(true));
    assert!(session.advanced().has_changes());
    session.save_changes().await?;
    assert_eq!(
        raw(&store, "users/1").await?.expect("stored")["@metadata"]["Flag"],
        true
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn s21_model_fields_missing_from_the_document() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    // users/2 was written without most of User's fields; serde fills in defaults.

    // With dirty flags, an untouched entity is never serialized, so nothing is saved.
    let mut session = store.open_session()?;
    let _bob = session.load::<User>("users/2").await?.expect("exists");
    assert!(!session.advanced().has_changes());

    // With the full diff (what C# does), loading is enough: the defaults show up as new fields
    // and save_changes rewrites the document.
    let mut session =
        store.open_session_with(SessionOptions::new().change_tracking(ChangeTracking::FullDiff))?;
    let bob = session.load::<User>("users/2").await?.expect("exists");
    let changes = session.advanced().what_changed_for(&bob)?;
    assert!(
        changes.iter().all(|c| c.change == ChangeType::NewField),
        "{changes:?}"
    );
    assert!(changes.iter().any(|c| c.field_name == "Visits"));
    let before = change_vector(&store, "users/2").await?;
    session.save_changes().await?;
    assert_ne!(change_vector(&store, "users/2").await?, before);
    store.close().await;
    Ok(())
}
