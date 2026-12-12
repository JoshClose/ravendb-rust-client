//! Revisions in the session. Ported from the Node.js client's test/Ported/RevisionsTest.ts,
//! test/Ported/ForceRevisionCreation.ts and test/Ported/Documents/CanQueryAndIncludeRevisions.ts
//! (MIT). Each section names its source; revisions are turned on with
//! `ConfigureRevisionsOperation` for the collections a test writes.

// Without `licensed-tests`, the imports and helpers only the licensed tests use are unused.
#![cfg_attr(not(feature = "licensed-tests"), allow(unused_imports, dead_code))]

use super::common::*;
use chrono::{DateTime, Utc};
use ravendb_client::documents::operations::revisions::{
    ConfigureRevisionsOperation, RevisionsCollectionConfiguration, RevisionsConfiguration,
};
use ravendb_client::documents::session::ForceRevisionStrategy;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// A user that remembers change vectors of its own revisions (the Node tests patch these
/// properties in).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "Users")]
struct Versioned {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    change_vector: Option<String>,
    #[serde(default)]
    change_vectors: Vec<String>,
}

/// A document in a collection of its own, written by [`setup_revisions`] to see when the
/// configuration is in effect.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
#[ravendb(collection = "RevisionProbes")]
struct RevisionProbe {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    attempt: u32,
}

/// Node's `setupRevisions(store, false, minimum)`: revisions for the users and companies.
///
/// The server answers once the configuration is committed to the cluster, but the database
/// applies it a moment later. So the configuration also covers a probe collection, and this
/// writes to it until a write produces a revision.
async fn setup_revisions(store: &DocumentStore, minimum: i64) -> ravendb_client::Result<()> {
    let configuration = RevisionsCollectionConfiguration::new().minimum_revisions_to_keep(minimum);
    let result = store
        .maintenance()
        .send(ConfigureRevisionsOperation::new(
            RevisionsConfiguration::new()
                .collection("Users", configuration.clone())
                .collection("Companies", configuration.clone())
                .collection("RevisionProbes", configuration),
        ))
        .await?;
    assert!(result.raft_command_index.is_some_and(|index| index > 0));
    let id = "revisionprobes/1";
    for attempt in 0..100 {
        let mut session = store.open_session()?;
        session.store_with_id(RevisionProbe { id: None, attempt }, id)?;
        session.save_changes().await?;
        if session.advanced().revisions().get_count_for(id).await? > 0 {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the revisions configuration was not applied within 10 seconds");
}

/// When the server last wrote `id`: the `@last-modified` of its newest revision. The tests
/// read revisions "before" this time rather than the client's clock, which may differ from the
/// server's.
async fn last_modified(store: &DocumentStore, id: &str) -> ravendb_client::Result<DateTime<Utc>> {
    let mut session = store.open_session()?;
    let metadata = session.advanced().revisions().get_metadata_for(id).await?;
    let newest = metadata.first().expect("a revision");
    Ok(newest["@last-modified"]
        .as_str()
        .expect("a last-modified time")
        .parse()
        .expect("an ISO 8601 time"))
}

/// Stores `id` named `name`, then renames it `{name}{i}` for each of `renames` sessions:
/// `renames + 1` revisions.
async fn store_and_rename(
    store: &DocumentStore,
    id: &str,
    name: &str,
    renames: usize,
) -> TestResult {
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named(name), id)?;
        session.save_changes().await?;
    }
    for i in 0..renames {
        let mut session = store.open_session()?;
        let user = session.load::<Person>(id).await?.expect("exists");
        user.write().name = Some(format!("{name}{i}"));
        session.save_changes().await?;
    }
    Ok(())
}

fn change_vector_of(metadata: &serde_json::Map<String, serde_json::Value>) -> String {
    metadata["@change-vector"]
        .as_str()
        .expect("a change vector")
        .to_owned()
}

