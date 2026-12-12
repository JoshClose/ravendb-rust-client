//! Port of `Raven.Client/Documents/Identity/GenerateEntityIdOnTheClient.cs`: reads, generates
//! and writes the ids of entities. The identity property C# finds by reflection is the field
//! `#[derive(Document)]` picked ([`Document::identity`], [`Document::set_identity`]).

use crate::documents::conventions::{DocumentConventions, EntityRef, EntityType};
use crate::documents::session::Document;
use crate::exceptions::{Error, Result};

/// Port of `GenerateEntityIdOnTheClient`: the session's helper for entity ids, bound to a
/// database's conventions.
///
/// ```
/// use ravendb_client::Document;
/// use ravendb_client::DocumentConventions;
/// use ravendb_client::documents::identity::GenerateEntityIdOnTheClient;
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Serialize, Deserialize, Document)]
/// struct User {
///     #[serde(default)]
///     id: Option<String>,
/// }
///
/// let ids = GenerateEntityIdOnTheClient::new(DocumentConventions::default(), "Northwind");
/// let mut user = User { id: None };
/// assert_eq!(ids.try_get_id_from_instance(&user), None);
/// ids.try_set_identity(&mut user, "users/1-A");
/// assert_eq!(ids.try_get_id_from_instance(&user).as_deref(), Some("users/1-A"));
/// ```
#[derive(Debug, Clone)]
pub struct GenerateEntityIdOnTheClient {
    conventions: DocumentConventions,
    database: String,
}

impl GenerateEntityIdOnTheClient {
    /// Ids for entities of `database`, generated with the conventions' id generator.
    pub fn new(conventions: DocumentConventions, database: impl Into<String>) -> Self {
        Self {
            conventions,
            database: database.into(),
        }
    }

    fn uses_identity<T: Document>(&self) -> bool {
        !T::DESCRIPTOR.dynamic || self.conventions.add_id_field_to_dynamic_objects()
    }

    /// Port of `TryGetIdFromInstance`: the id in the entity's identity field, if it has one
    /// and it isn't empty.
    pub fn try_get_id_from_instance<T: Document>(&self, entity: &T) -> Option<String> {
        if !self.uses_identity::<T>() {
            return None;
        }
        entity.identity().map(str::to_owned)
    }

    /// Port of `TrySetIdentity`: writes `id` into the entity's identity field, if it has one.
    pub fn try_set_identity<T: Document>(&self, entity: &mut T, id: &str) {
        if self.uses_identity::<T>() {
            entity.set_identity(id);
        }
    }

    /// Port of `GenerateDocumentIdForStorageAsync`: the entity's id, generated with the
    /// conventions' id generator (HiLo by default) when its identity field is empty, and
    /// written back into the field.
    ///
    /// `Ok(None)` means the entity gets no id from the client (its type has no collection,
    /// like a `serde_json::Value`); the server generates one. Ids starting with `/` are
    /// rejected, as in C#.
    pub async fn generate_document_id_for_storage<T: Document>(
        &self,
        entity: &mut T,
    ) -> Result<Option<String>> {
        if let Some(id) = self.try_get_id_from_instance(entity) {
            return check_id(id).map(Some);
        }
        let entity_type =
            EntityType::of::<T>().with_document(T::DESCRIPTOR.collection, T::DESCRIPTOR.type_name);
        let generated = self
            .conventions
            .generate_document_id(&self.database, EntityRef::with_type(&*entity, entity_type))
            .await?;
        let Some(id) = generated else {
            return Ok(None);
        };
        let id = check_id(id)?;
        self.try_set_identity(entity, &id);
        Ok(Some(id))
    }
}

/// Port of the check in `GetOrGenerateDocumentIdAsync`.
fn check_id(id: String) -> Result<String> {
    if id.starts_with('/') {
        return Err(Error::invalid_operation(format!(
            "Cannot use value '{id}' as a document id because it begins with a '/'"
        )));
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    #[derive(Serialize, Deserialize, crate::Document)]
    struct Item {
        #[serde(default)]
        id: String,
    }

    #[tokio::test]
    async fn ids_come_from_the_entity_or_the_generator() {
        let conventions = DocumentConventions::builder()
            .async_document_id_generator(|_, entity| {
                let name = entity.entity_type().short_name().to_owned();
                async move { Ok(Some(format!("{name}/7"))) }
            })
            .build()
            .expect("valid");
        let ids = GenerateEntityIdOnTheClient::new(conventions, "db");

        let mut item = Item { id: String::new() };
        let id = ids
            .generate_document_id_for_storage(&mut item)
            .await
            .expect("generated");
        assert_eq!(id.as_deref(), Some("Item/7"));
        assert_eq!(item.id, "Item/7");

        let mut item = Item {
            id: "items/1".to_owned(),
        };
        let id = ids
            .generate_document_id_for_storage(&mut item)
            .await
            .expect("kept");
        assert_eq!(id.as_deref(), Some("items/1"));

        let mut item = Item {
            id: "/items/1".to_owned(),
        };
        let error = ids
            .generate_document_id_for_storage(&mut item)
            .await
            .expect_err("leading slash");
        assert!(error.to_string().contains("begins with a '/'"));
    }

    #[test]
    fn dynamic_documents_follow_the_convention() {
        let mut value = json!({ "Id": "people/1" });
        let on = GenerateEntityIdOnTheClient::new(DocumentConventions::default(), "db");
        assert_eq!(
            on.try_get_id_from_instance(&value).as_deref(),
            Some("people/1")
        );
        let off = GenerateEntityIdOnTheClient::new(
            DocumentConventions::builder()
                .add_id_field_to_dynamic_objects(false)
                .build()
                .expect("valid"),
            "db",
        );
        assert_eq!(off.try_get_id_from_instance(&value), None);
        off.try_set_identity(&mut value, "people/2");
        assert_eq!(value["Id"], "people/1");
        on.try_set_identity(&mut value, "people/2");
        assert_eq!(value["Id"], "people/2");
    }
}
