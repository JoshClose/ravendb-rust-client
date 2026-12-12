//! The identity trait the session uses, implemented by `#[derive(Document)]` (ADR-0001,
//! ADR-0004).
//!
//! It replaces what the C# client finds by reflection: the identity property
//! (`DocumentConventions.FindIdentityProperty` and `GetIdentityProperty`, read and written by
//! `Identity/GenerateEntityIdOnTheClient.cs`), the collection (`GetCollectionName`) and the type
//! name written to the metadata (`GetClrTypeName`).

use crate::documents::conventions::EntityType;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// A type the session can load and store.
///
/// Derive it with `#[derive(Document)]` (re-exported as [`ravendb_client::Document`]):
///
/// ```
/// use ravendb_client::Document;
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Debug, Default, Serialize, Deserialize, Document)]
/// #[serde(rename_all = "PascalCase")]
/// struct User {
///     #[serde(default)]
///     id: Option<String>,
///     name: String,
/// }
///
/// use ravendb_client::documents::session::Document as _;
/// assert_eq!(User::DESCRIPTOR.identity_property, Some("Id"));
/// let mut user = User::default();
/// user.set_identity("users/1-A");
/// assert_eq!(user.identity(), Some("users/1-A"));
/// ```
///
/// What the derive generates:
///
/// - **The identity field**: the field marked `#[ravendb(id)]`, or else the field named `id`
///   (C#'s default `FindIdentityProperty` picks the property named `Id`). Its type must be
///   `String` or `Option<String>`; an empty value counts as no id. The session fills it from
///   `@metadata.@id` on load, writes generated ids into it, and leaves it out of the stored
///   document, as C# does. Give it `#[serde(default)]` so documents written without it still
///   deserialize. `#[ravendb(no_identity)]` on the type turns the default off. Types without
///   an identity field work too: a [`Doc`](super::Doc) handle always knows its id.
/// - **The identity field's serialized name**, from serde's `rename` and `rename_all`, so the
///   session strips the right property.
/// - **The collection**: `#[ravendb(collection = "…")]`, else whatever the conventions decide
///   (by default the pluralized type name: `User` → `Users`).
/// - **The type name** for `Raven-Rust-Type`: `module_path!()::TypeName` (stable across compiler
///   versions, unlike [`std::any::type_name`]), or `#[ravendb(type_name = "…")]`.
/// - **Unknown-field preservation**: properties of a stored document that the type doesn't have
///   are kept on save, as C#'s `PreserveDocumentPropertiesNotFoundOnModel` does.
///   `#[ravendb(preserve_unknown_fields = false)]` turns it off for the type, which makes loads
///   about 20 % cheaper.
///
/// # Without the derive
///
/// Every item has a default, so `impl Document for MyType {}` is enough for a type that serde
/// can (de)serialize: it has no identity field, its collection comes from the conventions and
/// its type name from [`std::any::type_name`]. Such entities are stored with explicit ids or
/// HiLo ids, and the handle knows the id. `serde_json::Value` implements the trait as a
/// dynamic document (C#'s `dynamic` objects): its `Id` property is the identity when the
/// conventions' `add_id_field_to_dynamic_objects` is on.
///
/// # Mistakes the derive rejects
///
/// An identity field that isn't a string:
///
/// ```compile_fail
/// # use serde::{Deserialize, Serialize};
/// #[derive(Serialize, Deserialize, ravendb_client::Document)]
/// struct Order {
///     id: u64,
/// }
/// ```
///
/// Two identity fields, or an attribute the derive doesn't know:
///
/// ```compile_fail
/// # use serde::{Deserialize, Serialize};
/// #[derive(Serialize, Deserialize, ravendb_client::Document)]
/// struct Order {
///     #[ravendb(id)]
///     key: String,
///     #[ravendb(id)]
///     other_key: String,
/// }
/// ```
///
/// ```compile_fail
/// # use serde::{Deserialize, Serialize};
/// #[derive(Serialize, Deserialize, ravendb_client::Document)]
/// #[ravendb(colection = "Orders")]
/// struct Order {
///     id: String,
/// }
/// ```
///
/// An empty collection name:
///
/// ```compile_fail
/// # use serde::{Deserialize, Serialize};
/// #[derive(Serialize, Deserialize, ravendb_client::Document)]
/// #[ravendb(collection = "")]
/// struct Order {
///     id: String,
/// }
/// ```
pub trait Document: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// What the session needs to know about the type besides its id.
    const DESCRIPTOR: DocumentDescriptor = DocumentDescriptor::new();

    /// The id stored in the entity's identity field, if it has one and it isn't empty (C#'s
    /// `GenerateEntityIdOnTheClient.TryGetIdFromInstance`).
    fn identity(&self) -> Option<&str> {
        None
    }

    /// Writes `id` into the entity's identity field; does nothing for types without one (C#'s
    /// `GenerateEntityIdOnTheClient.TrySetIdentity`).
    fn set_identity(&mut self, id: &str) {
        let _ = id;
    }
}