// --- RevisionsTest.ts -------------------------------------------------------------------------

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_handle_revisions() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 4).await?;
    for i in 0..4 {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named(&format!("user{}", i + 1)), "users/1")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let names = |revisions: &[Doc<Person>]| -> Vec<String> {
        revisions
            .iter()
            .map(|revision| revision.read().name.clone().unwrap_or_default())
            .collect()
    };
    let all = session
        .advanced()
        .revisions()
        .get_for::<Person>("users/1")
        .await?;
    assert_eq!(names(&all), ["user4", "user3", "user2", "user1"]);
    let skip_first = session
        .advanced()
        .revisions()
        .get_for::<Person>("users/1")
        .start(1)
        .await?;
    assert_eq!(names(&skip_first), ["user3", "user2", "user1"]);
    let skip_first_take_two = session
        .advanced()
        .revisions()
        .get_for::<Person>("users/1")
        .start(1)
        .page_size(2)
        .await?;
    assert_eq!(names(&skip_first_take_two), ["user3", "user2"]);

    let all_metadata = session
        .advanced()
        .revisions()
        .get_metadata_for("users/1")
        .await?;
    assert_eq!(all_metadata.len(), 4);
    let metadata_skip_first = session
        .advanced()
        .revisions()
        .get_metadata_for("users/1")
        .start(1)
        .await?;
    assert_eq!(metadata_skip_first.len(), 3);
    let metadata_skip_first_take_two = session
        .advanced()
        .revisions()
        .get_metadata_for("users/1")
        .start(1)
        .page_size(2)
        .await?;
    assert_eq!(metadata_skip_first_take_two.len(), 2);

    let user = session
        .advanced()
        .revisions()
        .get::<Person>(&change_vector_of(&metadata_skip_first[0]))
        .await?
        .expect("the revision exists");
    assert_eq!(user.read().name.as_deref(), Some("user3"));
    Ok(())
}

