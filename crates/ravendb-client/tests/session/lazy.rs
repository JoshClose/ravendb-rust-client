//! Lazy operations and multi-get. Ported from the Node.js client's test/Ported/Lazy/LazyTest.ts,
//! test/Ported/Server/Basic/MultiGetOperations.ts,
//! test/Ported/MailingList/LoadAllStartingWith.ts and
//! test/Ported/Issues/RavenDB_1379_Client_Lazy.ts (MIT), plus checks of the Rust `Lazy` API.

use super::common::*;
use ravendb_client::documents::commands::multi_get::{GetRequest, MultiGetCommand};
use ravendb_client::prelude::*;
use std::sync::{Arc, Mutex};

async fn store_companies(store: &DocumentStore, count: u32) -> TestResult {
    let mut session = store.open_session()?;
    for i in 1..=count {
        session.store_with_id(Company::default(), format!("companies/{i}"))?;
    }
    session.save_changes().await?;
    Ok(())
}

// --- LazyTest.ts ------------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_lazily_load_entity() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_companies(&store, 6).await?;

    let mut session = store.open_session()?;
    let lazy_company = session.advanced().lazily().load::<Company>("companies/1");
    assert!(!lazy_company.is_value_created());
    let company = lazy_company
        .value(&mut session)
        .await?
        .expect("companies/1");
    assert_eq!(company.id().as_deref(), Some("companies/1"));

    let lazy_orders = session
        .advanced()
        .lazily()
        .load_many::<Company, _, _>(["companies/1", "companies/2"]);
    assert!(!lazy_orders.is_value_created());
    let orders = lazy_orders.value(&mut session).await?;
    assert_eq!(orders.len(), 2);
    let company1 = orders["companies/1"].as_ref().expect("companies/1");
    let company2 = orders["companies/2"].as_ref().expect("companies/2");
    assert_eq!(company1.id().as_deref(), Some("companies/1"));
    assert_eq!(company2.id().as_deref(), Some("companies/2"));
    // The handle loaded first is the one the session tracks.
    assert!(company1.ptr_eq(&company));

    let lazy_company = session.advanced().lazily().load::<Company>("companies/3");
    assert!(!lazy_company.is_value_created());
    let company = lazy_company
        .value(&mut session)
        .await?
        .expect("companies/3");
    assert_eq!(company.id().as_deref(), Some("companies/3"));
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_handle_nulls() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let missing = session
        .advanced()
        .lazily()
        .load_many::<Company, _, _>(["no_such_1", "no_such_2"])
        .value(&mut session)
        .await?;
    assert!(missing["no_such_1"].is_none());
    assert!(missing["no_such_2"].is_none());
    assert_eq!(missing.len(), 2);
    // Known missing now: no request for them.
    let requests = session.advanced().number_of_requests();
    assert!(session.load::<Company>("no_such_1").await?.is_none());
    assert_eq!(session.advanced().number_of_requests(), requests);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_execute_all_pending_lazy_operations() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_companies(&store, 2).await?;

    let mut session = store.open_session()?;
    let company1 = session.advanced().lazily().load::<Company>("companies/1");
    let company2 = session.advanced().lazily().load::<Company>("companies/2");
    assert!(!company1.is_value_created());
    assert!(!company2.is_value_created());
    let before = session.advanced().number_of_requests();
    let timing = session
        .advanced()
        .eagerly()
        .execute_all_pending_lazy_operations()
        .await?;
    assert_eq!(session.advanced().number_of_requests() - before, 1);
    assert_eq!(timing.duration_breakdown.len(), 2);
    assert_eq!(timing.duration_breakdown[0].url, "/docs?&id=companies%2F1");
    assert!(company1.is_value_created());
    assert!(company2.is_value_created());
    let company1 = company1.value(&mut session).await?.expect("companies/1");
    let company2 = company2.value(&mut session).await?.expect("companies/2");
    assert_eq!(session.advanced().number_of_requests() - before, 1);
    assert_eq!(company1.id().as_deref(), Some("companies/1"));
    assert_eq!(company2.id().as_deref(), Some("companies/2"));
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_execute_queued_action_when_load() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        let user = Person {
            last_name: Some("Oren".to_owned()),
            ..Person::default()
        };
        session.store_with_id(user, "users/1")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let lazy = session.advanced().lazily().load::<Person>("users/1");
    session
        .advanced()
        .eagerly()
        .execute_all_pending_lazy_operations()
        .await?;
    assert!(lazy.value(&mut session).await?.is_some());
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_use_cache_with_lazy_loading() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        let user = Person {
            last_name: Some("Oren".to_owned()),
            ..Person::default()
        };
        session.store_with_id(user, "users/1")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    session
        .advanced()
        .lazily()
        .load::<Person>("users/1")
        .value(&mut session)
        .await?;
    let requests = session.advanced().number_of_requests();
    let user = session
        .advanced()
        .lazily()
        .load::<Person>("users/1")
        .value(&mut session)
        .await?
        .expect("users/1");
    assert_eq!(user.read().last_name.as_deref(), Some("Oren"));
    assert_eq!(session.advanced().number_of_requests(), requests);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn does_not_lazy_load_already_loaded_values() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        for (id, name) in [
            ("users/1", "Oren"),
            ("users/2", "Marcin"),
            ("users/3", "John"),
        ] {
            let user = Person {
                last_name: Some(name.to_owned()),
                ..Person::default()
            };
            session.store_with_id(user, id)?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let lazy = session
        .advanced()
        .lazily()
        .load_many::<Person, _, _>(["users/2", "users/3"]);
    let _other = session
        .advanced()
        .lazily()
        .load_many::<Person, _, _>(["users/1", "users/3"]);
    session.load::<Person>("users/2").await?;
    session.load::<Person>("users/3").await?;
    session
        .advanced()
        .eagerly()
        .execute_all_pending_lazy_operations()
        .await?;
    assert!(session.advanced().is_loaded("users/1"));
    assert_eq!(lazy.value(&mut session).await?.len(), 2);

    let requests = session.advanced().number_of_requests();
    let _lazy = session
        .advanced()
        .lazily()
        .load_many::<Person, _, _>(["users/3"]);
    session
        .advanced()
        .eagerly()
        .execute_all_pending_lazy_operations()
        .await?;
    assert_eq!(session.advanced().number_of_requests(), requests);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn calls_the_load_callbacks_when_pending_lazy_operations_are_executed() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_companies(&store, 2).await?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("oren"), "users/1-A")?;
        session.save_changes().await?;
    }

    let mut session = store.open_session()?;
    let user_name = Arc::new(Mutex::new(None::<String>));
    let seen = Arc::clone(&user_name);
    let _user = session
        .advanced()
        .lazily()
        .load_with::<Person, _>("users/1-A", move |user| {
            *seen.lock().unwrap() = user.as_ref().and_then(|u| u.read().name.clone());
        });
    let companies = Arc::new(Mutex::new(Vec::new()));
    for id in ["companies/1", "companies/2"] {
        let seen = Arc::clone(&companies);
        let _company = session
            .advanced()
            .lazily()
            .load_with::<Company, _>(id, move |company| {
                seen.lock()
                    .unwrap()
                    .push(company.as_ref().and_then(Doc::id));
            });
    }
    let multi = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&multi);
    let lazy_many = session
        .advanced()
        .lazily()
        .load_many_with::<Person, _, _, _>(["users/1-A", "users/2"], move |users| {
            *seen.lock().unwrap() = Some(
                users
                    .iter()
                    .map(|(id, user)| (id.clone(), user.is_some()))
                    .collect::<std::collections::BTreeMap<_, _>>(),
            );
        });
    assert!(user_name.lock().unwrap().is_none());
    assert!(companies.lock().unwrap().is_empty());
    session
        .advanced()
        .eagerly()
        .execute_all_pending_lazy_operations()
        .await?;
    assert_eq!(user_name.lock().unwrap().as_deref(), Some("oren"));
    assert_eq!(
        *companies.lock().unwrap(),
        [
            Some("companies/1".to_owned()),
            Some("companies/2".to_owned())
        ]
    );
    let seen = multi.lock().unwrap().clone().expect("multi-load callback");
    assert!(seen["users/1-A"]);
    assert!(!seen["users/2"]);
    // The callback ran once; the value is still there.
    let users = lazy_many.value(&mut session).await?;
    assert!(users["users/2"].is_none());
    Ok(())
}

