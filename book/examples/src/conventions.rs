//! Samples for the "Conventions" page (`book/src/client-api/conventions.md`).

// ANCHOR: build
use ravendb_client::prelude::*;
use std::time::Duration;

/// Conventions for a store: start from the C# defaults and change what you need.
pub fn build_conventions() -> Result<DocumentConventions> {
    DocumentConventions::builder()
        .max_number_of_requests_per_session(50)
        .request_timeout(Duration::from_secs(30))
        .build()
}

/// A store that uses them. The store keeps the conventions as they were built.
pub fn store_with_conventions(url: &str, database: &str) -> Result<DocumentStore> {
    DocumentStore::builder()
        .urls([url])
        .database(database)
        .conventions(build_conventions()?)
        .initialize()
}
// ANCHOR_END: build

// ANCHOR: session_defaults
use ravendb_client::documents::conventions::SessionPatchBehavior;
use ravendb_client::documents::session::OptimisticConcurrencyMode;

/// Sessions check every document they read or write for concurrent changes, and patch with
/// JavaScript.
pub fn session_defaults() -> Result<DocumentConventions> {
    DocumentConventions::builder()
        .optimistic_concurrency_mode(OptimisticConcurrencyMode::WritesAndReads)
        .session_patch_behavior(SessionPatchBehavior::JavaScript)
        .build()
}
// ANCHOR_END: session_defaults

// ANCHOR: collection_names
use ravendb_client::documents::conventions::EntityType;

pub struct Customer;
pub struct Category;

/// `Customer` documents go to the `Clients` collection; every other type keeps the default.
pub fn collection_conventions() -> Result<DocumentConventions> {
    DocumentConventions::builder()
        .find_collection_name(|entity_type: &EntityType| {
            entity_type.is::<Customer>().then(|| "Clients".to_owned())
        })
        .build()
}

/// The collection and id prefix of a type under these conventions.
pub fn collection_and_prefix(
    conventions: &DocumentConventions,
    entity_type: &EntityType,
) -> Result<Option<(String, String)>> {
    let Some(collection) = conventions.collection_name(entity_type)? else {
        return Ok(None);
    };
    let prefix = conventions.transform_type_collection_name_to_document_id_prefix(&collection);
    Ok(Some((collection, prefix)))
}
// ANCHOR_END: collection_names

// ANCHOR: hilo
use ravendb_client::documents::conventions::EntityRef;

pub struct Order;

/// Asks the store for the id of a new `Order` in `database`, and for a bare number from the
/// same range.
pub async fn new_order_ids(store: &DocumentStore, database: &str) -> Result<(String, i64)> {
    // What a session does for a new entity: "orders/1-A", "orders/2-A", …
    // (`None` would mean the type has no collection.)
    let id = store
        .conventions()
        .generate_document_id(database, EntityRef::new(&Order))
        .await?
        .unwrap_or_default();

    // The next number of the `Orders` range, for ids you build yourself.
    let number = store
        .hilo_id_generator()?
        .generate_next_id_for(Some(database), "Orders")
        .await?;
    Ok((id, number))
}
// ANCHOR_END: hilo

// ANCHOR: id_conventions
pub struct User {
    pub email: String,
}

/// `User` documents are identified by their e-mail address; other types use HiLo.
pub fn id_conventions() -> Result<DocumentConventions> {
    DocumentConventions::builder()
        .register_id_convention(|_database: &str, user: &User| {
            // Take what the id needs before the future: it can't borrow the entity.
            let id = format!("users/{}", user.email.to_lowercase());
            async move { Ok(id) }
        })
        .build()
}
// ANCHOR_END: id_conventions

// ANCHOR: dotnet_interop
pub struct Product;

/// Documents of `Product` carry the .NET type a C# application loads them as.
pub fn shared_with_dotnet() -> Result<DocumentConventions> {
    DocumentConventions::builder()
        .clr_type_name::<Product>("Northwind.Models.Product, Northwind")
        .build()
}
// ANCHOR_END: dotnet_interop

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn building_conventions() {
        let conventions = build_conventions().unwrap();
        assert_eq!(conventions.max_number_of_requests_per_session(), 50);
        let store = store_with_conventions("http://localhost:8080", "Northwind").unwrap();
        assert_eq!(store.conventions().max_number_of_requests_per_session(), 50);
    }

    #[test]
    fn session_defaults_are_kept() {
        let conventions = session_defaults().unwrap();
        assert_eq!(
            conventions.optimistic_concurrency_mode(),
            OptimisticConcurrencyMode::WritesAndReads
        );
        assert_eq!(
            conventions.session_patch_behavior(),
            SessionPatchBehavior::JavaScript
        );
    }

    #[test]
    fn collection_names_and_prefixes() {
        let conventions = collection_conventions().unwrap();
        assert_eq!(
            collection_and_prefix(&conventions, &EntityType::of::<Customer>()).unwrap(),
            Some(("Clients".to_owned(), "clients".to_owned()))
        );
        assert_eq!(
            collection_and_prefix(&conventions, &EntityType::of::<Category>()).unwrap(),
            Some(("Categories".to_owned(), "categories".to_owned()))
        );
        assert_eq!(
            collection_and_prefix(&conventions, &EntityType::of::<serde_json::Value>()).unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn id_conventions_decide_ids() {
        let conventions = id_conventions().unwrap();
        let user = User {
            email: "John@Example.com".to_owned(),
        };
        let id = conventions
            .generate_document_id("Northwind", EntityRef::new(&user))
            .await
            .unwrap();
        assert_eq!(id.as_deref(), Some("users/john@example.com"));
    }

    #[test]
    fn dotnet_type_names() {
        let conventions = shared_with_dotnet().unwrap();
        assert_eq!(
            conventions.type_name_metadata(&EntityType::of::<Product>()),
            Some((
                "Raven-Clr-Type",
                "Northwind.Models.Product, Northwind".to_owned()
            ))
        );
        let (key, _) = conventions
            .type_name_metadata(&EntityType::of::<Order>())
            .unwrap();
        assert_eq!(key, "Raven-Rust-Type");
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn hilo_ids() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;

        let (id, number) = new_order_ids(&store, db.name()).await?;
        assert_eq!(id, "orders/1-A");
        assert_eq!(number, 2);

        store.close().await;
        db.delete().await?;
        Ok(())
    }
}
