//! Cluster-wide sessions: compare-exchange values and atomic guards. Ported from the Node.js
//! client's test/Ported/Cluster/ClusterTransactionTest.ts, test/Ported/Issues/RavenDB_12132.ts,
//! RavenDB_14005.ts, RavenDB_14006.ts, RavenDB_14989.ts, RavenDB_15143.ts, RavenDB_16614.ts,
//! RavenDB_17128.ts, test/Ported/UniqueValuesTest.ts and test/Issues/RDBC-942.ts, the Java
//! client's RavenDB_19559Test.java and the Python client's
//! test_compare_exchange_session_api.py (MIT).
//!
//! The dynamic query test of RavenDB_14006.ts is in tests/queries/includes.rs. Not ported: its
//! static-index and JavaScript-projection query variants, and RavenDB_13456.ts (needs client
//! configuration of the identity parts separator; the cluster-wide part is the server's id
//! check).

use super::common::*;
use ravendb_client::documents::commands::batches::PutAttachmentCommandData;
use ravendb_client::documents::operations::GetDetailedStatisticsOperation;
use ravendb_client::documents::operations::compare_exchange::{
    GetCompareExchangeValueOperation, PutCompareExchangeValueOperation,
};
use ravendb_client::documents::session::{CompareExchangeSessionValue, TransactionMode};
use ravendb_client::exceptions::ViolationOnType;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

fn cluster_wide() -> SessionOptions {
    SessionOptions::new().transaction_mode(TransactionMode::ClusterWide)
}

fn cluster_wide_without_atomic_writes() -> SessionOptions {
    cluster_wide().disable_atomic_document_writes_in_cluster_wide_transaction(true)
}

/// The Node.js tests' `Company` with an external id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Firm {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    external_id: String,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Employee {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    notes: Vec<String>,
}

fn city(city: &str) -> Address {
    Address {
        city: city.into(),
        ..Address::default()
    }
}

fn city_of(value: &CompareExchangeSessionValue<Address>) -> Option<String> {
    value.with(|address| address.as_ref().map(|a| a.city.clone()))
}

fn name_of(value: &CompareExchangeSessionValue<Person>) -> Option<String> {
    value.with(|person| person.as_ref().and_then(|p| p.name.clone()))
}

fn requests(session: &mut DocumentSession) -> i32 {
    session.advanced().number_of_requests()
}

// --- ClusterTransactionTest.ts ----------------------------------------------------------------

// canCreateClusterTransactionRequest (and RavenDB_12132.ts canCreateClusterTransactionRequest1)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_cluster_transaction_request() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session_with(cluster_wide_without_atomic_writes())?;
    session
        .advanced()
        .cluster_transaction()
        .create_compare_exchange_value(
            "usernames/ayende",
            Person::with_id("this/is/my/id", "Karmel"),
        )?;
    session.store_with_id(Person::named("Indych"), "foo/bar")?;
    session.save_changes().await?;

    let user = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Person>("usernames/ayende")
        .await?
        .expect("stored");
    assert_eq!(name_of(&user).as_deref(), Some("Karmel"));
    assert_eq!(
        user.with(|p| p.as_ref().and_then(|p| p.id.clone()))
            .as_deref(),
        Some("this/is/my/id")
    );
    let loaded = session.load::<Person>("foo/bar").await?.expect("stored");
    assert_eq!(loaded.read().name.as_deref(), Some("Indych"));

    let mut session = store.open_session_with(cluster_wide())?;
    let user = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Person>("usernames/ayende")
        .await?
        .expect("stored");
    assert_eq!(name_of(&user).as_deref(), Some("Karmel"));
    Ok(())
}

// canDeleteCompareExchangeValue
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_delete_compare_exchange_value() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide_without_atomic_writes())?;
        let mut cluster = session.advanced().cluster_transaction();
        cluster.create_compare_exchange_value("usernames/ayende", Person::named("Karmel"))?;
        cluster.create_compare_exchange_value("usernames/marcin", Person::named("Indych"))?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session_with(cluster_wide_without_atomic_writes())?;
        let mut cluster = session.advanced().cluster_transaction();
        let ayende = cluster
            .get_compare_exchange_value::<Person>("usernames/ayende")
            .await?
            .expect("stored");
        cluster.delete_tracked_compare_exchange_value(&ayende)?;
        let marcin = cluster
            .get_compare_exchange_value::<Person>("usernames/marcin")
            .await?
            .expect("stored");
        cluster.delete_compare_exchange_value("usernames/marcin", marcin.index())?;
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(cluster_wide_without_atomic_writes())?;
    let mut cluster = session.advanced().cluster_transaction();
    assert!(
        cluster
            .get_compare_exchange_value::<Person>("usernames/ayende")
            .await?
            .is_none()
    );
    assert!(
        cluster
            .get_compare_exchange_value::<Person>("usernames/marcin")
            .await?
            .is_none()
    );
    Ok(())
}

// testSessionSequance
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_sequence() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session_with(cluster_wide_without_atomic_writes())?;
    let user1 = session.store_with_id(Person::named("Karmel"), "users/1")?;
    session
        .advanced()
        .cluster_transaction()
        .create_compare_exchange_value("usernames/ayende", user1.get())?;
    session.save_changes().await?;

    let value = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Person>("usernames/ayende")
        .await?
        .expect("tracked");
    value.set(Some(Person::named("Indych")));
    session.store_with_id(Person::named("Indych"), "users/2")?;
    user1.modify(|u| u.age = 10);
    session.save_changes().await?;

    let mut session = store.open_session_with(cluster_wide())?;
    let value = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Person>("usernames/ayende")
        .await?
        .expect("stored");
    assert_eq!(name_of(&value).as_deref(), Some("Indych"));
    assert_eq!(
        session
            .load::<Person>("users/1")
            .await?
            .expect("stored")
            .read()
            .age,
        10
    );
    Ok(())
}

