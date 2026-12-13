//! No-tracking and no-caching sessions, and entities whose changes are ignored. Ported from
//! the Node.js client's test/Documents/DisableTrackingTests.ts,
//! test/Ported/Issues/RavenDB_11217.ts and test/Ported/Issues/RavenDB_21339.ts (MIT).
//!
//! test/Ported/MailingList/NoTrackingTest.ts (a before-query handler that turns tracking
//! off) is ported in `events.rs`.

use super::common::*;
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Employee {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    first_name: String,
    #[serde(default)]
    last_name: String,
}

impl Employee {
    fn new(first_name: &str, last_name: &str) -> Self {
        Employee {
            id: None,
            first_name: first_name.into(),
            last_name: last_name.into(),
        }
    }

    fn with_id(mut self, id: &str) -> Self {
        self.id = Some(id.into());
        self
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Supplier {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
struct Product {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    supplier: String,
}

fn no_tracking() -> SessionOptions {
    SessionOptions::new().no_tracking(true)
}

/// Stores employees/1-A (Bob Last1) and employees/2-A (Alice Last2) in `session`.
async fn store_bob_and_alice(
    session: &mut DocumentSession,
) -> Result<(Doc<Employee>, Doc<Employee>), Box<dyn std::error::Error>> {
    let e1 = session.store_with_id(Employee::new("Bob", "Last1"), "employees/1-A")?;
    let e2 = session.store_with_id(Employee::new("Alice", "Last2"), "employees/2-A")?;
    session.save_changes().await?;
    Ok((e1, e2))
}

// --- DisableTrackingTests.ts ------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn ignore_changes_for_specific_entity() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        let (e1, e2) = store_bob_and_alice(&mut session).await?; // both persisted

        session.advanced().ignore_changes_for(&e1)?;
        e1.modify(|e| e.last_name = "Last3".into());
        e2.modify(|e| e.last_name = "Last4".into());
        session.save_changes().await?; // only e2 persisted
    }
    let mut session = store.open_session()?;
    let e1 = session
        .load::<Employee>("employees/1-A")
        .await?
        .expect("exists");
    let e2 = session
        .load::<Employee>("employees/2-A")
        .await?
        .expect("exists");
    assert_eq!(
        e1.get(),
        Employee::new("Bob", "Last1").with_id("employees/1-A")
    );
    assert_eq!(
        e2.get(),
        Employee::new("Alice", "Last4").with_id("employees/2-A")
    );
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn disable_tracking_all_entities() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        store_bob_and_alice(&mut session).await?;
    }
    let mut session = store.open_session_with(no_tracking())?;
    let e1 = session
        .load::<Employee>("employees/1-A")
        .await?
        .expect("exists");
    let e2 = session
        .load::<Employee>("employees/2-A")
        .await?
        .expect("exists");
    assert!(!session.advanced().is_loaded("employees/1-A"));
    let e1_again = session
        .load::<Employee>("employees/1-A")
        .await?
        .expect("exists");
    assert!(!e1.ptr_eq(&e1_again));