// --- MultiGetOperations.ts --------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn unless_accessed_lazy_loads_are_no_op() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let _first = session.advanced().lazily().load::<Person>("users/1");
    let _second = session.advanced().lazily().load::<Person>("users/2");
    assert_eq!(session.advanced().number_of_requests(), 0);
    Ok(())
}

/// The multi-get command on its own: one request, one response per request, in order.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn multi_get_command_returns_a_response_per_request() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_companies(&store, 1).await?;
    let executor = store.request_executor(None)?;
    let mut command = MultiGetCommand::new(
        &executor,
        vec![
            GetRequest::new("/docs").query("?&id=companies%2F1"),
            GetRequest::new("/docs").query("?&id=companies%2F404"),
        ],
    );
    executor.execute(&mut command, None).await?;
    let responses = command.into_result();
    assert_eq!(responses.len(), 2);
    assert_eq!(responses[0].status_code, 200);
    let body: serde_json::Value = responses[0].result_as()?.expect("body");
    assert_eq!(body["Results"][0]["@metadata"]["@id"], "companies/1");
    assert_eq!(responses[1].status_code, 404);
    assert!(!responses[1].request_has_errors());
    Ok(())
}

// --- LoadAllStartingWith.ts and RavenDB_1379_Client_Lazy.ts -----------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn load_all_starting_with_lazily() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store_with_id(Person::named("a"), "abc/1")?;
        session.store_with_id(Person::named("x"), "xyz/1")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let test_classes = session
        .advanced()
        .lazily()
        .load_starting_with::<Person>("abc/")
        .lazily();
    let test_classes = test_classes.value(&mut session).await?;
    assert_eq!(test_classes.len(), 1);
    let doc = test_classes["abc/1"].as_ref().expect("abc/1");
    assert_eq!(doc.read().name.as_deref(), Some("a"));
    // Tracked: loading it again needs no request.
    let requests = session.advanced().number_of_requests();
    let again = session.load::<Person>("abc/1").await?.expect("tracked");
    assert!(again.ptr_eq(doc));
    assert_eq!(session.advanced().number_of_requests(), requests);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn paging_matches_and_exclude_lazily() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        for id in [
            "FooBar1",
            "BarFoo2",
            "FooBar3",
            "FooBar11",
            "FooBar12",
            "FooBar21",
            "FooBar5",
            "BarFoo7",
            "FooBar111",
            "BarFoo6",
            "FooBar6",
            "FooBar8",
        ] {
            session.store_with_id(Person::named(id), id)?;
        }
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let first_page = session
        .advanced()
        .lazily()
        .load_starting_with::<Person>("FooBar")
        .page_size(2)
        .lazily();
    let second_page = session
        .advanced()
        .lazily()
        .load_starting_with::<Person>("FooBar")
        .start(2)
        .page_size(2)
        .lazily();
    let matching = session
        .advanced()
        .lazily()
        .load_starting_with::<Person>("FooBar")
        .matches("1*")
        .lazily();
    let excluded = session
        .advanced()
        .lazily()
        .load_starting_with::<Person>("FooBar")
        .matches("1*")
        .exclude("11*")
        .lazily();
    let first_page = first_page.value(&mut session).await?;
    let second_page = second_page.value(&mut session).await?;
    let matching = matching.value(&mut session).await?;
    let excluded = excluded.value(&mut session).await?;
    // One multi-get for the four.
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(first_page.len(), 2);
    assert!(first_page.contains_key("FooBar1") && first_page.contains_key("FooBar11"));
    assert_eq!(second_page.len(), 2);
    assert!(second_page.contains_key("FooBar111") && second_page.contains_key("FooBar12"));
    assert_eq!(matching.len(), 4);
    assert_eq!(excluded.len(), 2);
    assert!(excluded.contains_key("FooBar1") && excluded.contains_key("FooBar12"));
    Ok(())
}