// throwOnUnsupportedOperations
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn throws_on_unsupported_operations() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session_with(cluster_wide_without_atomic_writes())?;
    session.advanced().defer(PutAttachmentCommandData::new(
        "asd",
        "test",
        vec![1_u8, 2, 3],
        None,
        None,
    )?);
    let error = session.save_changes().await.unwrap_err();
    // C# throws NotSupportedException here (Node throws InvalidOperationException).
    assert!(matches!(error, Error::NotSupported { .. }), "{error}");
    assert!(
        error
            .to_string()
            .contains("The command 'AttachmentPUT' is not supported in a cluster session."),
        "{error}"
    );
    Ok(())
}

// throwOnInvalidTransactionMode
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn throws_on_invalid_transaction_mode() -> TestResult {
    const NOT_CLUSTER_WIDE: &str = "This function is part of cluster transaction session, in order to use it you have to open the Session with 'ClusterWide' option.";
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        let mut cluster = session.advanced().cluster_transaction();
        let error = cluster
            .create_compare_exchange_value("usernames/ayende", Person::named("Karmel"))
            .unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
        assert_eq!(error.to_string(), NOT_CLUSTER_WIDE);
        let error = cluster
            .delete_compare_exchange_value("usernames/ayende", 0)
            .unwrap_err();
        assert_eq!(error.to_string(), NOT_CLUSTER_WIDE);
        let error = cluster
            .get_compare_exchange_value::<Person>("usernames/ayende")
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), NOT_CLUSTER_WIDE);
        let lazy = cluster
            .lazily()
            .get_compare_exchange_value::<Person>("usernames/ayende");
        let error = lazy.value(&mut session).await.unwrap_err();
        assert_eq!(error.to_string(), NOT_CLUSTER_WIDE);
        assert_eq!(requests(&mut session), 0);
    }

    let mut session = store.open_session_with(cluster_wide_without_atomic_writes())?;
    session
        .advanced()
        .cluster_transaction()
        .create_compare_exchange_value("usernames/ayende", Person::named("Karmel"))?;
    session
        .advanced()
        .set_transaction_mode(TransactionMode::SingleNode);
    let error = session.save_changes().await.unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
    assert_eq!(
        error.to_string(),
        "Performing cluster transaction operations require the 'TransactionMode' to be set to 'ClusterWide'."
    );

    session
        .advanced()
        .set_transaction_mode(TransactionMode::ClusterWide);
    session.save_changes().await?;
    let user = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Person>("usernames/ayende")
        .await?
        .expect("stored");
    assert_eq!(name_of(&user).as_deref(), Some("Karmel"));
    Ok(())
}

// blockWorkingWithAtomicGuardBySession
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn blocks_working_with_atomic_guards_through_the_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide())?;
        session.store_with_id(Person::named("Grisha"), "users/1")?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let error = session
            .advanced()
            .cluster_transaction()
            .get_compare_exchange_value::<String>("rvn-atomic/users/1")
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains(
                "'rvn-atomic/users/1' is an atomic guard and you cannot load it via the session"
            ),
            "{error}"
        );
    }
    let mut session = store.open_session_with(cluster_wide())?;
    session
        .advanced()
        .cluster_transaction()
        .create_compare_exchange_value("rvn-atomic/users/2", "foo".to_owned())?;
    let error = session.save_changes().await.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("You cannot manipulate the atomic guard 'rvn-atomic/users/2' via the cluster-wide session"),
        "{error}"
    );
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct AtomicGuard {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    locked: bool,
}

// canModifyingAtomicGuardViaOperations
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_modify_atomic_guards_with_operations() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide())?;
        session.store_with_id(Person::named("Grisha"), "users/1")?;
        session.save_changes().await?;
    }
    let key = "rvn-atomic/users/1";
    let guard = store
        .operations()
        .send(GetCompareExchangeValueOperation::<AtomicGuard>::new(key)?)
        .await?
        .expect("cluster-wide stores create an atomic guard");
    let mut value = guard.value.unwrap_or_default();
    value.locked = true;
    store
        .operations()
        .send(PutCompareExchangeValueOperation::new(
            key,
            value,
            guard.index,
        ))
        .await?;
    let guard = store
        .operations()
        .send(GetCompareExchangeValueOperation::<AtomicGuard>::new(key)?)
        .await?
        .expect("exists");
    assert!(guard.value.expect("a value").locked);
    Ok(())
}

// cluster wide transaction when loading deleted doc should not including missing atomic gard
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn loading_a_deleted_document_tracks_no_compare_exchange_value() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let id = {
        let mut session = store.open_session_with(cluster_wide())?;
        let user = session.store(Person::named("Test")).await?;
        session.save_changes().await?;
        session.delete(&user)?;
        session.save_changes().await?;
        user.id().expect("an id")
    };
    let mut session = store.open_session_with(cluster_wide())?;
    assert!(session.load::<Person>(&id).await?.is_none());
    assert_eq!(
        session
            .advanced()
            .cluster_transaction()
            .number_of_tracked_compare_exchange_values(),
        0
    );
    Ok(())
}

// --- Atomic guards and DisableAtomicDocumentWritesInClusterWideTransaction ---------------------

/// Whether the document has an atomic guard.
async fn has_atomic_guard(store: &DocumentStore, id: &str) -> ravendb_client::Result<bool> {
    Ok(store
        .operations()
        .send(GetCompareExchangeValueOperation::<Value>::new(format!(
            "rvn-atomic/{id}"
        ))?)
        .await?
        .is_some())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn atomic_guards_follow_the_session_option() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session_with(cluster_wide())?;
    session.store_with_id(Person::named("Guarded"), "users/guarded")?;
    session.save_changes().await?;
    let mut session = store.open_session_with(cluster_wide_without_atomic_writes())?;
    session.store_with_id(Person::named("Unguarded"), "users/unguarded")?;
    session.save_changes().await?;

    assert!(has_atomic_guard(&store, "users/guarded").await?);
    assert!(!has_atomic_guard(&store, "users/unguarded").await?);
    Ok(())
}

