//! Ported from the Node.js client's test/Ported/Issues/RavenDB_25154.ts (MIT):
//! `OptimisticConcurrencyMode::WritesAndReads` (RavenDB 7.2) checks the documents the session
//! read, not only the ones it writes.
//!
//! Not ported here:
//! - the `registerExternalLoadedIntoTheSession` cases (shouldRemoveFromIncluded_…,
//!   shouldTrackExternalEntity_…, shouldNotThrowConcurrencyException_whenExternallyTracked…,
//!   shouldThrowException_whenRegisteringExternalEntity…, shouldAllowReregistering…,
//!   shouldTrackMultipleExternalEntities_…, shouldNotTrackExternalEntity_…): as in C#, the
//!   method is internal to the client (subscription batches use it), so it's tested through
//!   subscription batch sessions (`batch_sessions_with_writes_and_reads_…` in
//!   `tests/subscriptions.rs`);
//! - the `prepareForSaveChanges` cases are unit tests in
//!   `src/documents/session/document_session.rs`.

use super::common::*;
use ravendb_client::documents::session::{ForceRevisionStrategy, OptimisticConcurrencyMode};
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Address {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    city: Option<String>,
    #[serde(default)]
    street: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Employee {
    #[serde(default)]
    id: Option<String>,
    first_name: String,
    #[serde(default)]
    address: Option<Address>,
}

type R<T> = ravendb_client::Result<T>;

const JERRY: &str = "employees/1-A";
const EGOR: &str = "employees/2-A";
const ADDRESS: &str = "addresses/1-A";

fn employee(first_name: &str, address: Option<Address>) -> Employee {
    Employee {
        id: None,
        first_name: first_name.to_owned(),
        address,
    }
}

fn street(street: &str) -> Option<Address> {
    Some(Address {
        street: Some(street.to_owned()),
        ..Address::default()
    })
}

fn city(city: &str) -> Option<Address> {
    Some(Address {
        city: Some(city.to_owned()),
        ..Address::default()
    })
}

fn jerry() -> Employee {
    employee("Jerry", None)
}

fn egor() -> Employee {
    employee("Egor", street("Ahad Ha'am"))
}

fn new_egor() -> Employee {
    employee("Egor", street("Mul HaHof Village"))
}

fn writes_and_reads(store: &DocumentStore) -> R<DocumentSession> {
    store.open_session_with(
        SessionOptions::new()
            .optimistic_concurrency_mode(OptimisticConcurrencyMode::WritesAndReads),
    )
}

/// Overwrites the employees (without a concurrency check, whatever the conventions say).
async fn store_employees(store: &DocumentStore, employees: Vec<(&str, Employee)>) -> R<()> {
    let mut session = store.open_session_with(
        SessionOptions::new().optimistic_concurrency_mode(OptimisticConcurrencyMode::None),
    )?;
    for (id, employee) in employees {
        session.store_with_id(employee, id)?;
    }
    session.save_changes().await
}

/// Jerry (living at addresses/1-A, a document of its own) and Egor.
async fn store_jerry_with_stored_address(store: &DocumentStore) -> R<()> {
    let mut session = store.open_session()?;
    let address = Address {
        id: Some(ADDRESS.to_owned()),
        city: Some("Harish".into()),
        street: Some("Erets Rd".into()),
    };
    session.store_with_id(address.clone(), ADDRESS)?;
    session.store_with_id(employee("Jerry", Some(address)), JERRY)?;
    session.store_with_id(egor(), EGOR)?;
    session.save_changes().await
}

async fn modify_egor_in_session(session: &mut DocumentSession) -> R<()> {
    let egor = session.load::<Employee>(EGOR).await?.expect("Egor exists");
    egor.modify(|e| e.address = street("Mul HaHof Village"));
    Ok(())
}

/// Changes the employee in another session; returns its new change vector.
async fn modify_in_background(
    store: &DocumentStore,
    id: &str,
    modify: impl FnOnce(&mut Employee),
) -> R<String> {
    let mut session = store.open_session()?;
    let employee = session.load::<Employee>(id).await?.expect("exists");
    employee.modify(modify);
    session.save_changes().await?;
    Ok(session
        .advanced()
        .change_vector_for(&employee)?
        .expect("saved"))
}

async fn move_jerry_to_hadera_in_background(store: &DocumentStore) -> R<String> {
    modify_in_background(store, JERRY, |j| j.address = city("Hadera")).await
}

async fn modify_address_in_background(store: &DocumentStore, city: &str) -> R<()> {
    let mut session = store.open_session()?;
    let address = session.load::<Address>(ADDRESS).await?.expect("exists");
    address.modify(|a| a.city = Some(city.to_owned()));
    session.save_changes().await
}

struct ConcurrencyError {
    message: String,
    id: Option<String>,
    expected: Option<String>,
    actual: Option<String>,
}

async fn save_changes_concurrency_error(session: &mut DocumentSession) -> ConcurrencyError {
    match session.save_changes().await {
        Err(Error::Concurrency {
            message,
            id,
            expected_change_vector,
            actual_change_vector,
            ..
        }) => ConcurrencyError {
            message,
            id,
            expected: expected_change_vector,
            actual: actual_change_vector,
        },
        other => panic!("expected a concurrency error, got {other:?}"),
    }
}

async fn assert_concurrency_error(session: &mut DocumentSession, expected_message: &str) {
    let error = save_changes_concurrency_error(session).await;
    assert!(
        error.message.contains(expected_message),
        "{}",
        error.message
    );
}

async fn load_fresh(store: &DocumentStore, id: &str) -> R<Option<Employee>> {
    let mut session = store.open_session()?;
    Ok(session
        .load::<Employee>(id)
        .await?
        .map(|doc| (*doc.read()).clone()))
}

async fn assert_egor_street(store: &DocumentStore, expected: &str) -> R<()> {
    let egor = load_fresh(store, EGOR).await?.expect("Egor exists");
    assert_eq!(egor.first_name, "Egor");
    assert_eq!(
        egor.address.and_then(|a| a.street).as_deref(),
        Some(expected)
    );
    Ok(())
}

async fn assert_jerry_city(store: &DocumentStore, expected: &str) -> R<()> {
    let jerry = load_fresh(store, JERRY).await?.expect("Jerry exists");
    assert_eq!(
        jerry.address.and_then(|a| a.city).as_deref(),
        Some(expected)
    );
    Ok(())
}

async fn assert_jerry_deleted(store: &DocumentStore) -> R<()> {
    assert!(load_fresh(store, JERRY).await?.is_none());
    Ok(())
}

async fn address_city(store: &DocumentStore) -> R<Option<String>> {
    let mut session = store.open_session()?;
    Ok(session
        .load::<Address>(ADDRESS)
        .await?
        .and_then(|doc| doc.read().city.clone()))
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_missing_document_created_in_the_background_fails_the_save() -> TestResult {
    // shouldThrowConcurrencyException_whenTrackedEntityIsNullButThenWasAddedInBackgroundSession
    let db = database().await?;
    let store = db.store()?;
    store_employees(&store, vec![(EGOR, egor())]).await?;

    let mut session = writes_and_reads(&store)?;
    assert!(session.load::<Employee>(JERRY).await?.is_none());
    modify_egor_in_session(&mut session).await?;

    store_employees(&store, vec![(JERRY, employee("Jerry", city("Hadera")))]).await?;

    assert_concurrency_error(&mut session, "Document 'employees/1-A' has been modified").await;
    assert_egor_street(&store, "Ahad Ha'am").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_document_deleted_by_id_and_edited_in_the_background_fails_the_save() -> TestResult {
    // shouldThrowConcurrencyException_whenTrackedEntityDeletedByIdButThenWasEditedInBackgroundSession
    let db = database().await?;
    let store = db.store()?;
    store_employees(&store, vec![(JERRY, jerry()), (EGOR, egor())]).await?;

    let mut session = writes_and_reads(&store)?;
    session.load::<Employee>(JERRY).await?;
    session.delete_by_id(JERRY)?;
    modify_egor_in_session(&mut session).await?;

    move_jerry_to_hadera_in_background(&store).await?;

    // The tracked-changes check goes before the delete.
    assert_concurrency_error(&mut session, "Document 'employees/1-A' has been modified").await;
    assert_egor_street(&store, "Ahad Ha'am").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_missing_include_is_checked() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let address = Address {
        id: Some(ADDRESS.to_owned()),
        city: Some("Harish".into()),
        street: Some("Erets Rd".into()),
    };

    // shouldNotThrowConcurrencyException_whenNonExistsEntityIncludedBySessionButThenWasNotAddedInBackgroundSession
    store_employees(
        &store,
        vec![
            (JERRY, employee("Jerry", Some(address.clone()))),
            (EGOR, egor()),
        ],
    )
    .await?;
    let mut session = writes_and_reads(&store)?;
    session
        .include("Address.Id")
        .load::<Employee>(JERRY)
        .await?
        .expect("Jerry exists");
    let requests = session.advanced().number_of_requests();
    assert!(session.load::<Address>(ADDRESS).await?.is_none());
    assert_eq!(session.advanced().number_of_requests(), requests);
    modify_egor_in_session(&mut session).await?;
    session.save_changes().await?;
    assert_egor_street(&store, "Mul HaHof Village").await?;

    // shouldThrowConcurrencyException_whenNonExistsEntityIncludedBySessionButThenWasAddedInBackgroundSession
    let mut session = writes_and_reads(&store)?;
    session
        .include("Address.Id")
        .load::<Employee>(JERRY)
        .await?;
    assert!(session.load::<Address>(ADDRESS).await?.is_none());
    modify_egor_in_session(&mut session).await?;
    {
        let mut background = store.open_session()?;
        background.store_with_id(address, ADDRESS)?;
        background.save_changes().await?;
    }
    assert_concurrency_error(&mut session, "Document 'addresses/1-A' has been modified").await;
    assert_egor_street(&store, "Mul HaHof Village").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn an_included_document_edited_in_the_background_fails_the_save() -> TestResult {
    // shouldThrowConcurrencyException_whenTrackedEntityIncludedBySessionButThenWasEditedInBackgroundSession
    let db = database().await?;
    let store = db.store()?;
    for action in SessionAction::ALL {
        store_jerry_with_stored_address(&store).await?;

        let mut session = writes_and_reads(&store)?;
        session
            .include("Address.Id")
            .load::<Employee>(JERRY)
            .await?;
        let requests = session.advanced().number_of_requests();
        let address = session.load::<Address>(ADDRESS).await?.expect("included");
        assert_eq!(session.advanced().number_of_requests(), requests);
        action.run(&mut session).await?;
        let expected = session.advanced().change_vector_for(&address)?;
        assert!(expected.as_deref().is_some_and(|cv| !cv.is_empty()));

        modify_address_in_background(&store, "Hadera").await?;

        let error = save_changes_concurrency_error(&mut session).await;
        assert!(
            error
                .message
                .contains("Document 'addresses/1-A' has been modified"),
            "{action:?}: {}",
            error.message
        );
        assert_eq!(error.id.as_deref(), Some(ADDRESS), "{action:?}");
        assert_eq!(error.expected, expected, "{action:?}");
        assert_egor_street(&store, "Ahad Ha'am").await?;
        assert_eq!(address_city(&store).await?.as_deref(), Some("Hadera"));
    }

    // shouldThrowConcurrencyException_whenEntityIncludedByIdInSessionButThenWasEditedInBackgroundSession:
    // included but never loaded from the session.
    let mut session = writes_and_reads(&store)?;
    session
        .include("Address.Id")
        .load::<Employee>(JERRY)
        .await?;
    modify_egor_in_session(&mut session).await?;
    modify_address_in_background(&store, "Tel Aviv").await?;
    assert_concurrency_error(&mut session, "Document 'addresses/1-A' has been modified").await;
    assert_egor_street(&store, "Ahad Ha'am").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn an_evicted_include_is_not_checked() -> TestResult {
    // shouldNotThrowConcurrencyException_whenIncludedDocumentEvictedFromSession
    let db = database().await?;
    let store = db.store()?;
    store_jerry_with_stored_address(&store).await?;

    let mut session = writes_and_reads(&store)?;
    session
        .include("Address.Id")
        .load::<Employee>(JERRY)
        .await?;
    let address = session.load::<Address>(ADDRESS).await?.expect("included");
    session.advanced().evict(&address);
    modify_egor_in_session(&mut session).await?;

    modify_address_in_background(&store, "Hadera").await?;

    session.save_changes().await?;
    assert_egor_street(&store, "Mul HaHof Village").await?;
    assert_eq!(address_city(&store).await?.as_deref(), Some("Hadera"));
    store.close().await;
    Ok(())
}

/// The session actions of the Node.js test, each followed by a background change to Jerry,
/// whom the session only read.
#[derive(Debug, Clone, Copy)]
enum SessionAction {
    Modify,
    PatchAfterLoad,
    PatchNoLoad,
    StoreOverwriteAfterLoadAndEvict,
    StoreOverwriteWithoutLoad,
    LoadAndDeleteById,
    LoadAndDeleteByEntity,
    MultiplePatches,
    ReplaceAddress,
    AttachmentWithLoad,
    AttachmentNoLoad,
    TimeSeriesNoLoad,
    TimeSeriesWithLoad,
    CounterWithLoad,
    CounterNoLoad,
    RevisionNoLoad,
    RevisionWithLoad,
}

impl SessionAction {
    const ALL: [SessionAction; 17] = [
        SessionAction::Modify,
        SessionAction::PatchAfterLoad,
        SessionAction::PatchNoLoad,
        SessionAction::StoreOverwriteAfterLoadAndEvict,
        SessionAction::StoreOverwriteWithoutLoad,
        SessionAction::LoadAndDeleteById,
        SessionAction::LoadAndDeleteByEntity,
        SessionAction::MultiplePatches,
        SessionAction::ReplaceAddress,
        SessionAction::AttachmentWithLoad,
        SessionAction::AttachmentNoLoad,
        SessionAction::TimeSeriesNoLoad,
        SessionAction::TimeSeriesWithLoad,
        SessionAction::CounterWithLoad,
        SessionAction::CounterNoLoad,
        SessionAction::RevisionNoLoad,
        SessionAction::RevisionWithLoad,
    ];

    async fn run(self, session: &mut DocumentSession) -> R<()> {
        const IMAGE: &[u8] = b"image data";
        const LIKES: &str = "profile-picture-likes";
        match self {
            SessionAction::Modify => modify_egor_in_session(session).await?,
            SessionAction::PatchAfterLoad => {
                let egor = session.load::<Employee>(EGOR).await?.expect("exists");
                session
                    .advanced()
                    .patch_entity(&egor, "Address.Street", "Mul HaHof Village")?;
            }
            SessionAction::PatchNoLoad => {
                session
                    .advanced()
                    .patch(EGOR, "Address.Street", "Mul HaHof Village")?;
            }
            SessionAction::StoreOverwriteAfterLoadAndEvict => {
                let egor = session.load::<Employee>(EGOR).await?.expect("exists");
                session.advanced().evict(&egor);
                session.store_with_id(new_egor(), EGOR)?;
            }
            SessionAction::StoreOverwriteWithoutLoad => {
                session.store_with_id(new_egor(), EGOR)?;
            }
            SessionAction::LoadAndDeleteById => {
                session.load::<Employee>(EGOR).await?;
                session.delete_by_id(EGOR)?;
            }
            SessionAction::LoadAndDeleteByEntity => {
                let egor = session.load::<Employee>(EGOR).await?.expect("exists");
                session.delete(&egor)?;
            }
            SessionAction::MultiplePatches => {
                let advanced = session.advanced();
                advanced.patch(EGOR, "Address.Street", "Mul HaHof Village")?;
                advanced.patch(EGOR, "FirstName", "Egor")?;
            }
            SessionAction::ReplaceAddress => {
                let egor = session.load::<Employee>(EGOR).await?.expect("exists");
                let address = Address {
                    street: Some("Mul HaHof Village".into()),
                    city: Some("Hadera".into()),
                    ..Address::default()
                };
                session
                    .advanced()
                    .patch_entity(&egor, "Address", &address)?;
            }
            SessionAction::AttachmentWithLoad => {
                let egor = session.load::<Employee>(EGOR).await?.expect("exists");
                session.advanced().attachments().store_for(
                    &egor,
                    "profile-picture",
                    IMAGE,
                    None,
                )?;
            }
            SessionAction::AttachmentNoLoad => {
                session
                    .advanced()
                    .attachments()
                    .store(EGOR, "profile-picture", IMAGE, None)?;
            }
            SessionAction::TimeSeriesNoLoad => {
                session.time_series_for(EGOR, LIKES)?.append_with_tag(
                    chrono::Utc::now(),
                    [322.0],
                    "super-like",
                )?;
            }
            SessionAction::TimeSeriesWithLoad => {
                let egor = session.load::<Employee>(EGOR).await?.expect("exists");
                session
                    .time_series_for_entity(&egor, LIKES)?
                    .append_with_tag(chrono::Utc::now(), [322.0], "super-like")?;
            }
            SessionAction::CounterWithLoad => {
                let egor = session.load::<Employee>(EGOR).await?.expect("exists");
                session.counters_for_entity(&egor).increment(LIKES, 1)?;
            }
            SessionAction::CounterNoLoad => {
                session.counters_for(EGOR).increment(LIKES, 1)?;
            }
            SessionAction::RevisionNoLoad => {
                session
                    .advanced()
                    .revisions()
                    .force_revision_creation_for_id(EGOR, ForceRevisionStrategy::Before)?;
            }
            SessionAction::RevisionWithLoad => {
                let egor = session.load::<Employee>(EGOR).await?.expect("exists");
                session
                    .advanced()
                    .revisions()
                    .force_revision_creation_for(&egor, ForceRevisionStrategy::Before)?;
            }
        }
        Ok(())
    }
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_document_read_and_changed_in_the_background_fails_the_save() -> TestResult {
    // shouldThrowConcurrencyException_whenTrackedEntityWasChangedInBackgroundSession
    let db = database().await?;
    let store = db.store()?;
    for action in SessionAction::ALL {
        store_employees(&store, vec![(JERRY, jerry()), (EGOR, egor())]).await?;

        let mut session = writes_and_reads(&store)?;
        let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
        action.run(&mut session).await?;
        let expected = session.advanced().change_vector_for(&loaded_jerry)?;
        assert!(expected.as_deref().is_some_and(|cv| !cv.is_empty()));

        let actual = move_jerry_to_hadera_in_background(&store).await?;

        let error = save_changes_concurrency_error(&mut session).await;
        assert!(
            error
                .message
                .contains("Document 'employees/1-A' has been modified"),
            "{action:?}: {}",
            error.message
        );
        assert_eq!(error.id.as_deref(), Some(JERRY), "{action:?}");
        assert_eq!(error.actual.as_deref(), Some(actual.as_str()), "{action:?}");
        assert_eq!(error.expected, expected, "{action:?}");
        assert_egor_street(&store, "Ahad Ha'am").await?;
        assert_jerry_city(&store, "Hadera").await?;
    }
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn conventions_set_the_mode_and_session_options_override_it() -> TestResult {
    // shouldThrowConcurrencyException_whenOptimisticConcurrencyModeIsSetViaConventions
    let db = database().await?;
    let store = store_with(&db, |c| {
        c.optimistic_concurrency_mode(OptimisticConcurrencyMode::WritesAndReads)
    })?;
    for action in SessionAction::ALL {
        store_employees(&store, vec![(JERRY, jerry()), (EGOR, egor())]).await?;

        let mut session = store.open_session()?;
        session.load::<Employee>(JERRY).await?;
        action.run(&mut session).await?;
        move_jerry_to_hadera_in_background(&store).await?;

        let error = save_changes_concurrency_error(&mut session).await;
        assert!(
            error
                .message
                .contains("Document 'employees/1-A' has been modified"),
            "{action:?}: {}",
            error.message
        );
        assert_eq!(error.id.as_deref(), Some(JERRY));
        assert_egor_street(&store, "Ahad Ha'am").await?;
        assert_jerry_city(&store, "Hadera").await?;
    }

    // sessionOptions_shouldOverride_conventions
    store_employees(&store, vec![(JERRY, jerry())]).await?;
    let mut session = store.open_session_with(
        SessionOptions::new().optimistic_concurrency_mode(OptimisticConcurrencyMode::None),
    )?;
    session.load::<Employee>(JERRY).await?;
    move_jerry_to_hadera_in_background(&store).await?;
    session.save_changes().await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reads_are_checked_by_every_save_of_the_session() -> TestResult {
    // shouldThrowConcurrencyException_whenNoCommandsInSessionButTrackedEntityWasChangedInBackgroundSession
    let db = database().await?;
    let store = db.store()?;
    store_employees(&store, vec![(JERRY, jerry()), (EGOR, egor())]).await?;

    let mut session = writes_and_reads(&store)?;
    let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
    modify_egor_in_session(&mut session).await?;
    let expected = session.advanced().change_vector_for(&loaded_jerry)?;
    session.save_changes().await?;

    let actual = move_jerry_to_hadera_in_background(&store).await?;

    let error = save_changes_concurrency_error(&mut session).await;
    assert!(
        error
            .message
            .contains("Document 'employees/1-A' has been modified"),
        "{}",
        error.message
    );
    assert_eq!(error.id.as_deref(), Some(JERRY));
    assert_eq!(error.actual.as_deref(), Some(actual.as_str()));
    assert_eq!(error.expected, expected);
    assert_egor_street(&store, "Mul HaHof Village").await?;
    assert_jerry_city(&store, "Hadera").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn the_sessions_own_changes_dont_fail_the_next_save() -> TestResult {
    // shouldNotThrowConcurrencyException_whenSavingAgainAfterPatchingLoadedEntity, and the
    // same after a JavaScript patch, an attachment and a counter (the batch result gives the
    // read document a new change vector, which the next read check must send).
    let db = database().await?;
    let store = db.store()?;
    for change in ["json patch", "javascript patch", "attachment", "counter"] {
        store_employees(&store, vec![(JERRY, jerry()), (EGOR, egor())]).await?;

        let mut session = writes_and_reads(&store)?;
        let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
        let loaded_egor = session.load::<Employee>(EGOR).await?.expect("exists");
        match change {
            "json patch" => session.advanced().patch_entity(
                &loaded_egor,
                "Address.Street",
                "Mul HaHof Village",
            )?,
            "javascript patch" => {
                // A waiting JavaScript patch keeps the document's patches JavaScript.
                let advanced = session.advanced();
                advanced.increment_entity(&loaded_egor, "Visits", &1)?;
                advanced.patch_entity(&loaded_egor, "Address.Street", "Mul HaHof Village")?;
            }
            "attachment" => {
                session.advanced().attachments().store_for(
                    &loaded_egor,
                    "profile-picture",
                    &b"image data"[..],
                    None,
                )?;
                loaded_egor.modify(|e| e.address = street("Mul HaHof Village"));
            }
            _ => {
                session
                    .counters_for_entity(&loaded_egor)
                    .increment("profile-picture-likes", 1)?;
                loaded_egor.modify(|e| e.address = street("Mul HaHof Village"));
            }
        }
        session.save_changes().await?;

        loaded_jerry.modify(|j| j.address = city("Tel Aviv"));
        session
            .save_changes()
            .await
            .unwrap_or_else(|e| panic!("{change}: {e}"));

        assert_egor_street(&store, "Mul HaHof Village").await?;
        assert_jerry_city(&store, "Tel Aviv").await?;
    }
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn deletes_check_themselves() -> TestResult {
    let db = database().await?;
    let store = db.store()?;

    // shouldThrowConcurrencyException_whenTrackedEntityDeletedByEntityButThenWasEditedInBackgroundSession:
    // the delete carries the change vector, so the tracked-changes check leaves Jerry out.
    store_employees(&store, vec![(JERRY, jerry()), (EGOR, egor())]).await?;
    let mut session = writes_and_reads(&store)?;
    let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
    session.delete(&loaded_jerry)?;
    modify_egor_in_session(&mut session).await?;
    let expected = session
        .advanced()
        .change_vector_for(&loaded_jerry)?
        .expect("loaded");
    let actual = move_jerry_to_hadera_in_background(&store).await?;
    let error = save_changes_concurrency_error(&mut session).await;
    assert!(
        error.message.contains(&format!(
            "Document employees/1-A has change vector {actual}, but Delete was called with change vector '{expected}'"
        )),
        "{}",
        error.message
    );
    assert_eq!(error.id.as_deref(), Some(JERRY));
    assert_egor_street(&store, "Ahad Ha'am").await?;
    assert_jerry_city(&store, "Hadera").await?;

    // shouldNotThrowConcurrencyException_whenTrackedEntityDeletedByIdWithoutChangeVectorButThenWasNotEditedInBackgroundSession
    let mut session = writes_and_reads(&store)?;
    session.load::<Employee>(JERRY).await?;
    session.delete_by_id(JERRY)?;
    modify_egor_in_session(&mut session).await?;
    session.save_changes().await?;
    assert_egor_street(&store, "Mul HaHof Village").await?;
    assert_jerry_deleted(&store).await?;

    // shouldNotThrowConcurrencyException_whenTrackedEntityDeletedByIdWithChangeVectorButThenWasNotEditedInBackgroundSession2
    store_employees(&store, vec![(JERRY, jerry()), (EGOR, egor())]).await?;
    let mut session = writes_and_reads(&store)?;
    let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
    let actual = session.advanced().change_vector_for(&loaded_jerry)?;
    session.delete_by_id_with_change_vector(JERRY, "test")?;
    modify_egor_in_session(&mut session).await?;
    let error = save_changes_concurrency_error(&mut session).await;
    assert!(
        error
            .message
            .contains("but Delete was called with change vector 'test'"),
        "{}",
        error.message
    );
    assert_eq!(error.id.as_deref(), Some(JERRY));
    assert_eq!(error.actual, actual);
    assert_eq!(error.expected.as_deref(), Some("test"));
    assert_egor_street(&store, "Ahad Ha'am").await?;
    assert_eq!(
        load_fresh(&store, JERRY)
            .await?
            .expect("not deleted")
            .first_name,
        "Jerry"
    );

    // shouldNotThrowConcurrencyException_whenSavingAgainAfterDeletingById
    let mut session = writes_and_reads(&store)?;
    session.load::<Employee>(JERRY).await?;
    session.delete_by_id(JERRY)?;
    session.save_changes().await?;
    modify_egor_in_session(&mut session).await?;
    session.save_changes().await?;
    assert_egor_street(&store, "Mul HaHof Village").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_document_read_and_deleted_in_the_background_fails_the_save() -> TestResult {
    let db = database().await?;
    let store = db.store()?;

    // shouldThrowConcurrencyException_whenTrackedEntityLoadedButThenWasDeleted(ById)InBackgroundSession
    for delete_by_id in [false, true] {
        store_employees(&store, vec![(JERRY, jerry()), (EGOR, egor())]).await?;
        let mut session = writes_and_reads(&store)?;
        let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
        let expected = session
            .advanced()
            .change_vector_for(&loaded_jerry)?
            .expect("loaded");
        {
            let mut background = store.open_session()?;
            if delete_by_id {
                background.delete_by_id(JERRY)?;
            } else {
                let jerry = background.load::<Employee>(JERRY).await?.expect("exists");
                background.delete(&jerry)?;
            }
            background.save_changes().await?;
        }

        let error = save_changes_concurrency_error(&mut session).await;
        assert!(
            error.message.contains(&format!(
                "Document 'employees/1-A' has been modified since it was loaded. The expected change vector '{expected}' does not match the current change vector 'string.Empty'."
            )),
            "{}",
            error.message
        );
        assert_eq!(error.id.as_deref(), Some(JERRY));
        assert_eq!(error.actual.as_deref().unwrap_or_default(), "");
        assert_eq!(error.expected.as_deref(), Some(expected.as_str()));
        assert_egor_street(&store, "Ahad Ha'am").await?;
        assert_jerry_deleted(&store).await?;
    }

    // shouldThrowConcurrencyException_whenTrackedEntityLoadedButThenWasDeletedInBackgroundSession2
    for (delete_by_id, delete_by_id_in_session) in
        [(true, true), (true, false), (false, true), (false, false)]
    {
        store_employees(&store, vec![(JERRY, jerry()), (EGOR, egor())]).await?;
        let mut session = writes_and_reads(&store)?;
        let mut expected = None;
        if delete_by_id_in_session {
            session.delete_by_id(JERRY)?;
        } else {
            let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
            expected = session.advanced().change_vector_for(&loaded_jerry)?;
            session.delete(&loaded_jerry)?;
        }
        {
            let mut background = store.open_session()?;
            if delete_by_id {
                background.delete_by_id(JERRY)?;
            } else {
                let jerry = background.load::<Employee>(JERRY).await?.expect("exists");
                background.delete(&jerry)?;
            }
            background.save_changes().await?;
        }

        if delete_by_id_in_session {
            session.save_changes().await?;
        } else {
            let error = save_changes_concurrency_error(&mut session).await;
            assert!(
                error
                    .message
                    .contains("does not exist, but delete was called with change vector"),
                "{}",
                error.message
            );
            assert_eq!(
                error.id.as_deref().map(str::to_lowercase).as_deref(),
                Some("employees/1-a")
            );
            assert_eq!(error.actual.as_deref().unwrap_or_default(), "");
            assert_eq!(error.expected, expected);
        }
        assert_egor_street(&store, "Ahad Ha'am").await?;
        assert_jerry_deleted(&store).await?;
    }
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn storing_over_a_document_fails_the_save() -> TestResult {
    let db = database().await?;
    let store = db.store()?;

    // shouldThrowConcurrencyException_whenTrackedEntityEvictedFromTheSessionAndThenAddedBack
    store_jerry_with_stored_address(&store).await?;
    let mut session = writes_and_reads(&store)?;
    session
        .include("Address.Id")
        .load::<Employee>(JERRY)
        .await?;
    assert!(session.load::<Address>(ADDRESS).await?.is_some());
    let loaded_egor = session.load::<Employee>(EGOR).await?.expect("exists");
    session.advanced().evict(&loaded_egor);
    session.store_with_id(new_egor(), EGOR)?;
    save_changes_concurrency_error(&mut session).await;

    // shouldThrowConcurrencyException_whenTrackedEntityReStored
    let mut session = writes_and_reads(&store)?;
    session.store_with_id(new_egor(), EGOR)?;
    save_changes_concurrency_error(&mut session).await;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn an_evicted_document_is_not_checked() -> TestResult {
    let db = database().await?;
    let store = db.store()?;

    // shouldNotThrowConcurrencyException_whenTrackedEntityEvictedFromSession and
    // shouldHandleEvictAndReload_withTrackingEnabled2/3 (evicted before or after the change)
    for evict_before_the_change in [false, true] {
        store_employees(
            &store,
            vec![(JERRY, employee("Jerry", city("Hadera"))), (EGOR, egor())],
        )
        .await?;
        let mut session = writes_and_reads(&store)?;
        let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
        let expected = session.advanced().change_vector_for(&loaded_jerry)?;
        modify_egor_in_session(&mut session).await?;
        if evict_before_the_change {
            session.advanced().evict(&loaded_jerry);
        }
        let actual = modify_in_background(&store, JERRY, |j| j.address = city("Tel Aviv")).await?;
        assert_ne!(Some(actual), expected);
        if !evict_before_the_change {
            session.advanced().evict(&loaded_jerry);
        }
        session.save_changes().await?;

        assert_egor_street(&store, "Mul HaHof Village").await?;
        let jerry = load_fresh(&store, JERRY).await?.expect("exists");
        assert_eq!(jerry.first_name, "Jerry");
        assert_jerry_city(&store, "Tel Aviv").await?;
    }

    // shouldNotTrack_afterEvictingAllLoadedEntities
    store_employees(
        &store,
        vec![(JERRY, jerry()), (EGOR, employee("Egor", None))],
    )
    .await?;
    let mut session = writes_and_reads(&store)?;
    let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
    let loaded_egor = session.load::<Employee>(EGOR).await?.expect("exists");
    session.advanced().evict(&loaded_jerry);
    session.advanced().evict(&loaded_egor);
    assert!(!session.advanced().is_loaded(JERRY));
    assert!(!session.advanced().is_loaded(EGOR));
    modify_in_background(&store, JERRY, |j| j.first_name = "Jeremy".into()).await?;
    modify_in_background(&store, EGOR, |e| e.first_name = "Greg".into()).await?;
    session.save_changes().await?;
    assert_eq!(
        load_fresh(&store, JERRY).await?.expect("exists").first_name,
        "Jeremy"
    );
    assert_eq!(
        load_fresh(&store, EGOR).await?.expect("exists").first_name,
        "Greg"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reloading_an_evicted_document_checks_the_new_change_vector() -> TestResult {
    // shouldHandleEvictAndReload_withTrackingEnabled
    let db = database().await?;
    let store = db.store()?;
    store_employees(&store, vec![(JERRY, employee("Jerry", city("Hadera")))]).await?;

    let mut session = writes_and_reads(&store)?;
    let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
    let original = session.advanced().change_vector_for(&loaded_jerry)?;
    modify_in_background(&store, JERRY, |j| j.address = city("Tel Aviv")).await?;
    session.advanced().evict(&loaded_jerry);

    let reloaded = session.load::<Employee>(JERRY).await?.expect("exists");
    assert_ne!(session.advanced().change_vector_for(&reloaded)?, original);
    assert_eq!(
        reloaded
            .read()
            .address
            .as_ref()
            .and_then(|a| a.city.as_deref()),
        Some("Tel Aviv")
    );

    modify_in_background(&store, JERRY, |j| j.first_name = "Jeremy".into()).await?;
    let error = save_changes_concurrency_error(&mut session).await;
    assert!(
        error
            .message
            .contains("Document 'employees/1-A' has been modified"),
        "{}",
        error.message
    );
    assert_eq!(error.id.as_deref(), Some(JERRY));
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_refreshed_document_is_checked_with_its_new_change_vector() -> TestResult {
    let db = database().await?;
    let store = db.store()?;

    // shouldNotThrowConcurrencyException_whenEntityModifiedInBackgroundSessionButThenRefreshed
    store_employees(&store, vec![(JERRY, jerry()), (EGOR, egor())]).await?;
    let mut session = writes_and_reads(&store)?;
    let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
    session.load::<Employee>(EGOR).await?;
    modify_in_background(&store, JERRY, |j| j.address = city("Tel Aviv")).await?;
    session.advanced().refresh(&loaded_jerry).await?;
    assert_eq!(
        loaded_jerry
            .read()
            .address
            .as_ref()
            .and_then(|a| a.city.as_deref()),
        Some("Tel Aviv")
    );
    modify_egor_in_session(&mut session).await?;
    session.save_changes().await?;
    assert_egor_street(&store, "Mul HaHof Village").await?;

    // shouldThrowConcurrencyException_whenRefreshedEntityModifiedInBackgroundSession
    store_employees(
        &store,
        vec![(JERRY, employee("Jerry", city("Hadera"))), (EGOR, egor())],
    )
    .await?;
    let mut session = writes_and_reads(&store)?;
    let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
    session.load::<Employee>(EGOR).await?;
    modify_in_background(&store, JERRY, |j| j.address = city("Tel Aviv")).await?;
    session.advanced().refresh(&loaded_jerry).await?;
    let expected = session.advanced().change_vector_for(&loaded_jerry)?;
    modify_egor_in_session(&mut session).await?;
    let actual = modify_in_background(&store, JERRY, |j| j.first_name = "Jeremy".into()).await?;
    assert_ne!(Some(actual.clone()), expected);

    let error = save_changes_concurrency_error(&mut session).await;
    assert!(
        error
            .message
            .contains("Document 'employees/1-A' has been modified"),
        "{}",
        error.message
    );
    assert_eq!(error.id.as_deref(), Some(JERRY));
    assert_eq!(error.actual.as_deref(), Some(actual.as_str()));
    assert_eq!(error.expected, expected);
    assert_egor_street(&store, "Ahad Ha'am").await?;
    let jerry = load_fresh(&store, JERRY).await?.expect("exists");
    assert_eq!(jerry.first_name, "Jeremy");
    assert_jerry_city(&store, "Tel Aviv").await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn refreshing_several_documents_updates_their_change_vectors() -> TestResult {
    // shouldUpdateChangeVector_whenRefreshingMultipleEntities
    let db = database().await?;
    let store = db.store()?;
    store_employees(
        &store,
        vec![
            (JERRY, jerry()),
            (EGOR, employee("Egor", None)),
            ("employees/3-A", employee("Alice", None)),
        ],
    )
    .await?;

    let mut session = writes_and_reads(&store)?;
    let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
    let loaded_egor = session.load::<Employee>(EGOR).await?.expect("exists");
    let alice = session
        .load::<Employee>("employees/3-A")
        .await?
        .expect("exists");
    let jerry_cv = session.advanced().change_vector_for(&loaded_jerry)?;
    let egor_cv = session.advanced().change_vector_for(&loaded_egor)?;
    let alice_cv = session.advanced().change_vector_for(&alice)?;

    modify_in_background(&store, JERRY, |j| j.first_name = "Jeremy".into()).await?;
    modify_in_background(&store, EGOR, |e| e.first_name = "Greg".into()).await?;

    session
        .advanced()
        .refresh_many(&[loaded_jerry.clone(), loaded_egor.clone(), alice.clone()])
        .await?;
    assert_ne!(
        session.advanced().change_vector_for(&loaded_jerry)?,
        jerry_cv
    );
    assert_ne!(session.advanced().change_vector_for(&loaded_egor)?, egor_cv);
    assert_eq!(session.advanced().change_vector_for(&alice)?, alice_cv);
    assert_eq!(loaded_jerry.read().first_name, "Jeremy");
    assert_eq!(loaded_egor.read().first_name, "Greg");
    assert_eq!(alice.read().first_name, "Alice");

    session.save_changes().await?;

    // shouldRefreshAndMaintainTracking_whenEntityModifiedLocally
    store_employees(&store, vec![(JERRY, employee("Jerry", city("Hadera")))]).await?;
    let mut session = writes_and_reads(&store)?;
    let loaded_jerry = session.load::<Employee>(JERRY).await?.expect("exists");
    loaded_jerry.modify(|j| {
        if let Some(address) = j.address.as_mut() {
            address.street = Some("Local Street".into());
        }
    });
    session.advanced().refresh(&loaded_jerry).await?;
    {
        let jerry = loaded_jerry.read();
        let address = jerry.address.as_ref().expect("address");
        assert_eq!(address.street, None);
        assert_eq!(address.city.as_deref(), Some("Hadera"));
    }
    assert!(session.advanced().is_loaded(JERRY));
    loaded_jerry.modify(|j| j.first_name = "Jeremy".into());
    session.save_changes().await?;
    assert_eq!(
        load_fresh(&store, JERRY).await?.expect("exists").first_name,
        "Jeremy"
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn writes_and_reads_checks_both_what_it_writes_and_what_it_read() -> TestResult {
    let db = database().await?;
    let store = db.store()?;

    // writesAndReads_shouldStillDetectConcurrencyOnReadOnlyEntity_whenModifiedEntityIsExcludedFromTrackCommand
    store_employees(&store, vec![(JERRY, jerry()), (EGOR, egor())]).await?;
    let mut session = writes_and_reads(&store)?;
    session.load::<Employee>(JERRY).await?;
    let loaded_egor = session.load::<Employee>(EGOR).await?.expect("exists");
    loaded_egor.modify(|e| e.address = street("New Street"));
    move_jerry_to_hadera_in_background(&store).await?;
    assert_concurrency_error(&mut session, JERRY).await;

    // writesAndReads_shouldStillDetectConcurrencyOnModifiedEntity_viaPutCommand
    store_employees(&store, vec![(JERRY, jerry()), (EGOR, egor())]).await?;
    let mut session = writes_and_reads(&store)?;
    session.load::<Employee>(JERRY).await?;
    let loaded_egor = session.load::<Employee>(EGOR).await?.expect("exists");
    loaded_egor.modify(|e| e.address = street("New Street"));
    modify_in_background(&store, EGOR, |e| e.address = street("Background Street")).await?;
    assert_concurrency_error(&mut session, EGOR).await;

    // writesAndReads_concurrencyCheckModeDisabled_shouldStillBeTracked
    store_employees(&store, vec![(JERRY, jerry())]).await?;
    let mut session = writes_and_reads(&store)?;
    session.load::<Employee>(JERRY).await?;
    session.store_with_change_vector(employee("NewEmployee", None), "employees/3-A", None)?;
    modify_in_background(&store, JERRY, |j| j.first_name = "Background".into()).await?;
    assert_concurrency_error(&mut session, JERRY).await;
    store.close().await;
    Ok(())
}
