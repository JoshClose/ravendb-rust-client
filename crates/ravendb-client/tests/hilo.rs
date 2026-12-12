//! HiLo id generation against a live server.
//!
//! Ported from the Node.js client's `test/Ported/HiLoTest.ts` and the Java client's
//! `src/test/java/net/ravendb/client/test/client/HiLoTest.java` (both MIT). HiLo documents are
//! written with raw commands and ids are generated through the conventions, which is what
//! `session.store` does, so the generator is tested on its own.

use ravendb_client::DocumentConventions;
use ravendb_client::documents::commands::{
    GetDocumentsCommand, HiLoReturnCommand, NextHiLoCommand, PutDocumentCommand,
};
use ravendb_client::documents::conventions::{EntityRef, EntityType};
use ravendb_client::documents::identity::{HiLoIdGenerator, MultiDatabaseHiLoIdGenerator};
use ravendb_client::prelude::*;
use serde_json::json;
use std::collections::HashSet;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

struct User;
struct Product;

/// Stores `Raven/Hilo/{tag}` with this maximum, as the tests' `session.store(hiloDoc, …)`.
async fn put_hilo(store: &DocumentStore, tag: &str, max: i64) -> ravendb_client::Result<()> {
    let mut put = PutDocumentCommand::new(
        format!("Raven/Hilo/{tag}"),
        None,
        &json!({ "Max": max, "@metadata": { "@collection": "@hilo" } }),
    )?;
    store.request_executor(None)?.execute(&mut put, None).await
}

/// The `Max` of `Raven/Hilo/{tag}` in `database` (the store's database when `None`).
async fn hilo_max(
    store: &DocumentStore,
    database: Option<&str>,
    tag: &str,
) -> ravendb_client::Result<i64> {
    let mut get = GetDocumentsCommand::new(format!("Raven/Hilo/{tag}"));
    store
        .request_executor(database)?
        .execute(&mut get, None)
        .await?;
    let document = get.into_result().expect("the HiLo document exists");
    Ok(document.results[0]["Max"]
        .as_i64()
        .expect("Max is a number"))
}

/// A new id for `entity`, as `session.store` asks for one.
async fn new_id<T: Send + Sync + 'static>(
    store: &DocumentStore,
    entity: &T,
) -> ravendb_client::Result<String> {
    let database = store.database().expect("the test store has a database");
    let id = store
        .conventions()
        .generate_document_id(database, EntityRef::new(entity))
        .await?;
    Ok(id.expect("the entity has a collection"))
}

/// The number in `users/12-A`.
fn number(id: &str) -> i64 {
    let (_, rest) = id.split_once('/').expect("the id has a prefix");
    let (number, _) = rest.split_once('-').expect("the id has a node tag");
    number.parse().expect("the id has a number")
}

/// Generates `count` ids at once on a multi-threaded runtime.
async fn new_ids_in_parallel(store: &DocumentStore, count: usize) -> Vec<String> {
    let tasks: Vec<_> = (0..count)
        .map(|_| {
            let store = store.clone();
            tokio::spawn(async move { new_id(&store, &User).await })
        })
        .collect();
    let mut ids = Vec::new();
    for task in tasks {
        ids.push(task.await.expect("the task finished").expect("an id"));
    }
    ids
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a RavenDB server"]
async fn does_not_get_another_range_when_doing_parallel_requests() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let ids = new_ids_in_parallel(&store, 32).await;

    assert_eq!(
        ids.iter().collect::<HashSet<_>>().len(),
        ids.len(),
        "{ids:?}"
    );
    for id in &ids {
        assert!(number(id) < 33, "{ids:?}");
        assert!(id.starts_with("users/") && id.ends_with("-A"), "{id}");
    }

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a RavenDB server"]
async fn does_get_another_range_when_gets_over_max_and_leaves_no_gaps() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;

    let mut numbers: Vec<i64> = new_ids_in_parallel(&store, 40)
        .await
        .iter()
        .map(|id| number(id))
        .collect();
    numbers.sort_unstable();
    assert_eq!(numbers, (1..=40).collect::<Vec<_>>());

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn picks_up_where_it_left_off() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store1 = db.store()?;
    for _ in 0..10 {
        new_id(&store1, &User).await?;
    }
    store1.hilo_id_generator()?.return_unused_range().await?;

    let store2 = db.store()?;
    assert_eq!(new_id(&store2, &User).await?, "users/11-A");

    store2.close().await;
    store1.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn cannot_go_down() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_hilo(&store, "users", 32).await?;

    let generator = HiLoIdGenerator::new("users", &store, None, '/');
    let mut ids = vec![generator.next_id().await?.id];

    put_hilo(&store, "users", 12).await?;
    for _ in 0..128 {
        let next = generator.next_id().await?.id;
        assert!(!ids.contains(&next), "{next} was generated twice");
        ids.push(next);
    }

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_operate_with_multiple_collections() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_hilo(&store, "users", 64).await?;
    put_hilo(&store, "products", 128).await?;

    let generator = MultiDatabaseHiLoIdGenerator::new(&store);
    let id = generator
        .generate_document_id(None, EntityRef::new(&User))
        .await?;
    assert_eq!(id.as_deref(), Some("users/65-A"));
    let id = generator
        .generate_document_id(None, EntityRef::new(&Product))
        .await?;
    assert_eq!(id.as_deref(), Some("products/129-A"));

    store.close().await;
    db.delete().await?;
    Ok(())
}