/// Two cluster-wide sessions change the same documents: the second save fails on the atomic
/// guards unless atomic document writes are disabled.
async fn concurrent_modification(options: SessionOptions) -> ravendb_client::Result<()> {
    let db = database().await.expect("a database");
    let store = db.store().expect("a store");
    {
        let mut session = store.open_session_with(options.clone())?;
        session.store_with_id(Person::named("arava"), "users/arava")?;
        session.store_with_id(Person::named("phoebe"), "users/phoebe")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(options.clone())?;
    let arava = session
        .load::<Person>("users/arava")
        .await?
        .expect("stored");
    session.delete(&arava)?;
    let phoebe = session
        .load::<Person>("users/phoebe")
        .await?
        .expect("stored");
    phoebe.modify(|p| p.name = Some("Phoebe Eini".into()));
    {
        let mut conflicted = store.open_session_with(options)?;
        let arava = conflicted
            .load::<Person>("users/arava")
            .await?
            .expect("stored");
        arava.modify(|p| p.name = Some("Arava!".into()));
        conflicted.save_changes().await?;
    }
    session.save_changes().await
}

// RavenDB_16614.ts: modificationInAnotherTransactionWillFailWithDelete
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn modification_in_another_transaction_fails_with_delete() -> TestResult {
    let error = concurrent_modification(cluster_wide()).await.unwrap_err();
    assert!(
        matches!(error, Error::ClusterTransactionConcurrency { .. }),
        "{error}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn disabled_atomic_writes_skip_the_concurrency_check() -> TestResult {
    concurrent_modification(cluster_wide_without_atomic_writes()).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn new_documents_reuse_the_atomic_guard_of_a_missing_document() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide())?;
        session.store_with_id(Person::named("First"), "users/1")?;
        session.save_changes().await?;
    }
    {
        // Deleted outside a cluster transaction: the atomic guard stays.
        let mut session = store.open_session()?;
        session.delete_by_id("users/1")?;
        session.save_changes().await?;
    }
    assert!(has_atomic_guard(&store, "users/1").await?);

    let mut session = store.open_session_with(cluster_wide())?;
    assert!(session.load::<Person>("users/1").await?.is_none());
    session.store_with_id(Person::named("Second"), "users/1")?;
    session.save_changes().await?;

    let mut session = store.open_session()?;
    let user = session.load::<Person>("users/1").await?.expect("stored");
    assert_eq!(user.read().name.as_deref(), Some("Second"));
    Ok(())
}

// RavenDB_17128.ts: concurrency exception should include conflicts info for cluster wide
// compare exchange / documents
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn concurrency_errors_list_the_violations() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let mut cluster = session.advanced().cluster_transaction();
        cluster.create_compare_exchange_value("usernames/ravendb", json!({}))?;
        cluster.create_compare_exchange_value("emails/info@ravendb.net", json!({}))?;
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(cluster_wide())?;
    let mut cluster = session.advanced().cluster_transaction();
    cluster.create_compare_exchange_value("usernames/ravendb", json!({}))?;
    cluster.create_compare_exchange_value("emails/info@ravendb.net", json!({}))?;
    let Error::ClusterTransactionConcurrency {
        concurrency_violations,
        ..
    } = session.save_changes().await.unwrap_err()
    else {
        panic!("expected a cluster transaction concurrency error");
    };
    assert_eq!(concurrency_violations.len(), 2);
    assert_eq!(
        concurrency_violations[0].violation_type,
        ViolationOnType::CompareExchange
    );
    assert_eq!(
        concurrency_violations[0].id.as_deref(),
        Some("usernames/ravendb")
    );
    assert_eq!(concurrency_violations[0].expected, 0);
    assert!(concurrency_violations[0].actual > 0);
    assert_eq!(
        concurrency_violations[1].id.as_deref(),
        Some("emails/info@ravendb.net")
    );

    {
        let mut session = store.open_session_with(cluster_wide())?;
        session.store_with_id(Person::named("1"), "objects/1")?;
        session.store_with_id(Person::named("2"), "objects/2")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(cluster_wide())?;
    let mut session2 = store.open_session_with(cluster_wide())?;
    let o1 = session.load::<Person>("objects/1").await?.expect("stored");
    let o2 = session.load::<Person>("objects/2").await?.expect("stored");
    let o12 = session2.load::<Person>("objects/1").await?.expect("stored");
    let o22 = session2.load::<Person>("objects/2").await?.expect("stored");
    o12.modify(|o| o.count = 12);
    o22.modify(|o| o.count = 22);
    session2.save_changes().await?;
    o1.modify(|o| o.count = 13);
    o2.modify(|o| o.count = 23);
    let Error::ClusterTransactionConcurrency {
        concurrency_violations,
        ..
    } = session.save_changes().await.unwrap_err()
    else {
        panic!("expected a cluster transaction concurrency error");
    };
    assert_eq!(concurrency_violations.len(), 2);
    assert_eq!(
        concurrency_violations[0].violation_type,
        ViolationOnType::Document
    );
    assert_eq!(
        concurrency_violations[0].id.as_deref(),
        Some("rvn-atomic/objects/1")
    );
    assert!(concurrency_violations[0].expected > 0);
    assert!(concurrency_violations[0].actual > 0);
    Ok(())
}

// --- RavenDB_14006.ts -------------------------------------------------------------------------