/// What the session knows about a [`Document`] type besides its id: what
/// `#[derive(Document)]` reads from the type and its attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct DocumentDescriptor {
    /// The collection from `#[ravendb(collection = "…")]`; `None` lets the conventions decide.
    pub collection: Option<&'static str>,
    /// The serialized name of the identity field, which the session leaves out of stored
    /// documents. `None` when the type has no identity field (or doesn't serialize it).
    pub identity_property: Option<&'static str>,
    /// The type name for `Raven-Rust-Type`; `None` uses [`std::any::type_name`].
    pub type_name: Option<&'static str>,
    /// Whether properties the type doesn't have are kept when a loaded document is saved
    /// (default true; the conventions' `preserve_document_properties_not_found_on_model` must
    /// be on too).
    pub preserve_unknown_fields: bool,
    /// Whether this is a dynamic document (`serde_json::Value`), whose `Id` property is
    /// handled by the conventions' `add_id_field_to_dynamic_objects`.
    pub dynamic: bool,
}

impl DocumentDescriptor {
    /// The defaults: no collection override, no identity field, the std type name, unknown
    /// fields preserved.
    pub const fn new() -> Self {
        Self {
            collection: None,
            identity_property: None,
            type_name: None,
            preserve_unknown_fields: true,
            dynamic: false,
        }
    }

    /// Sets [`collection`](Self::collection).
    pub const fn collection(mut self, collection: &'static str) -> Self {
        self.collection = Some(collection);
        self
    }

    /// Sets [`identity_property`](Self::identity_property).
    pub const fn identity_property(mut self, name: &'static str) -> Self {
        self.identity_property = Some(name);
        self
    }

    /// Sets [`type_name`](Self::type_name).
    pub const fn type_name(mut self, name: &'static str) -> Self {
        self.type_name = Some(name);
        self
    }

    /// Sets [`preserve_unknown_fields`](Self::preserve_unknown_fields).
    pub const fn preserve_unknown_fields(mut self, preserve: bool) -> Self {
        self.preserve_unknown_fields = preserve;
        self
    }

    /// Sets [`dynamic`](Self::dynamic).
    pub const fn dynamic(mut self, dynamic: bool) -> Self {
        self.dynamic = dynamic;
        self
    }
}

impl Default for DocumentDescriptor {
    fn default() -> Self {
        Self::new()
    }
}

/// C#'s dynamic objects: the `Id` property is the identity when
/// `AddIdFieldToDynamicObjects` is on (the session checks the convention).
impl Document for serde_json::Value {
    const DESCRIPTOR: DocumentDescriptor = DocumentDescriptor::new()
        .identity_property("Id")
        .dynamic(true);

    fn identity(&self) -> Option<&str> {
        self.get("Id")
            .and_then(serde_json::Value::as_str)
            .filter(|id| !id.is_empty())
    }

    fn set_identity(&mut self, id: &str) {
        if let Some(object) = self.as_object_mut() {
            object.insert("Id".to_owned(), serde_json::Value::String(id.to_owned()));
        }
    }
}

/// The [`EntityType`] of a document type, with what the derive says about it.
pub(crate) fn entity_type_of<T: Document>() -> EntityType {
    EntityType::of::<T>().with_document(T::DESCRIPTOR.collection, T::DESCRIPTOR.type_name)
}

/// The identity field types `#[derive(Document)]` supports. Not part of the public API.
#[doc(hidden)]
pub trait IdentityField {
    /// The id, if set and not empty.
    fn identity(&self) -> Option<&str>;
    /// Stores the id.
    fn set_identity(&mut self, id: &str);
}

impl IdentityField for String {
    fn identity(&self) -> Option<&str> {
        (!self.is_empty()).then_some(self.as_str())
    }

    fn set_identity(&mut self, id: &str) {
        id.clone_into(self);
    }
}

impl IdentityField for Option<String> {
    fn identity(&self) -> Option<&str> {
        self.as_deref().filter(|id| !id.is_empty())
    }