// The collection and type overloads of `GenerateDocumentIdAsync` (RavenDB 7.2).
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn generates_ids_by_collection_and_type() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_hilo(&store, "users", 64).await?;

    let generator = MultiDatabaseHiLoIdGenerator::new(&store);
    let id = generator
        .generate_document_id_for_collection(None, "Users")
        .await?;
    assert_eq!(id.as_deref(), Some("users/65-A"));
    // The same generator as the entity overload: the range continues.
    let id = generator
        .generate_document_id(Some(db.name()), EntityRef::new(&User))
        .await?;
    assert_eq!(id.as_deref(), Some("users/66-A"));
    let id = generator
        .generate_document_id_for_type(None, &EntityType::of::<Product>())
        .await?;
    assert_eq!(id.as_deref(), Some("products/1-A"));
    // An OrderLines collection keeps its casing in the prefix.
    let id = generator
        .generate_document_id_for_collection(None, "OrderLines")
        .await?;
    assert_eq!(id.as_deref(), Some("OrderLines/1-A"));

    // Empty names and types without a collection give no id.
    assert_eq!(
        generator
            .generate_document_id_for_collection(None, "")
            .await?,
        None
    );
    assert_eq!(
        generator
            .generate_document_id_for_type(None, &EntityType::of::<serde_json::Value>())
            .await?,
        None
    );

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn capacity_should_double() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let generator = HiLoIdGenerator::new("users", &store, None, '/');

    put_hilo(&store, "users", 64).await?;
    for _ in 0..32 {
        generator.generate_document_id().await?;
    }
    assert_eq!(hilo_max(&store, None, "users").await?, 96);

    generator.generate_document_id().await?;
    assert_eq!(hilo_max(&store, None, "users").await?, 160);

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn returns_unused_range_on_close() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    put_hilo(&store, "users", 32).await?;
    new_id(&store, &User).await?;
    new_id(&store, &User).await?;

    // Closing the store returns the unused part of the range.
    store.close().await;

    let store = db.store()?;
    assert_eq!(hilo_max(&store, None, "users").await?, 34);

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a RavenDB server"]
async fn generate_hilo_ids() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let count = 10;

    // Port of the first half: a generator of our own, from many tasks at once.
    let generator = std::sync::Arc::new(MultiDatabaseHiLoIdGenerator::new(&store));
    let tasks: Vec<_> = (0..count)
        .map(|_| {
            let generator = generator.clone();
            tokio::spawn(async move {
                let user = generator.generate_next_id_for(None, "Users").await?;
                let product = generator.generate_next_id_for(None, "Products").await?;
                Ok::<_, ravendb_client::Error>((user, product))
            })
        })
        .collect();
    let mut users = HashSet::new();
    let mut products = HashSet::new();
    for task in tasks {
        let (user, product) = task.await??;
        assert!(users.insert(user), "user {user} was generated twice");
        assert!(
            products.insert(product),
            "product {product} was generated twice"
        );
    }
    assert_eq!((users.len(), products.len()), (count, count));

    // The second half: the store's generator, by collection name, type and entity.
    let tasks: Vec<_> = (0..count)
        .map(|_| {
            let generator = generator.clone();
            let store = store.clone();
            tokio::spawn(async move {
                let hilo = store.hilo_id_generator()?;
                let users = [
                    generator.generate_next_id_for(None, "Users").await?,
                    hilo.generate_next_id_for_type(None, &EntityType::of::<User>())
                        .await?,
                    hilo.generate_next_id_for_entity(None, EntityRef::new(&User))
                        .await?,
                ];
                let products = [
                    hilo.generate_next_id_for(None, "Products").await?,
                    hilo.generate_next_id_for_entity(None, EntityRef::new(&Product))
                        .await?,
                    hilo.generate_next_id_for_type(None, &EntityType::of::<Product>())
                        .await?,
                ];
                Ok::<_, ravendb_client::Error>((users, products))
            })
        })
        .collect();
    for task in tasks {
        let (new_users, new_products) = task.await??;
        for user in new_users {
            assert!(users.insert(user), "user {user} was generated twice");
        }
        for product in new_products {
            assert!(
                products.insert(product),
                "product {product} was generated twice"
            );
        }
    }
    assert_eq!((users.len(), products.len()), (count * 4, count * 4));

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Each database has its own generators and HiLo documents.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn generators_are_per_database() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let other = db.server().create_database().await?;
    let store = db.store()?;
    let hilo = store.hilo_id_generator()?;

    let first = hilo
        .generate_document_id(None, EntityRef::new(&User))
        .await?;
    let second = hilo
        .generate_document_id(Some(db.name()), EntityRef::new(&User))
        .await?;
    let elsewhere = hilo
        .generate_document_id(Some(other.name()), EntityRef::new(&User))
        .await?;
    assert_eq!(first.as_deref(), Some("users/1-A"));
    assert_eq!(second.as_deref(), Some("users/2-A"));
    assert_eq!(elsewhere.as_deref(), Some("users/1-A"));
    assert_eq!(hilo_max(&store, Some(other.name()), "users").await?, 32);

    // Closing returns the ranges of both databases.
    store.close().await;
    let store = db.store()?;
    assert_eq!(hilo_max(&store, None, "users").await?, 2);
    assert_eq!(hilo_max(&store, Some(other.name()), "users").await?, 1);

    store.close().await;
    other.delete().await?;
    db.delete().await?;
    Ok(())
}