// compareExchangeValueTrackingInSession
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn compare_exchange_values_are_tracked_in_the_session() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide())?;
        session.store_with_id(
            Firm {
                external_id: "companies/cf".into(),
                name: "CF".into(),
                ..Firm::default()
            },
            "companies/1",
        )?;
        let requests_before = requests(&mut session);
        let created = session
            .advanced()
            .cluster_transaction()
            .create_compare_exchange_value("companies/cf", city("Torun"))?;
        assert_eq!(requests(&mut session), requests_before);

        let value1 = session
            .advanced()
            .cluster_transaction()
            .get_compare_exchange_value::<Address>("companies/cf")
            .await?
            .expect("created");
        assert_eq!(requests(&mut session), requests_before);
        assert!(value1.ptr_eq(&created));
        assert_eq!(value1.get(), Some(city("Torun")));
        assert_eq!(value1.key(), "companies/cf");
        assert_eq!(value1.index(), 0);

        session.save_changes().await?;
        assert_eq!(requests(&mut session), requests_before + 1);
        assert_eq!(value1.get(), Some(city("Torun")));
        assert!(value1.index() > 0);

        let value2 = session
            .advanced()
            .cluster_transaction()
            .get_compare_exchange_value::<Address>("companies/cf")
            .await?
            .expect("saved");
        assert_eq!(requests(&mut session), requests_before + 1);
        assert!(value2.ptr_eq(&value1));

        session.save_changes().await?;
        assert_eq!(
            requests(&mut session),
            requests_before + 1,
            "nothing changed"
        );

        session.advanced().clear();
        let value3 = session
            .advanced()
            .cluster_transaction()
            .get_compare_exchange_value::<Address>("companies/cf")
            .await?
            .expect("saved");
        assert!(!value3.ptr_eq(&value2));
    }
    {
        let mut session = store.open_session_with(cluster_wide())?;
        session
            .advanced()
            .cluster_transaction()
            .create_compare_exchange_value("companies/hr", city("Hadera"))?;
        session.save_changes().await?;
    }

    let mut session = store.open_session_with(cluster_wide())?;
    let requests_before = requests(&mut session);
    let mut cluster = session.advanced().cluster_transaction();
    let value1 = cluster
        .get_compare_exchange_value::<Address>("companies/cf")
        .await?
        .expect("saved");
    let value2 = cluster
        .get_compare_exchange_value::<Address>("companies/hr")
        .await?
        .expect("saved");
    assert_eq!(requests(&mut session), requests_before + 2);

    let mut cluster = session.advanced().cluster_transaction();
    let values = cluster
        .get_compare_exchange_values::<Address, _, _>(["companies/cf", "companies/hr"])
        .await?;
    assert_eq!(requests(&mut session), requests_before + 2);
    assert_eq!(values.len(), 2);
    assert!(values[value1.key()].as_ref().unwrap().ptr_eq(&value1));
    assert!(values[value2.key()].as_ref().unwrap().ptr_eq(&value2));

    let mut cluster = session.advanced().cluster_transaction();
    let values = cluster
        .get_compare_exchange_values::<Address, _, _>([
            "companies/cf",
            "companies/hr",
            "companies/hx",
        ])
        .await?;
    assert_eq!(requests(&mut session), requests_before + 3);
    assert_eq!(values.len(), 3);
    assert!(values["companies/cf"].as_ref().unwrap().ptr_eq(&value1));
    assert!(values["companies/hr"].as_ref().unwrap().ptr_eq(&value2));
    assert!(values["companies/hx"].is_none());

    let value3 = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Address>("companies/hx")
        .await?;
    assert_eq!(
        requests(&mut session),
        requests_before + 3,
        "known to be missing"
    );
    assert!(value3.is_none());

    session.save_changes().await?;
    assert_eq!(requests(&mut session), requests_before + 3);

    session
        .advanced()
        .cluster_transaction()
        .create_compare_exchange_value("companies/hx", city("Bydgoszcz"))?;
    session.save_changes().await?;
    assert_eq!(requests(&mut session), requests_before + 4);
    Ok(())
}

// compareExchangeValueTrackingInSession_NoTracking
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn no_tracking_sessions_read_compare_exchange_values_each_time() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide())?;
        session
            .advanced()
            .cluster_transaction()
            .create_compare_exchange_value("companies/cf", city("Torun"))?;
        session.save_changes().await?;
    }
    let no_tracking = || cluster_wide().no_tracking(true);
    {
        let mut session = store.open_session_with(no_tracking())?;
        let requests_before = requests(&mut session);
        let mut cluster = session.advanced().cluster_transaction();
        let value1 = cluster
            .get_compare_exchange_value::<Address>("companies/cf")
            .await?
            .expect("saved");
        let value2 = cluster
            .get_compare_exchange_value::<Address>("companies/cf")
            .await?
            .expect("saved");
        assert_eq!(requests(&mut session), requests_before + 2);
        assert!(!value2.ptr_eq(&value1));
        assert_eq!(value2.get(), value1.get());
    }
    {
        let mut session = store.open_session_with(no_tracking())?;
        let requests_before = requests(&mut session);
        let mut cluster = session.advanced().cluster_transaction();
        let value1 = cluster
            .get_compare_exchange_values_starting_with::<Address>("companies/cf")
            .await?;
        let mut cluster = session.advanced().cluster_transaction();
        let value2 = cluster
            .get_compare_exchange_values_starting_with::<Address>("companies/cf")
            .await?;
        assert_eq!(requests(&mut session), requests_before + 2);
        let (first, second) = (
            value1["companies/cf"].as_ref().unwrap(),
            value2["companies/cf"].as_ref().unwrap(),
        );
        assert!(!first.ptr_eq(second));
    }
    let mut session = store.open_session_with(no_tracking())?;
    let requests_before = requests(&mut session);
    let mut cluster = session.advanced().cluster_transaction();
    let value1 = cluster
        .get_compare_exchange_values::<Address, _, _>(["companies/cf"])
        .await?;
    let value2 = cluster
        .get_compare_exchange_values::<Address, _, _>(["companies/cf"])
        .await?;
    assert_eq!(requests(&mut session), requests_before + 2);
    assert!(
        !value1["companies/cf"]
            .as_ref()
            .unwrap()
            .ptr_eq(value2["companies/cf"].as_ref().unwrap())
    );
    Ok(())
}