    fn set_identity(&mut self, id: &str) {
        *self = Some(id.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Default, Serialize, Deserialize, crate::Document)]
    #[serde(rename_all = "PascalCase")]
    struct User {
        #[serde(default)]
        id: Option<String>,
        first_name: String,
    }

    #[derive(Debug, Default, Serialize, Deserialize, crate::Document)]
    #[serde(rename_all = "camelCase")]
    #[ravendb(collection = "Clients", preserve_unknown_fields = false)]
    struct Customer {
        #[ravendb(id)]
        #[serde(rename = "key")]
        customer_key: String,
        full_name: String,
    }

    #[derive(Debug, Default, Serialize, Deserialize, crate::Document)]
    #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
    struct Shouting {
        #[ravendb(id)]
        document_id: String,
    }

    #[derive(Debug, Default, Serialize, Deserialize, crate::Document)]
    #[ravendb(no_identity, type_name = "app::Plain")]
    struct Plain {
        id: u64,
    }

    #[derive(Debug, Serialize, Deserialize, crate::Document)]
    #[serde(tag = "Kind")]
    enum Shape {
        Circle { radius: f64 },
        Square { side: f64 },
    }

    #[derive(Debug, Default, Serialize, Deserialize, crate::Document)]
    struct Generic<T: Send + Sync + 'static> {
        #[serde(default)]
        id: String,
        value: T,
    }

    struct NoDerive;

    #[test]
    fn the_derive_reads_the_identity_field_and_its_serialized_name() {
        assert_eq!(User::DESCRIPTOR.identity_property, Some("Id"));
        assert_eq!(User::DESCRIPTOR.collection, None);
        const {
            assert!(User::DESCRIPTOR.preserve_unknown_fields);
        }
        assert_eq!(
            User::DESCRIPTOR.type_name,
            Some(concat!(module_path!(), "::User"))
        );
        assert_eq!(
            User::DESCRIPTOR.type_name.unwrap(),
            std::any::type_name::<User>()
        );
        let mut user = User::default();
        assert_eq!(user.identity(), None);
        user.set_identity("users/1");
        assert_eq!(user.id.as_deref(), Some("users/1"));
        assert_eq!(user.identity(), Some("users/1"));
        user.id = Some(String::new());
        assert_eq!(user.identity(), None, "an empty id is no id");
    }

    #[test]
    fn attributes_override_the_defaults() {
        assert_eq!(Customer::DESCRIPTOR.identity_property, Some("key"));
        assert_eq!(Customer::DESCRIPTOR.collection, Some("Clients"));
        const {
            assert!(!Customer::DESCRIPTOR.preserve_unknown_fields);
        }
        let mut customer = Customer::default();
        customer.set_identity("clients/7");
        assert_eq!(customer.customer_key, "clients/7");
        assert_eq!(Shouting::DESCRIPTOR.identity_property, Some("DOCUMENT_ID"));

        assert_eq!(Plain::DESCRIPTOR.identity_property, None);
        assert_eq!(Plain::DESCRIPTOR.type_name, Some("app::Plain"));
        let mut plain = Plain { id: 3 };
        plain.set_identity("plains/1");
        assert_eq!(plain.id, 3);
        assert_eq!(plain.identity(), None);

        assert_eq!(Shape::DESCRIPTOR.identity_property, None);
        let _ = Shape::Circle { radius: 1.0 };
        let _ = Shape::Square { side: 1.0 };

        assert_eq!(Generic::<u32>::DESCRIPTOR.identity_property, Some("id"));
        let mut generic = Generic::<u32>::default();
        generic.set_identity("generics/1");
        assert_eq!(generic.identity(), Some("generics/1"));
        assert_eq!(generic.value, 0);
    }

    #[test]
    fn entity_types_carry_the_derive_attributes() {
        let customer = entity_type_of::<Customer>();
        assert_eq!(customer.document_collection(), Some("Clients"));
        assert!(customer.is::<Customer>());
        let _ = NoDerive;
    }

    #[test]
    fn values_are_dynamic_documents() {
        let mut value = serde_json::json!({ "Name": "John" });
        const {
            assert!(serde_json::Value::DESCRIPTOR.dynamic);
        }
        assert_eq!(value.identity(), None);
        value.set_identity("people/1");
        assert_eq!(value.identity(), Some("people/1"));
        let mut not_an_object = serde_json::json!(3);
        not_an_object.set_identity("x");
        assert_eq!(not_an_object, serde_json::json!(3));
    }
}