// The server builds the prefix from the tag and the conventions' identity-parts separator.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn uses_the_identity_parts_separator() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = DocumentStore::builder()
        .urls([db.server_url()])
        .database(db.name())
        .conventions(
            DocumentConventions::builder()
                .identity_parts_separator('-')
                .build()?,
        )
        .initialize()?;

    assert_eq!(new_id(&store, &User).await?, "users-1-A");
    assert_eq!(new_id(&store, &Product).await?, "products-1-A");
    let generator = HiLoIdGenerator::new("orders", &store, None, '.');
    assert_eq!(generator.generate_document_id().await?, "orders.1-A");

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn next_hilo_and_hilo_return_commands() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let mut next = NextHiLoCommand::new("users", 0, None, '/', 0);
    executor.execute(&mut next, None).await?;
    let range = next.into_result();
    assert_eq!(range.prefix.as_deref(), Some("users/"));
    assert_eq!((range.low, range.high), (1, 32));
    assert_eq!(range.last_size, 32);
    assert_eq!(range.server_tag.as_deref(), Some("A"));
    assert_eq!(hilo_max(&store, None, "users").await?, 32);

    let mut give_back = HiLoReturnCommand::new("users", 5, 32)?;
    executor.execute(&mut give_back, None).await?;
    assert_eq!(hilo_max(&store, None, "users").await?, 5);

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Port of "saveChanges after store dispose should throw".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn generating_ids_after_close_fails() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    new_id(&store, &User).await?;
    store.close().await;

    let error = new_id(&store, &User).await.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("document store has already been disposed"),
        "{error}"
    );

    db.delete().await?;
    Ok(())
}

#[tokio::test]
async fn a_custom_id_generator_replaces_hilo() -> TestResult {
    let store = DocumentStore::builder()
        .urls(["http://127.0.0.1:1"])
        .database("db")
        .conventions(
            DocumentConventions::builder()
                .async_document_id_generator(|_, _| async { Ok(Some("custom/1".to_owned())) })
                .build()?,
        )
        .initialize()?;
    assert_eq!(new_id(&store, &User).await?, "custom/1");
    let error = store.hilo_id_generator().unwrap_err();
    assert_eq!(
        error.to_string(),
        "Overwriting async_document_id_generator convention does not allow usage of default HiLo generator, you should use your own one."
    );

    let default = DocumentStore::builder()
        .urls(["http://127.0.0.1:1"])
        .database("db")
        .initialize()?;
    assert!(default.hilo_id_generator().is_ok());
    assert!(default.conventions().has_async_document_id_generator());
    Ok(())
}