// canUseCompareExchangeValueIncludesInLoad
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn included_compare_exchange_values_need_no_request() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide())?;
        session.store_with_id(
            Employee {
                notes: vec!["companies/cf".into(), "companies/hr".into()],
                ..Employee::default()
            },
            "employees/1",
        )?;
        session.store_with_id(
            Firm {
                external_id: "companies/cf".into(),
                name: "CF".into(),
                ..Firm::default()
            },
            "companies/1",
        )?;
        let mut cluster = session.advanced().cluster_transaction();
        cluster.create_compare_exchange_value("companies/cf", city("Torun"))?;
        cluster.create_compare_exchange_value("companies/hr", city("Hadera"))?;
        session.save_changes().await?;
    }

    let mut session = store.open_session_with(cluster_wide())?;
    let company1 = session
        .load::<Firm>("companies/1")
        .include_compare_exchange_value("ExternalId")
        .await?
        .expect("stored");
    let requests_before = requests(&mut session);
    let external_id = company1.read().external_id.clone();
    let value1 = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Address>(external_id.as_str())
        .await?
        .expect("included");
    assert_eq!(requests(&mut session), requests_before);
    assert!(value1.index() > 0);
    assert_eq!(value1.key(), external_id);
    assert_eq!(city_of(&value1).as_deref(), Some("Torun"));

    let company2 = session
        .load::<Firm>("companies/1")
        .include_compare_exchange_value("ExternalId")
        .await?
        .expect("stored");
    assert_eq!(requests(&mut session), requests_before);
    assert!(company2.ptr_eq(&company1));

    let employee = session
        .load::<Employee>("employees/1")
        .include_compare_exchange_value("Notes")
        .await?
        .expect("stored");
    assert_eq!(requests(&mut session), requests_before + 1);
    let notes = employee.read().notes.clone();
    let mut cluster = session.advanced().cluster_transaction();
    let value2 = cluster
        .get_compare_exchange_value::<Address>(notes[0].as_str())
        .await?
        .expect("included");
    let value3 = cluster
        .get_compare_exchange_value::<Address>(notes[1].as_str())
        .await?
        .expect("included");
    assert_eq!(requests(&mut session), requests_before + 1);
    assert!(value2.ptr_eq(&value1));
    assert!(!value3.ptr_eq(&value2));

    let mut cluster = session.advanced().cluster_transaction();
    let values = cluster
        .get_compare_exchange_values::<Address, _, _>(notes.clone())
        .await?;
    assert_eq!(requests(&mut session), requests_before + 1);
    assert_eq!(values.len(), 2);
    assert!(values[value2.key()].as_ref().unwrap().ptr_eq(&value2));
    assert!(values[value3.key()].as_ref().unwrap().ptr_eq(&value3));
    Ok(())
}

// compareExchangeValueTrackingInSessionStartsWith
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn values_read_by_prefix_are_tracked() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let ids: Vec<String> = (0..10).map(|i| format!("companies/{i}")).collect();
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let mut cluster = session.advanced().cluster_transaction();
        for id in &ids {
            cluster.create_compare_exchange_value(
                id.as_str(),
                Firm {
                    id: Some(id.clone()),
                    external_id: "companies/hr".into(),
                    name: "HR".into(),
                },
            )?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(cluster_wide())?;
    let mut cluster = session.advanced().cluster_transaction();
    let results = cluster
        .get_compare_exchange_values_starting_with::<Firm>("comp")
        .await?;
    assert_eq!(results.len(), 10);
    assert!(
        results
            .values()
            .all(|v| v.as_ref().is_some_and(|v| v.read().is_some()))
    );
    assert_eq!(requests(&mut session), 1);

    let mut cluster = session.advanced().cluster_transaction();
    let results = cluster
        .get_compare_exchange_values::<Firm, _, _>(ids.clone())
        .await?;
    assert_eq!(results.len(), 10);
    assert_eq!(requests(&mut session), 1);
    for id in &ids {
        let value = session
            .advanced()
            .cluster_transaction()
            .get_compare_exchange_value::<Firm>(id.as_str())
            .await?
            .expect("tracked");
        assert!(value.read().is_some());
    }
    assert_eq!(requests(&mut session), 1);

    let mut cluster = session.advanced().cluster_transaction();
    let page = cluster
        .get_compare_exchange_values_starting_with::<Firm>("companies/")
        .start(2)
        .page_size(3)
        .await?;
    assert_eq!(page.len(), 3);
    Ok(())
}

// --- RavenDB_14005.ts -------------------------------------------------------------------------