/// Revisions are tracked with "ignore changes": changing one saves nothing, and its
/// metadata can be read through the session.
// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn revisions_are_tracked_but_never_saved() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 10).await?;
    store_and_rename(&store, "users/1", "Fitzchak", 1).await?;
    let mut session = store.open_session()?;
    let revisions = session
        .advanced()
        .revisions()
        .get_for::<Person>("users/1")
        .await?;
    assert_eq!(revisions.len(), 2);
    let flags = session
        .advanced()
        .metadata_for(&revisions[1])?
        .get_string("@flags")
        .map(str::to_owned)
        .unwrap_or_default();
    assert!(flags.contains("Revision"), "{flags}");
    revisions[1].write().name = Some("changed".to_owned());
    // As in C#, `has_changes` still sees the edit (HasChanges doesn't look at IgnoreChanges),
    // but `save_changes` sends nothing.
    assert!(session.advanced().has_changes());
    let requests = session.advanced().number_of_requests();
    session.save_changes().await?;
    assert_eq!(session.advanced().number_of_requests(), requests);
    // The revision doesn't replace the document in the session.
    let user = session.load::<Person>("users/1").await?.expect("exists");
    assert_eq!(user.read().name.as_deref(), Some("Fitzchak0"));
    assert!(!user.ptr_eq(&revisions[0]));
    Ok(())
}

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_revisions_by_change_vectors() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 100).await?;
    store_and_rename(&store, "users/1", "Fitzchak", 10).await?;
    let mut session = store.open_session()?;
    let metadata = session
        .advanced()
        .revisions()
        .get_metadata_for("users/1")
        .await?;
    assert_eq!(metadata.len(), 11);
    let mut change_vectors: Vec<String> = metadata.iter().map(change_vector_of).collect();
    change_vectors.push("NotExistsChangeVector".to_owned());
    let revisions = session
        .advanced()
        .revisions()
        .get_many::<Person, _, _>(change_vectors.clone())
        .await?;
    assert_eq!(revisions.len(), 12);
    assert!(revisions["NotExistsChangeVector"].is_none());
    for change_vector in &change_vectors[..11] {
        let one = session
            .advanced()
            .revisions()
            .get::<Person>(change_vector)
            .await?
            .expect("exists");
        let many = revisions[change_vector].as_ref().expect("exists");
        assert_eq!(one.read().name, many.read().name);
    }
    assert!(
        session
            .advanced()
            .revisions()
            .get::<Person>("NotExistsChangeVector")
            .await?
            .is_none()
    );
    Ok(())
}

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_revisions_by_change_vectors_non_exist() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 5).await?;
    store_and_rename(&store, "users/1", "Jane", 10).await?;
    let mut session = store.open_session()?;
    let revisions = session
        .advanced()
        .revisions()
        .get_many::<Person, _, _>(["AB:1", "AB:2", "AB:3"])
        .await?;
    assert_eq!(revisions.len(), 3);
    assert!(revisions.values().all(Option::is_none));
    assert!(
        session
            .advanced()
            .revisions()
            .get::<Person>("AB:1")
            .await?
            .is_none()
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_non_existing_revisions_by_change_vector_lazily() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let lazy = session
        .advanced()
        .revisions()
        .lazily()
        .get::<Person>("dummy");
    let user = lazy.value(&mut session).await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert!(user.is_none());
    Ok(())
}

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_revisions_by_change_vectors_lazily() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 123).await?;
    store_and_rename(&store, "users/1", "Omer", 10).await?;
    let mut session = store.open_session()?;
    let metadata = session
        .advanced()
        .revisions()
        .get_metadata_for("users/1")
        .await?;
    assert_eq!(metadata.len(), 11);
    let change_vectors: Vec<String> = metadata.iter().map(change_vector_of).collect();
    let lazy = session
        .advanced()
        .revisions()
        .lazily()
        .get_many::<Person, _, _>(change_vectors.clone());
    let _lazy2 = session
        .advanced()
        .revisions()
        .lazily()
        .get_many::<Person, _, _>(change_vectors.clone());
    let lazy_result = lazy.value(&mut session).await?;
    let revisions = session
        .advanced()
        .revisions()
        .get_many::<Person, _, _>(change_vectors)
        .await?;
    assert_eq!(session.advanced().number_of_requests(), 3);
    assert_eq!(lazy_result.len(), revisions.len());
    assert!(lazy_result.values().all(Option::is_some));
    Ok(())
}

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_for_lazily() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 123).await?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Rhinos"), "users/2")?;
        session.save_changes().await?;
    }
    store_and_rename(&store, "users/1", "Omer", 10).await?;
    let mut session = store.open_session()?;
    let revisions = session
        .advanced()
        .revisions()
        .get_for::<Person>("users/1")
        .await?;
    let lazy = session
        .advanced()
        .revisions()
        .lazily()
        .get_for::<Person>("users/1");
    let _other = session
        .advanced()
        .revisions()
        .lazily()
        .get_for::<Person>("users/2");
    let lazy_revisions = lazy.value(&mut session).await?;
    let summary = |revisions: &[Doc<Person>]| -> Vec<(Option<String>, Option<String>)> {
        revisions
            .iter()
            .map(|revision| (revision.id(), revision.read().name.clone()))
            .collect()
    };
    assert_eq!(summary(&revisions), summary(&lazy_revisions));
    assert_eq!(revisions.len(), 11);
    assert_eq!(session.advanced().number_of_requests(), 2);
    Ok(())
}

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_revisions_by_id_and_time_lazily() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 123).await?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Rhinos"), "users/2")?;
        session.save_changes().await?;
    }
    store_and_rename(&store, "users/1", "Omer", 10).await?;
    let now = last_modified(&store, "users/1").await? + chrono::Duration::milliseconds(1);
    let mut session = store.open_session()?;
    let revision = session
        .advanced()
        .revisions()
        .get_before::<Person>("users/1", now)
        .await?
        .expect("a revision before now");
    let lazy = session
        .advanced()
        .revisions()
        .lazily()
        .get_before::<Person>("users/1", now);
    let _other = session
        .advanced()
        .revisions()
        .lazily()
        .get_before::<Person>("users/2", now);
    let lazy_revision = lazy
        .value(&mut session)
        .await?
        .expect("a revision before now");
    assert_eq!(revision.id(), lazy_revision.id());
    assert_eq!(revision.read().name, lazy_revision.read().name);
    assert_eq!(session.advanced().number_of_requests(), 2);
    Ok(())
}

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_metadata_for_lazily() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 123).await?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("Rhinos"), "users/2")?;
        session.save_changes().await?;
    }
    store_and_rename(&store, "users/1", "Omer", 10).await?;
    let mut session = store.open_session()?;
    let metadata = session
        .advanced()
        .revisions()
        .get_metadata_for("users/1")
        .await?;
    let lazy = session
        .advanced()
        .revisions()
        .lazily()
        .get_metadata_for("users/1");
    let _other = session
        .advanced()
        .revisions()
        .lazily()
        .get_metadata_for("users/2");
    let lazy_metadata = lazy.value(&mut session).await?;
    let ids = |metadata: &[serde_json::Map<String, serde_json::Value>]| -> Vec<String> {
        metadata
            .iter()
            .map(|m| m["@id"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    assert_eq!(ids(&metadata), ids(&lazy_metadata));
    assert_eq!(lazy_metadata.len(), 11);
    assert_eq!(session.advanced().number_of_requests(), 2);
    Ok(())
}

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_revisions_by_change_vector_lazily() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 123).await?;
    store_and_rename(&store, "users/1", "Omer", 10).await?;
    let change_vector = {
        let mut session = store.open_session()?;
        let metadata = session
            .advanced()
            .revisions()
            .get_metadata_for("users/1")
            .await?;
        change_vector_of(&metadata[3])
    };
    {
        let mut session = store.open_session()?;
        let revision = session
            .advanced()
            .revisions()
            .get::<Person>(&change_vector)
            .await?
            .expect("exists");
        let lazy = session
            .advanced()
            .revisions()
            .lazily()
            .get::<Person>(&change_vector);
        let lazy_revision = lazy.value(&mut session).await?.expect("exists");
        assert_eq!(session.advanced().number_of_requests(), 2);
        assert_eq!(revision.id(), lazy_revision.id());
        assert_eq!(revision.read().name, lazy_revision.read().name);
        assert_eq!(revision.read().name.as_deref(), Some("Omer6"));
    }
    Ok(())
}

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_revisions_count_for() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 100).await?;
    let id = {
        let mut session = store.open_session()?;
        let company = session
            .store(Company {
                name: "Company Name".to_owned(),
                employees: 0,
            })
            .await?;
        session.save_changes().await?;
        company.id().expect("an id")
    };
    for name in ["Israel", "Hibernating Rhinos"] {
        let mut session = store.open_session()?;
        let company = session.load::<Company>(&id).await?.expect("exists");
        company.write().name = name.to_owned();
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    assert_eq!(session.advanced().revisions().get_count_for(&id).await?, 3);
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(
        session
            .advanced()
            .revisions()
            .get_count_for("companies/none")
            .await?,
        0
    );
    Ok(())
}

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_null_for_not_exists_document() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 10).await?;
    let mut session = store.open_session()?;
    assert!(
        session
            .advanced()
            .revisions()
            .get_for::<Person>("users/1")
            .await?
            .is_empty()
    );
    assert!(
        session
            .advanced()
            .revisions()
            .get_metadata_for("users/1")
            .await?
            .is_empty()
    );
    Ok(())
}