// --- Rust API checks --------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazy_includes_load_the_included_documents_in_the_same_request() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        let mut user = Person::named("Oren");
        user.address_id = Some("addresses/1".to_owned());
        session.store_with_id(user, "users/1")?;
        session.store_with_id(Person::named("Address"), "addresses/1")?;
        session.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let user = session
        .advanced()
        .lazily()
        .include("AddressId")
        .load::<Person>("users/1");
    let user = user.value(&mut session).await?.expect("users/1");
    assert_eq!(user.read().name.as_deref(), Some("Oren"));
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert!(session.load::<Person>("addresses/1").await?.is_some());
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazy_conditional_load_follows_the_change_vector() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let change_vector = {
        let mut session = store.open_session()?;
        let user = session.store_with_id(Person::named("RavenDB"), "users/1")?;
        session.save_changes().await?;
        session.advanced().change_vector_for(&user)?.expect("saved")
    };

    // Unchanged: nothing comes back but the change vector.
    let mut session = store.open_session()?;
    let unchanged = session
        .advanced()
        .lazily()
        .conditional_load::<Person>("users/1", change_vector.clone());
    let missing = session
        .advanced()
        .lazily()
        .conditional_load::<Person>("users/404", "A:1-abc");
    let unchanged = unchanged.value(&mut session).await?;
    assert!(unchanged.entity.is_none());
    assert_eq!(
        unchanged.change_vector.as_deref(),
        Some(change_vector.as_str())
    );
    let missing = missing.value(&mut session).await?;
    assert!(missing.entity.is_none() && missing.change_vector.is_none());
    assert_eq!(session.advanced().number_of_requests(), 1);

    // Changed: the new document and its change vector.
    {
        let mut other = store.open_session()?;
        let user = other.load::<Person>("users/1").await?.expect("users/1");
        user.write().name = Some("Changed".to_owned());
        other.save_changes().await?;
    }
    let mut session = store.open_session()?;
    let changed = session
        .advanced()
        .lazily()
        .conditional_load::<Person>("users/1", change_vector.clone())
        .value(&mut session)
        .await?;
    let entity = changed.entity.expect("changed");
    assert_eq!(entity.read().name.as_deref(), Some("Changed"));
    let new_change_vector = changed.change_vector.expect("change vector");
    assert_ne!(new_change_vector.trim_matches('"'), change_vector);

    // Loaded already: answered by the session.
    let requests = session.advanced().number_of_requests();
    let loaded = session
        .advanced()
        .lazily()
        .conditional_load::<Person>("users/1", "ignored")
        .value(&mut session)
        .await?;
    assert!(loaded.entity.expect("tracked").ptr_eq(&entity));
    assert_eq!(session.advanced().number_of_requests(), requests);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazy_values_report_server_errors_and_cleared_sessions() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    // Cleared before it ran: the lazy value says so instead of returning nothing.
    let lazy = session.advanced().lazily().load::<Person>("users/1");
    session.advanced().clear();
    let error = lazy.value(&mut session).await.unwrap_err();
    assert!(error.to_string().contains("not executed"), "{error}");

    // A lazy value read with another session fails.
    let lazy = session.advanced().lazily().load::<Person>("users/1");
    let mut other = store.open_session()?;
    let error = lazy.value(&mut other).await.unwrap_err();
    assert!(error.to_string().contains("another session"), "{error}");
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn lazy_loads_in_no_tracking_sessions() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_companies(&store, 2).await?;
    let mut session = store.open_session_with(SessionOptions::new().no_tracking(true))?;
    let one = session.advanced().lazily().load::<Company>("companies/1");
    let many = session.advanced().lazily().load_many::<Company, _, _>([
        "companies/1",
        "companies/2",
        "companies/3",
    ]);
    let one = one.value(&mut session).await?.expect("companies/1");
    let many = many.value(&mut session).await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    assert_eq!(one.id().as_deref(), Some("companies/1"));
    assert!(many["companies/2"].is_some());
    assert!(many["companies/3"].is_none());
    // Not tracked: a separate instance each time.
    assert!(!many["companies/1"].as_ref().unwrap().ptr_eq(&one));
    Ok(())
}