async fn lazily_read_values(no_tracking: bool) -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let options = || cluster_wide().no_tracking(no_tracking);
    {
        let mut session = store.open_session_with(options())?;
        let lazy = session
            .advanced()
            .cluster_transaction()
            .lazily()
            .get_compare_exchange_value::<Address>("companies/hr");
        assert!(!lazy.is_value_created());
        assert!(lazy.value(&mut session).await?.is_none());
        let value = session
            .advanced()
            .cluster_transaction()
            .get_compare_exchange_value::<Address>("companies/hr")
            .await?;
        assert!(value.is_none());

        let lazy = session
            .advanced()
            .cluster_transaction()
            .lazily()
            .get_compare_exchange_values::<Address, _, _>(["companies/hr", "companies/cf"]);
        assert!(!lazy.is_value_created());
        let addresses = lazy.value(&mut session).await?;
        assert_eq!(addresses.len(), 2);
        assert!(addresses["companies/hr"].is_none());
        assert!(addresses["companies/cf"].is_none());

        let mut cluster = session.advanced().cluster_transaction();
        let values = cluster
            .get_compare_exchange_values::<Address, _, _>(["companies/hr", "companies/cf"])
            .await?;
        assert!(values["companies/hr"].is_none());
        assert!(values["companies/cf"].is_none());
    }
    {
        let mut session = store.open_session_with(options())?;
        let lazy_value = session
            .advanced()
            .cluster_transaction()
            .lazily()
            .get_compare_exchange_value::<Address>("companies/hr");
        let lazy_values = session
            .advanced()
            .cluster_transaction()
            .lazily()
            .get_compare_exchange_values::<Address, _, _>(["companies/hr", "companies/cf"]);
        assert!(!lazy_value.is_value_created());
        assert!(!lazy_values.is_value_created());
        session
            .advanced()
            .eagerly()
            .execute_all_pending_lazy_operations()
            .await?;
        let requests_before = requests(&mut session);
        assert!(lazy_value.value(&mut session).await?.is_none());
        let addresses = lazy_values.value(&mut session).await?;
        assert_eq!(requests(&mut session), requests_before);
        assert_eq!(addresses.len(), 2);
        assert!(addresses["companies/hr"].is_none());
        assert!(addresses["companies/cf"].is_none());
    }
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let mut cluster = session.advanced().cluster_transaction();
        cluster.create_compare_exchange_value("companies/hr", city("Hadera"))?;
        cluster.create_compare_exchange_value("companies/cf", city("Torun"))?;
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(options())?;
    let lazy = session
        .advanced()
        .cluster_transaction()
        .lazily()
        .get_compare_exchange_value::<Address>("companies/hr");
    assert!(!lazy.is_value_created());
    let address = lazy.value(&mut session).await?.expect("saved");
    assert_eq!(city_of(&address).as_deref(), Some("Hadera"));
    let value = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Address>("companies/hr")
        .await?
        .expect("saved");
    assert_eq!(city_of(&value), city_of(&address));
    assert_eq!(value.ptr_eq(&address), !no_tracking);

    let lazy = session
        .advanced()
        .cluster_transaction()
        .lazily()
        .get_compare_exchange_values::<Address, _, _>(["companies/hr", "companies/cf"]);
    assert!(!lazy.is_value_created());
    let addresses = lazy.value(&mut session).await?;
    assert_eq!(addresses.len(), 2);
    assert_eq!(
        city_of(addresses["companies/hr"].as_ref().unwrap()).as_deref(),
        Some("Hadera")
    );
    assert_eq!(
        city_of(addresses["companies/cf"].as_ref().unwrap()).as_deref(),
        Some("Torun")
    );
    Ok(())
}

// canGetCompareExchangeValuesLazilyNoTracking
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_compare_exchange_values_lazily_no_tracking() -> TestResult {
    lazily_read_values(true).await
}

// canGetCompareExchangeValuesLazilyWithTracking
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_compare_exchange_values_lazily_with_tracking() -> TestResult {
    lazily_read_values(false).await
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazy_reads_share_one_request_and_call_on_eval() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide())?;
        session
            .advanced()
            .cluster_transaction()
            .create_compare_exchange_value("emails/a", "users/1".to_owned())?;
        session.store_with_id(Person::named("A"), "users/1")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(cluster_wide())?;
    let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
    let sink = std::sync::Arc::clone(&seen);
    let email = session
        .advanced()
        .cluster_transaction()
        .lazily()
        .get_compare_exchange_value_with::<String, _>("emails/a", move |value| {
            *sink.lock().unwrap() = value.as_ref().and_then(|v| v.get());
        });
    let user = session.advanced().lazily().load::<Person>("users/1");
    let email = email.value(&mut session).await?.expect("stored");
    let user = user.value(&mut session).await?.expect("stored");
    assert_eq!(requests(&mut session), 1);
    assert_eq!(email.get().as_deref(), Some("users/1"));
    assert_eq!(user.read().name.as_deref(), Some("A"));
    assert_eq!(seen.lock().unwrap().as_deref(), Some("users/1"));

    // Tracked now: a lazy read needs no request.
    let again = session
        .advanced()
        .cluster_transaction()
        .lazily()
        .get_compare_exchange_value::<String>("emails/a");
    assert!(
        again
            .value(&mut session)
            .await?
            .expect("tracked")
            .ptr_eq(&email)
    );
    assert_eq!(requests(&mut session), 1);
    Ok(())
}

// --- RDBC-942.ts ------------------------------------------------------------------------------

// canGetCompareExchangeValuesWithNumberType, canGetCompareExchangeValuesWithMixedTypes
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazy_reads_of_numbers_and_mixed_values() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let values = [
        json!(42),
        json!(2.5),
        json!(-100),
        json!(0),
        json!(9_007_199_254_740_991_i64),
        json!("text"),
        json!([1, "two", 3]),
        json!({"Name": "Mixed"}),
    ];
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let mut cluster = session.advanced().cluster_transaction();
        for (i, value) in values.iter().enumerate() {
            cluster.create_compare_exchange_value(format!("test/mixed-{i}"), value.clone())?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(cluster_wide())?;
    let keys: Vec<String> = (0..values.len())
        .map(|i| format!("test/mixed-{i}"))
        .collect();
    let lazy = session
        .advanced()
        .cluster_transaction()
        .lazily()
        .get_compare_exchange_values::<Value, _, _>(keys.clone());
    let read = lazy.value(&mut session).await?;
    assert_eq!(read.len(), values.len());
    for (key, expected) in keys.iter().zip(&values) {
        let value = read[key].as_ref().expect("stored");
        assert_eq!(value.get().as_ref(), Some(expected), "{key}");
    }
    // Nothing changed: saving sends nothing.
    session.save_changes().await?;
    assert_eq!(requests(&mut session), 1);
    Ok(())
}

