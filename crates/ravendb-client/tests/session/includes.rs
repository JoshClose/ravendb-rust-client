//! Includes of loads built with `IncludeBuilder` and the load builders. Ported from the
//! Node.js client's test/Ported/Issues/RavenDB_21339.ts (MIT), plus checks of the Rust
//! include API. The counter, time-series, compare-exchange and revision includes are tested
//! with their features (counters.rs, time_series.rs, cluster_transaction.rs, revisions.rs).

use super::common::*;
use ravendb_client::documents::session::IncludeBuilder;
use ravendb_client::prelude::*;

async fn store_product_and_supplier(store: &DocumentStore) -> TestResult {
    let mut session = store.open_session()?;
    session.store_with_id(Person::named("supplier"), "suppliers/1")?;
    let product = Person {
        address_id: Some("suppliers/1".to_owned()),
        ..Person::named("product")
    };
    session.store_with_id(product, "products/1")?;
    session.save_changes().await?;
    Ok(())
}

// --- RavenDB_21339.ts -------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn using_includes_in_a_no_tracking_session_fails() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_product_and_supplier(&store).await?;
    let mut session = store.open_session_with(SessionOptions::new().no_tracking(true))?;
    let error = session
        .load::<Person>("products/1")
        .with_includes(IncludeBuilder::new().include_documents("AddressId"))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    assert!(
        error
            .to_string()
            .contains("Cannot register includes when no-tracking is enabled"),
        "{error}"
    );
    let error = session
        .load::<Person>("products/1")
        .include("AddressId")
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    let error = session
        .load::<Person>("products/1")
        .include_all_counters()
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    Ok(())
}

// --- Rust API checks --------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn include_builders_load_documents_in_one_request() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    store_product_and_supplier(&store).await?;
    let mut session = store.open_session()?;
    let product = session
        .load::<Person>("products/1")
        .with_includes(IncludeBuilder::new().include_documents("AddressId"))
        .await?
        .expect("products/1");
    assert_eq!(product.read().name.as_deref(), Some("product"));
    let supplier = session
        .load::<Person>("suppliers/1")
        .await?
        .expect("included");
    assert_eq!(supplier.read().name.as_deref(), Some("supplier"));
    assert_eq!(session.advanced().number_of_requests(), 1);

    // load_many with an include builder.
    let mut session = store.open_session()?;
    let products = session
        .load_many::<Person, _, _>(["products/1", "products/404"])
        .with_includes(IncludeBuilder::new().include_documents("AddressId"))
        .await?;
    assert!(products["products/1"].is_some());
    assert!(products["products/404"].is_none());
    session
        .load::<Person>("suppliers/1")
        .await?
        .expect("included");
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn invalid_include_combinations_fail_before_any_request() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut session = store.open_session()?;
    let error = session
        .load::<Person>("products/1")
        .include_all_counters()
        .include_counter("Likes")
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
    assert_eq!(session.advanced().number_of_requests(), 0);
    Ok(())
}