// --- ForceRevisionCreation.ts -----------------------------------------------------------------

async fn store_company(store: &DocumentStore, name: &str) -> ravendb_client::Result<String> {
    let mut session = store.open_session()?;
    let company = session
        .store(Company {
            name: name.to_owned(),
            employees: 0,
        })
        .await?;
    session.save_changes().await?;
    Ok(company.id().expect("an id"))
}

async fn revision_count(session: &mut DocumentSession, id: &str) -> ravendb_client::Result<usize> {
    Ok(session
        .advanced()
        .revisions()
        .get_for::<Company>(id)
        .await?
        .len())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn force_revision_creation_for_untracked_entities_by_id() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let first = store_company(&store, "HR1").await?;
    let second = store_company(&store, "HR2").await?;
    let mut session = store.open_session()?;
    session
        .advanced()
        .revisions()
        .force_revision_creation_for_id(&first, ForceRevisionStrategy::Before)?;
    session
        .advanced()
        .revisions()
        .force_revision_creation_for_id(&second, ForceRevisionStrategy::Before)?;
    session.save_changes().await?;
    assert_eq!(revision_count(&mut session, &first).await?, 1);
    assert_eq!(revision_count(&mut session, &second).await?, 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn cannot_force_revision_creation_for_untracked_entity_by_entity() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let id = store_company(&store, "HR").await?;
    let mut session = store.open_session()?;
    let company = session.load::<Company>(&id).await?.expect("exists");
    session.advanced().evict(&company);
    let error = session
        .advanced()
        .revisions()
        .force_revision_creation_for(&company, ForceRevisionStrategy::Before)
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
    assert!(
        error.to_string().contains(
            "Cannot create a revision for the requested entity because it is Not tracked by the session"
        ),
        "{error}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn force_revision_creation_for_new_document_by_entity() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let company = session
        .store(Company {
            name: "HR".to_owned(),
            employees: 0,
        })
        .await?;
    session.save_changes().await?;
    let id = company.id().expect("an id");
    session
        .advanced()
        .revisions()
        .force_revision_creation_for(&company, ForceRevisionStrategy::Before)?;
    assert_eq!(revision_count(&mut session, &id).await?, 0);
    session.save_changes().await?;
    assert_eq!(revision_count(&mut session, &id).await?, 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn cannot_force_revision_creation_for_new_document_before_saving_to_server() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let company = session
        .store(Company {
            name: "HR".to_owned(),
            employees: 0,
        })
        .await?;
    session
        .advanced()
        .revisions()
        .force_revision_creation_for(&company, ForceRevisionStrategy::Before)?;
    let error = session.save_changes().await.unwrap_err();
    assert!(
        error.to_string().contains(
            "Can't force revision creation - the document was not saved on the server yet"
        ),
        "{error}"
    );
    let id = company.id().expect("an id");
    assert_eq!(revision_count(&mut session, &id).await?, 0);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn force_revision_creation_for_tracked_entity_with_no_changes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let id = store_company(&store, "HR").await?;
    let mut session = store.open_session()?;
    let company = session.load::<Company>(&id).await?.expect("exists");
    session
        .advanced()
        .revisions()
        .force_revision_creation_for(&company, ForceRevisionStrategy::Before)?;
    session.save_changes().await?;
    assert_eq!(revision_count(&mut session, &id).await?, 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn force_revision_creation_for_tracked_entity_with_changes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    for by_id in [false, true] {
        let id = store_company(&store, "HR").await?;
        let mut session = store.open_session()?;
        let company = session.load::<Company>(&id).await?.expect("exists");
        company.write().name = "HR V2".to_owned();
        if by_id {
            session
                .advanced()
                .revisions()
                .force_revision_creation_for_id(&id, ForceRevisionStrategy::Before)?;
        } else {
            session
                .advanced()
                .revisions()
                .force_revision_creation_for(&company, ForceRevisionStrategy::Before)?;
        }
        session.save_changes().await?;
        let revisions = session
            .advanced()
            .revisions()
            .get_for::<Company>(&id)
            .await?;
        assert_eq!(revisions.len(), 1);
        // The revision holds the document before the changes ("Before").
        assert_eq!(revisions[0].read().name, "HR");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn force_revision_creation_multiple_requests() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let id = store_company(&store, "HR").await?;
    let mut session = store.open_session()?;
    session
        .advanced()
        .revisions()
        .force_revision_creation_for_id(&id, ForceRevisionStrategy::Before)?;
    let company = session.load::<Company>(&id).await?.expect("exists");
    company.write().name = "HR V2".to_owned();
    // The same request again (same strategy) is ignored.
    session
        .advanced()
        .revisions()
        .force_revision_creation_for(&company, ForceRevisionStrategy::Before)?;
    let error = session
        .advanced()
        .revisions()
        .force_revision_creation_for_id(&id, ForceRevisionStrategy::None)
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
    assert!(
        error
            .to_string()
            .contains("A request for creating a revision was already made for document"),
        "{error}"
    );
    session.save_changes().await?;
    let revisions = session
        .advanced()
        .revisions()
        .get_for::<Company>(&id)
        .await?;
    assert_eq!(revisions.len(), 1);
    assert_eq!(revisions[0].read().name, "HR");

    let error = session
        .advanced()
        .revisions()
        .force_revision_creation_for_id("", ForceRevisionStrategy::Before)
        .unwrap_err();
    assert!(
        error.to_string().contains("Id cannot be null or empty."),
        "{error}"
    );
    Ok(())
}

// --- CanQueryAndIncludeRevisions.ts -----------------------------------------------------------

/// Stores users/rhino, then saves it twice more, recording the change vector of each revision
/// in `ChangeVectors` (and the first in `ChangeVector`). Returns the change vectors.
async fn store_rhino_with_change_vectors(
    store: &DocumentStore,
) -> ravendb_client::Result<Vec<String>> {
    let id = "users/rhino";
    let mut session = store.open_session()?;
    let user = session.store_with_id(
        Versioned {
            name: "Omer".to_owned(),
            ..Versioned::default()
        },
        id,
    )?;
    session.save_changes().await?;
    let mut change_vectors = Vec::new();
    for i in 0..3 {
        let metadata = session.advanced().revisions().get_metadata_for(id).await?;
        change_vectors.push(change_vector_of(&metadata[0]));
        user.modify(|user| {
            user.name = format!("Omer{i}");
            user.change_vector = change_vectors.first().cloned();
            user.change_vectors = change_vectors.clone();
        });
        session.save_changes().await?;
    }
    Ok(change_vectors)
}

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn load_include_revision_by_change_vector() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 5).await?;
    let change_vectors = store_rhino_with_change_vectors(&store).await?;
    let mut session = store.open_session()?;
    let user = session
        .load::<Versioned>("users/rhino")
        .include_revisions("ChangeVector")
        .await?;
    assert!(user.is_some());
    let revision = session
        .advanced()
        .revisions()
        .get::<Versioned>(&change_vectors[0])
        .await?
        .expect("included");
    assert_eq!(revision.read().name, "Omer");
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn load_include_revisions_by_change_vectors() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 5).await?;
    let change_vectors = store_rhino_with_change_vectors(&store).await?;
    let mut session = store.open_session()?;
    session
        .load::<Versioned>("users/rhino")
        .include_revisions("ChangeVectors")
        .include_revisions("ChangeVector")
        .await?;
    for change_vector in &change_vectors {
        assert!(
            session
                .advanced()
                .revisions()
                .get::<Versioned>(change_vector)
                .await?
                .is_some()
        );
    }
    let revisions = session
        .advanced()
        .revisions()
        .get_many::<Versioned, _, _>(change_vectors.clone())
        .await?;
    assert_eq!(revisions.len(), 3);
    assert!(revisions.values().all(Option::is_some));
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

// Needs a license: an unlicensed server allows at most 2 minimum revisions to keep per collection.
#[cfg(feature = "licensed-tests")]
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn load_include_revision_by_date_time() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    setup_revisions(&store, 5).await?;
    let change_vectors = store_rhino_with_change_vectors(&store).await?;
    let before = last_modified(&store, "users/rhino").await? + chrono::Duration::milliseconds(1);
    let mut session = store.open_session()?;
    let user = session
        .load::<Versioned>("users/rhino")
        .include_revisions_before(before)
        .include_revisions("ChangeVector")
        .include_revisions("ChangeVectors")
        .await?;
    assert!(user.is_some());
    let revision = session
        .advanced()
        .revisions()
        .get_before::<Versioned>("users/rhino", before)
        .await?
        .expect("included");
    assert!(revision.read().name.starts_with("Omer"));
    assert!(
        session
            .advanced()
            .revisions()
            .get::<Versioned>(&change_vectors[0])
            .await?
            .is_some()
    );
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}
