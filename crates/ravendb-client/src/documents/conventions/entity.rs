//! The Rust stand-ins for the `System.Type` and `object` that C#'s conventions receive.

use std::any::{Any, TypeId};
use std::fmt;

/// A Rust type as the conventions see it: its [`TypeId`] and its name from
/// [`std::any::type_name`] (C#'s `System.Type`).
///
/// ```
/// use ravendb_client::documents::conventions::EntityType;
///
/// struct User;
/// let user = EntityType::of::<User>();
/// assert!(user.name().ends_with("::User"));
/// assert_eq!(user.short_name(), "User");
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct EntityType {
    id: TypeId,
    name: &'static str,
    collection: Option<&'static str>,
    document_type_name: Option<&'static str>,
}

impl EntityType {
    /// The entity type of `T`.
    pub fn of<T: ?Sized + Any>() -> Self {
        Self {
            id: TypeId::of::<T>(),
            name: std::any::type_name::<T>(),
            collection: None,
            document_type_name: None,
        }
    }

    /// This type with what `#[derive(Document)]` says about it: the collection from
    /// `#[ravendb(collection = "…")]` and the type name for `Raven-Rust-Type`.
    pub(crate) fn with_document(
        mut self,
        collection: Option<&'static str>,
        document_type_name: Option<&'static str>,
    ) -> Self {
        self.collection = collection;
        self.document_type_name = document_type_name;
        self
    }

    /// The collection set with `#[ravendb(collection = "…")]` on a `#[derive(Document)]`
    /// type. [`DocumentConventions::collection_name`](super::DocumentConventions::collection_name)
    /// uses it when its `find_collection_name` closure doesn't decide.
    pub fn document_collection(&self) -> Option<&'static str> {
        self.collection
    }

    /// The type name `#[derive(Document)]` generated for `Raven-Rust-Type`
    /// (`module_path!()::TypeName`, or `#[ravendb(type_name = "…")]`).
    pub fn document_type_name(&self) -> Option<&'static str> {
        self.document_type_name
    }

    /// The type's [`TypeId`].
    pub fn id(&self) -> TypeId {
        self.id
    }

    /// The full name from [`std::any::type_name`], such as `my_app::models::User`. The
    /// standard library doesn't promise this text stays the same between compiler versions.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The last path segment of the name without generic arguments (`User` for
    /// `my_app::models::User`, `Vec` for `alloc::vec::Vec<my_app::User>`).
    pub fn short_name(&self) -> &'static str {
        short_name(self.name)
    }

    /// Whether this is `T`.
    pub fn is<T: ?Sized + Any>(&self) -> bool {
        self.id == TypeId::of::<T>()
    }
}

impl fmt::Debug for EntityType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("EntityType").field(&self.name).finish()
    }
}

/// The last path segment of a type name, without generic arguments.
pub(crate) fn short_name(name: &str) -> &str {
    let path = name.split('<').next().unwrap_or(name);
    path.rsplit("::").next().unwrap_or(path)
}

/// A borrowed entity with its type: what id conventions and the HiLo generators receive
/// (C#'s `object entity`). Entities must be `Send + Sync`, so futures that hold one can move
/// between threads.
///
/// ```
/// use ravendb_client::documents::conventions::EntityRef;
///
/// struct User { name: String }
/// let user = User { name: "John".into() };
/// let entity = EntityRef::new(&user);
/// assert_eq!(entity.entity_type().short_name(), "User");
/// assert_eq!(entity.downcast_ref::<User>().map(|u| u.name.as_str()), Some("John"));
/// ```
#[derive(Clone, Copy)]
pub struct EntityRef<'a> {
    value: &'a (dyn Any + Send + Sync),
    entity_type: EntityType,
}

impl<'a> EntityRef<'a> {
    /// Wraps `value`.
    pub fn new<T: Any + Send + Sync>(value: &'a T) -> Self {
        Self {
            value,
            entity_type: EntityType::of::<T>(),
        }
    }

    /// Wraps `value`, whose type is `entity_type` (the session passes the type with what
    /// `#[derive(Document)]` says about it).
    pub(crate) fn with_type<T: Any + Send + Sync>(value: &'a T, entity_type: EntityType) -> Self {
        debug_assert!(entity_type.is::<T>());
        Self { value, entity_type }
    }

    /// Wraps a type-erased entity whose type is `entity_type` (the session's tracked
    /// entities).
    pub(crate) fn from_any(value: &'a (dyn Any + Send + Sync), entity_type: EntityType) -> Self {
        Self { value, entity_type }
    }

    /// The entity's type.
    pub fn entity_type(&self) -> &EntityType {
        &self.entity_type
    }

    /// The entity as a `T`, if it is one.
    pub fn downcast_ref<T: Any>(&self) -> Option<&'a T> {
        self.value.downcast_ref()
    }
}

impl fmt::Debug for EntityRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("EntityRef")
            .field(&self.entity_type.name)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names_drop_the_path_and_generics() {
        assert_eq!(short_name("app::models::User"), "User");
        assert_eq!(short_name("User"), "User");
        assert_eq!(short_name("alloc::vec::Vec<app::User>"), "Vec");
        assert!(EntityType::of::<String>().is::<String>());
        assert!(!EntityType::of::<String>().is::<str>());
    }
}