// --- RavenDB_14989.ts -------------------------------------------------------------------------

// shouldWork
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn too_long_keys_fail_the_save() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session_with(cluster_wide())?;
    session
        .advanced()
        .cluster_transaction()
        .create_compare_exchange_value("e".repeat(513), Person::named("egor"))?;
    let error = session.save_changes().await.unwrap_err();
    assert!(
        matches!(error, Error::CompareExchangeKeyTooBig { .. }),
        "{error}"
    );
    Ok(())
}

// --- RavenDB_15143.ts -------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Command {
    #[serde(default)]
    id: Option<String>,
    /// The Node test includes `id`; here the identity property isn't stored in the document
    /// (as in C#), so the key is kept in a field of its own.
    #[serde(default)]
    locker_key: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Locker {
    client_id: String,
}

// canUseCreateCmpXngToInSessionWithNoOtherChanges (the include comes from a load, not a query)
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_a_value_in_a_session_with_no_other_changes() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let command = Command {
            id: None,
            locker_key: "cmd/239-A".into(),
        };
        session.store_with_id(command, "cmd/239-A")?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let command = session
            .load::<Command>("cmd/239-A")
            .include_compare_exchange_value("LockerKey")
            .await?;
        assert!(command.is_some());
        let requests_before = requests(&mut session);
        let mut cluster = session.advanced().cluster_transaction();
        let locker = cluster
            .get_compare_exchange_value::<Locker>("cmd/239-A")
            .await?;
        assert!(locker.is_none());
        assert_eq!(requests(&mut session), requests_before, "a missing include");

        let mut cluster = session.advanced().cluster_transaction();
        let locker = cluster.create_compare_exchange_value(
            "cmd/239-A",
            Locker {
                client_id: "a".into(),
            },
        )?;
        // RavenDB's round-trip date format, as C# writes `DateTime.ToString("o")`.
        let expires = ravendb_client::serde::format_date_time(
            &(chrono::Utc::now() + chrono::Duration::minutes(2)),
        );
        locker.modify_metadata(|m| m.insert("@expires".into(), json!(expires)));
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(cluster_wide())?;
    let locker = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Locker>("cmd/239-A")
        .await?
        .expect("stored");
    assert_eq!(
        locker.get(),
        Some(Locker {
            client_id: "a".into()
        })
    );
    assert!(locker.metadata().contains_key("@expires"));
    Ok(())
}

// can store and read primitive compare exchange
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_store_and_read_primitive_values() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let mut cluster = session.advanced().cluster_transaction();
        cluster.create_compare_exchange_value("cmd/int", 5)?;
        cluster.create_compare_exchange_value("cmd/string", "testing".to_owned())?;
        cluster.create_compare_exchange_value("cmd/true", true)?;
        cluster.create_compare_exchange_value("cmd/false", false)?;
        cluster.create_compare_exchange_value("cmd/zero", 0)?;
        cluster.create_compare_exchange_value::<Option<i32>>("cmd/null", None)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(cluster_wide())?;
    let mut cluster = session.advanced().cluster_transaction();
    macro_rules! read {
        ($ty:ty, $key:literal) => {
            cluster
                .get_compare_exchange_value::<$ty>($key)
                .await?
                .expect("stored")
                .get()
        };
    }
    assert_eq!(read!(i32, "cmd/int"), Some(5));
    assert_eq!(read!(String, "cmd/string").as_deref(), Some("testing"));
    assert_eq!(read!(bool, "cmd/true"), Some(true));
    assert_eq!(read!(bool, "cmd/false"), Some(false));
    assert_eq!(read!(i32, "cmd/zero"), Some(0));
    assert_eq!(read!(i32, "cmd/null"), None);
    Ok(())
}

// --- UniqueValuesTest.ts, test_compare_exchange_session_api.py ------------------------------

// canAddMetadataToSimpleCompareExchange
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_add_metadata_to_a_simple_value() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let key = "egr/test/cmp/x/change/simple";
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let value = session
            .advanced()
            .cluster_transaction()
            .create_compare_exchange_value(key, 322)?;
        value.modify_metadata(|m| {
            m.insert("TestString".into(), json!("Test"));
            m.insert("TestNumber".into(), json!(123.456));
        });
        session.save_changes().await?;
    }
    let stored = store
        .operations()
        .send(GetCompareExchangeValueOperation::<i32>::new(key)?)
        .await?
        .expect("stored");
    assert_eq!(stored.value, Some(322));
    let metadata = stored.metadata.expect("metadata");
    assert_eq!(metadata["TestString"], json!("Test"));
    assert_eq!(metadata["TestNumber"], json!(123.456));
    let stats = store
        .maintenance()
        .send(GetDetailedStatisticsOperation::new())
        .await?;
    assert_eq!(stats.count_of_compare_exchange, 1);
    Ok(())
}

// canAddMetadataToSimpleCompareExchange_array
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_add_metadata_to_an_array_value() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let key = "egr/test/cmp/x/change/simple";
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let value = session
            .advanced()
            .cluster_transaction()
            .create_compare_exchange_value(key, strings(&["a", "b", "c"]))?;
        value.modify_metadata(|m| m.insert("TestString".into(), json!("Test")));
        session.save_changes().await?;
    }
    let stored = store
        .operations()
        .send(GetCompareExchangeValueOperation::<Vec<String>>::new(key)?)
        .await?
        .expect("stored");
    assert_eq!(stored.value, Some(vec!["a".into(), "b".into(), "c".into()]));
    assert_eq!(
        stored.metadata.expect("metadata")["TestString"],
        json!("Test")
    );
    Ok(())
}