    e1.modify(|e| e.last_name = "Last3".into());
    e2.modify(|e| e.last_name = "Last4".into());
    let err = session.store(e1.get()).await.expect_err("tracking is off");
    assert!(matches!(err, Error::InvalidOperation { .. }), "{err}");
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn customize_disable_tracking_from_conventions() -> TestResult {
    let db = database().await?;
    let store = store_with(&db, |c| {
        c.should_ignore_entity_changes(|entity, _id| {
            entity
                .downcast_ref::<Employee>()
                .is_some_and(|e| e.first_name == "Bob")
        })
    })?;
    {
        let mut session = store.open_session()?;
        let (e1, e2) = store_bob_and_alice(&mut session).await?; // only e2 persisted

        e1.modify(|e| *e = Employee::new("Mark", "Last3").with_id("employees/1-A"));
        e2.modify(|e| *e = Employee::new("Bob", "Last4").with_id("employees/2-A"));
        session.save_changes().await?; // only e1 persisted
    }
    let mut session = store.open_session()?;
    let test1 = session
        .load::<Employee>("employees/1-A")
        .await?
        .expect("exists");
    let test2 = session
        .load::<Employee>("employees/2-A")
        .await?
        .expect("exists");
    assert_eq!(
        test1.get(),
        Employee::new("Mark", "Last3").with_id("employees/1-A")
    );
    assert_eq!(
        test2.get(),
        Employee::new("Alice", "Last2").with_id("employees/2-A")
    );
    store.close().await;
    Ok(())
}

// --- Issues/RavenDB_11217.ts ------------------------------------------------------------------

// Not ported: the query and counter parts of sessionWideNoTrackingShouldWork (need queries and
// counters).

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_wide_no_tracking_should_work() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let (product_id, supplier_id) = {
        let mut session = store.open_session()?;
        let supplier = session
            .store(Supplier {
                id: None,
                name: "Supplier1".into(),
            })
            .await?;
        let supplier_id = supplier.id().expect("a HiLo id");
        let product = session
            .store(Product {
                id: None,
                name: "Product1".into(),
                supplier: supplier_id.clone(),
            })
            .await?;
        session.save_changes().await?;
        (product.id().expect("a HiLo id"), supplier_id)
    };
    {
        let mut session = store.open_session_with(no_tracking())?;
        let err = session
            .store(Supplier {
                id: None,
                name: "Supplier2".into(),
            })
            .await
            .expect_err("tracking is off");
        assert!(matches!(err, Error::InvalidOperation { .. }), "{err}");
    }
    {
        let mut session = store.open_session_with(no_tracking())?;
        assert_eq!(session.advanced().number_of_requests(), 0);

        let product1 = session.load::<Product>(&product_id).await?.expect("exists");
        assert_eq!(session.advanced().number_of_requests(), 1);
        assert_eq!(product1.read().name, "Product1");
        assert!(!session.advanced().is_loaded(&product_id));
        assert!(!session.advanced().is_loaded(&supplier_id));

        let supplier = session
            .load::<Supplier>(&supplier_id)
            .await?
            .expect("exists");
        assert_eq!(supplier.read().name, "Supplier1");
        assert_eq!(session.advanced().number_of_requests(), 2);
        assert!(!session.advanced().is_loaded(&supplier_id));

        let product2 = session.load::<Product>(&product_id).await?.expect("exists");
        assert!(!product1.ptr_eq(&product2));
    }
    {
        let mut session = store.open_session_with(no_tracking())?;
        assert_eq!(session.advanced().number_of_requests(), 0);

        let products = session
            .advanced()
            .load_starting_with::<Product>("products/")
            .await?;
        let product1 = products.first().expect("a product").clone();
        assert_eq!(session.advanced().number_of_requests(), 1);
        assert_eq!(product1.read().name, "Product1");
        assert!(!session.advanced().is_loaded(&product_id));
        assert!(!session.advanced().is_loaded(&supplier_id));

        let suppliers = session
            .advanced()
            .load_starting_with::<Supplier>(supplier_id.as_str())
            .await?;
        let supplier = suppliers.first().expect("a supplier");
        assert_eq!(supplier.read().name, "Supplier1");
        assert_eq!(session.advanced().number_of_requests(), 2);
        assert!(!session.advanced().is_loaded(&supplier_id));

        let products = session
            .advanced()
            .load_starting_with::<Product>("products/")
            .await?;
        assert!(!product1.ptr_eq(&products[0]));
    }
    store.close().await;
    Ok(())
}

/// sessionWideNoCachingShouldWork checks query timings; with loads, the HTTP cache shows it:
/// a no-caching session's responses are not cached, a normal session's are.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn session_wide_no_caching_should_work() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session.store(Person::with_id("users/1", "RavenDB")).await?;
        session.save_changes().await?;
    }
    let items = store.request_executor(None)?.cache().number_of_items();
    for _ in 0..2 {
        let mut session = store.open_session_with(SessionOptions::new().no_caching(true))?;
        assert!(session.load::<Person>("users/1").await?.is_some());
        assert!(!is_cached(&store, "users/1")?);
        assert_eq!(
            store.request_executor(None)?.cache().number_of_items(),
            items
        );
    }
    {
        let mut session = store.open_session()?;
        assert!(session.load::<Person>("users/1").await?.is_some());
    }
    assert!(is_cached(&store, "users/1")?);
    store.close().await;
    Ok(())
}

// --- Issues/RavenDB_21339.ts ------------------------------------------------------------------

// Not ported: the query part of using_Includes_In_Non_Tracking_Session_Should_Throw (needs
// queries).

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn using_includes_in_non_tracking_session_should_throw() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    {
        let mut session = store.open_session()?;
        session
            .store(Supplier {
                id: Some("suppliers/1".into()),
                name: String::new(),
            })
            .await?;
        session
            .store(Product {
                id: Some("products/1".into()),
                name: String::new(),
                supplier: "suppliers/1".into(),
            })
            .await?;
        session.save_changes().await?;
    }
    let mut session = store.open_session_with(no_tracking())?;
    let err = session
        .load::<Product>("products/1")
        .include("Supplier")
        .await
        .expect_err("includes need tracking");
    assert!(
        matches!(&err, Error::InvalidOperation { message, .. } if message.contains("includes")),
        "{err}"
    );
    let err = session
        .include("Supplier")
        .load::<Product>("products/1")
        .await
        .expect_err("includes need tracking");
    assert!(matches!(err, Error::InvalidOperation { .. }), "{err}");
    assert_eq!(session.advanced().number_of_requests(), 0);
    store.close().await;
    Ok(())
}