// test_get_compare_exchange_value_returns_metadata
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn reading_a_value_returns_its_metadata() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let key = "locks/happy-metadata";
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let value = session
            .advanced()
            .cluster_transaction()
            .create_compare_exchange_value(key, Person::named("Simon"))?;
        value.modify_metadata(|m| {
            m.insert("@expires".into(), json!("2099-01-01T00:00:00.0000000Z"));
            m.insert("Custom-Tag".into(), json!("hello"));
        });
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(cluster_wide())?;
    let value = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Person>(key)
        .await?
        .expect("stored");
    assert_eq!(name_of(&value).as_deref(), Some("Simon"));
    let metadata = value.metadata();
    assert_eq!(metadata["@expires"], json!("2099-01-01T00:00:00.0000000Z"));
    assert_eq!(metadata["Custom-Tag"], json!("hello"));

    // Changing only the metadata stores the value again; removing a key removes it.
    value.modify_metadata(|m| m.remove("Custom-Tag"));
    session.save_changes().await?;
    let stored = store
        .operations()
        .send(GetCompareExchangeValueOperation::<Person>::new(key)?)
        .await?
        .expect("stored");
    let metadata = stored.metadata.expect("metadata");
    assert!(!metadata.contains_key("Custom-Tag"));
    assert_eq!(metadata["@expires"], json!("2099-01-01T00:00:00.0000000Z"));
    Ok(())
}

// --- RavenDB_19559Test.java -------------------------------------------------------------------

// can_Use_Arrays_In_CompareExchange
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_arrays_in_compare_exchange() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide())?;
        session
            .advanced()
            .cluster_transaction()
            .create_compare_exchange_value("key2", strings(&["1", "2", "3"]))?;
        session.save_changes().await?;
    }
    {
        let mut session = store.open_session_with(cluster_wide())?;
        let value = session
            .advanced()
            .cluster_transaction()
            .get_compare_exchange_value::<Vec<String>>("key2")
            .await?
            .expect("stored");
        value.modify(|v| v.as_mut().unwrap()[2] = "4".into());
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(cluster_wide())?;
    let value = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<Vec<String>>("key2")
        .await?
        .expect("stored");
    assert_eq!(value.get(), Some(vec!["1".into(), "2".into(), "4".into()]));
    Ok(())
}

// --- Rust-specific: handles ------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_held_guard_fails_the_save_and_a_concurrent_change_fails_the_transaction() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session_with(cluster_wide())?;
        session
            .advanced()
            .cluster_transaction()
            .create_compare_exchange_value("counter", 1)?;
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(cluster_wide())?;
    let counter = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<i32>("counter")
        .await?
        .expect("stored");
    // Another thread holds a write guard: the save fails instead of waiting for it.
    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let holder = counter.clone();
    let thread = std::thread::spawn(move || {
        let _guard = holder.write();
        locked_tx.send(()).expect("the test waits");
        let _ = release_rx.recv();
    });
    locked_rx.recv()?;
    let error = session.save_changes().await.unwrap_err();
    release_tx.send(())?;
    thread.join().expect("the holder thread");
    assert!(
        matches!(error, Error::EntityLocked { ref id, .. } if id == "counter"),
        "{error}"
    );

    {
        let mut other = store.open_session_with(cluster_wide())?;
        let value = other
            .advanced()
            .cluster_transaction()
            .get_compare_exchange_value::<i32>("counter")
            .await?
            .expect("stored");
        value.set(Some(2));
        other.save_changes().await?;
    }
    counter.set(Some(3));
    let error = session.save_changes().await.unwrap_err();
    assert!(
        matches!(error, Error::ClusterTransactionConcurrency { .. }),
        "{error}"
    );
    Ok(())
}

// C#'s ActionsToRunOnSuccess.UpdateEntityDocumentInfo (no client test covers it): saving a
// document that a cluster-wide transaction wrote makes the batch wait for that transaction,
// through the `Known-Raft-Index` header.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn saving_a_cluster_transaction_document_waits_for_its_index() -> TestResult {
    let db = database().await?;
    {
        let store = db.store()?;
        let mut session = store.open_session_with(cluster_wide())?;
        session.store_with_id(Person::named("Grisha"), "people/1")?;
        session.save_changes().await?;
        store.close().await;
    }
    // A store that hasn't seen the transaction, so its sessions start without an index.
    let store = db.store()?;
    let mut session = store.open_session()?;
    assert_eq!(
        session
            .advanced()
            .session_info()
            .last_cluster_transaction_index(),
        None
    );
    let person = session.load::<Person>("people/1").await?.expect("stored");
    let change_vector = session
        .advanced()
        .change_vector_for(&person)?
        .expect("a change vector");
    // The transaction's entry is `TRXN:<raft index>-<the database's cluster transaction id>`.
    let raft_index: i64 = change_vector
        .split(',')
        .find_map(|entry| entry.trim().strip_prefix("TRXN:"))
        .and_then(|entry| entry.split('-').next())
        .and_then(|index| index.parse().ok())
        .unwrap_or_else(|| panic!("no TRXN entry in {change_vector}"));

    let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = sent.clone();
    let handle = session
        .advanced()
        .request_executor()
        .on_before_request(move |args| {
            if args.url.contains("/bulk_docs") {
                let index = args
                    .request
                    .headers
                    .get("Known-Raft-Index")
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned);
                seen.lock().unwrap().push(index);
            }
        });
    person.write().name = Some("Grisha Kotler".into());
    session.save_changes().await?;
    handle.unregister();
    assert_eq!(
        *sent.lock().unwrap(),
        [Some(raft_index.to_string())],
        "the batch waits for the cluster transaction ({change_vector})"
    );
    store.close().await;
    Ok(())
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}
