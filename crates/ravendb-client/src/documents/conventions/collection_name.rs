//! Port of `DocumentConventions.DefaultGetCollectionName` and
//! `DefaultTransformCollectionNameToDocumentIdPrefix`, working from Rust type names.
//!
//! C# pluralizes `Type.Name`; this port pluralizes the last path segment of
//! [`std::any::type_name`], so `my_app::models::User` gives `Users` as `MyApp.Models.User`
//! does in C#. Generic types follow C#'s rule: the pluralized type name, then `Of` and the
//! collection name of each argument (`Box<User>` gives `BoxesOfUsers`).
//!
//! Where C# has no counterpart, the Rust types map as follows:
//!
//! - References (`&T`, `&mut T`) use the collection of `T`.
//! - `serde_json::Value` and `serde_json::Map` have no collection, like C#'s `object`.
//! - Closures, async blocks, tuples, arrays, slices, pointers and function pointers have no
//!   collection, like C#'s compiler-generated (anonymous) types.
//! - Trait objects (`dyn Trait`) are an error, like C#'s interfaces.

use super::casing::{is_upper, str_to_lower_invariant};
use super::inflector::pluralize;
use crate::exceptions::{Error, Result};

/// Port of `DefaultGetCollectionName(Type)` for a type name from [`std::any::type_name`].
pub(crate) fn default_collection_name(type_name: &str) -> Result<Option<String>> {
    let name = strip_references(type_name.trim());
    if name.starts_with("dyn ") {
        return Err(Error::invalid_operation(format!(
            "Cannot find collection name for trait object {name}, only concrete types are supported. Did you forget to customize find_collection_name in the conventions?"
        )));
    }
    if has_no_collection(name) {
        return Ok(None);
    }
    let Some((path, arguments)) = split_generics(name) else {
        return Ok(Some(pluralize(last_segment(name))));
    };
    let mut result = pluralize(last_segment(path));
    for argument in split_arguments(arguments) {
        result.push_str("Of");
        // C# appends a null collection name as nothing.
        if let Some(collection) = default_collection_name(argument)? {
            result.push_str(&collection);
        }
    }
    Ok(Some(result))
}

/// Port of `DefaultTransformCollectionNameToDocumentIdPrefix`: a name with at most one
/// capital letter is lower-cased (`Users` → `users`); others are kept (`OrderLines`).
pub(crate) fn default_document_id_prefix(collection_name: &str) -> String {
    // C# counts with char.IsUpper and lowers with ToLowerInvariant.
    let upper = collection_name.chars().filter(|&c| is_upper(c)).count();
    if upper <= 1 {
        str_to_lower_invariant(collection_name)
    } else {
        collection_name.to_owned()
    }
}

fn strip_references(mut name: &str) -> &str {
    while let Some(rest) = name.strip_prefix('&') {
        name = rest.strip_prefix("mut ").unwrap_or(rest).trim_start();
    }
    name
}

fn has_no_collection(name: &str) -> bool {
    let value = std::any::type_name::<serde_json::Value>();
    let map = std::any::type_name::<serde_json::Map<String, serde_json::Value>>();
    name == value
        || name == map
        || name.contains("{{")
        || name.starts_with(['(', '[', '*', '<', '!'])
        || name.starts_with("fn(")
        || name.starts_with("unsafe ")
        || name.starts_with("extern ")
        || name.starts_with("impl ")
}

fn last_segment(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// `Pair<A, B>` → `("Pair", "A, B")`, or `None` for a type without generic arguments.
fn split_generics(name: &str) -> Option<(&str, &str)> {
    let open = name.find('<')?;
    let arguments = name[open + 1..].strip_suffix('>')?;
    Some((&name[..open], arguments))
}

/// Splits generic arguments at the commas that aren't nested in brackets.
fn split_arguments(arguments: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    let mut previous = ' ';
    for (i, c) in arguments.char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            // The `>` of a function pointer's `->` doesn't close anything.
            '>' if previous == '-' => {}
            '>' | ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(arguments[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
        previous = c;
    }
    parts.push(arguments[start..].trim());
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::conventions::EntityType;
    use serde_json::Value;

    mod fixtures {
        pub struct User;
        pub struct Person;
        pub struct Category;
        pub struct Child;
        pub struct Mouse;
        pub struct Status;
        pub struct Matrix;
        pub struct OrderLine;
        pub struct Box<T>(#[allow(dead_code)] T);
        pub struct Pair<T1, T2>(#[allow(dead_code)] T1, #[allow(dead_code)] T2);
        pub mod outer {
            pub struct Inner;
        }
        pub trait Shape {}
    }
    use fixtures::*;

    fn name_of<T: ?Sized + 'static>() -> Result<Option<String>> {
        default_collection_name(EntityType::of::<T>().name())
    }

    fn closure_type<F: 'static>(_: F) -> EntityType {
        EntityType::of::<F>()
    }

    /// `tests/fixtures/conventions/collection_names.json` holds what RavenDB.Client 6.2.24
    /// names the same types in C# (generated by `tools/fixture-generator`).
    #[test]
    fn matches_the_csharp_collection_names() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/conventions/collection_names.json"
        );
        let cases: Vec<Value> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let mut checked = 0;
        for case in &cases {
            let csharp = case["type"].as_str().unwrap();
            let rust = match csharp {
                "User" => name_of::<User>(),
                "Person" => name_of::<Person>(),
                "Category" => name_of::<Category>(),
                "Child" => name_of::<Child>(),
                "Mouse" => name_of::<Mouse>(),
                "Status" => name_of::<Status>(),
                "Matrix" => name_of::<Matrix>(),
                "OrderLine" => name_of::<OrderLine>(),
                "Box<User>" => name_of::<Box<User>>(),
                "Box<Box<Category>>" => name_of::<Box<Box<Category>>>(),
                "Pair<User, Person>" => name_of::<Pair<User, Person>>(),
                "Pair<Box<Child>, Mouse>" => name_of::<Pair<Box<Child>, Mouse>>(),
                "Outer.Inner" => name_of::<outer::Inner>(),
                "object" => name_of::<Value>(),
                "anonymous" => default_collection_name(closure_type(|| ()).name()),
                "interface" => name_of::<dyn Shape>(),
                // Rust has no abstract classes.
                "abstract" => continue,
                other => panic!("no Rust type for {other}"),
            };
            if case.get("error").is_some() {
                assert!(
                    matches!(rust, Err(Error::InvalidOperation { ref message }) if message.starts_with("Cannot find collection name for trait object dyn ")),
                    "{csharp}: {rust:?}"
                );
            } else {
                assert_eq!(
                    rust.unwrap().as_deref(),
                    case["collection"].as_str(),
                    "{csharp}"
                );
            }
            checked += 1;
        }
        assert_eq!(checked, cases.len() - 1);
    }

    #[test]
    fn rust_only_types() {
        assert_eq!(name_of::<&User>().unwrap().as_deref(), Some("Users"));
        assert_eq!(name_of::<&mut Person>().unwrap().as_deref(), Some("People"));
        assert_eq!(
            name_of::<Vec<Category>>().unwrap().as_deref(),
            Some("VecsOfCategories")
        );
        assert_eq!(name_of::<String>().unwrap().as_deref(), Some("Strings"));
        assert_eq!(name_of::<Box<Value>>().unwrap().as_deref(), Some("BoxesOf"));
        assert_eq!(
            name_of::<Pair<fn(User) -> Person, Mouse>>()
                .unwrap()
                .as_deref(),
            Some("PairsOfOfMice")
        );
        assert_eq!(name_of::<serde_json::Map<String, Value>>().unwrap(), None);
        assert_eq!(name_of::<(User, Person)>().unwrap(), None);
        assert_eq!(name_of::<[User; 2]>().unwrap(), None);
        assert_eq!(name_of::<[User]>().unwrap(), None);
        assert_eq!(name_of::<*const User>().unwrap(), None);
        assert_eq!(name_of::<fn() -> User>().unwrap(), None);
        assert!(name_of::<std::boxed::Box<dyn Shape>>().is_err());
        assert!(name_of::<dyn Shape + Send>().is_err());
    }

    /// `tests/fixtures/conventions/document_id_prefix.json` holds C#'s
    /// `DefaultTransformCollectionNameToDocumentIdPrefix` for the inflector words and their
    /// plurals.
    #[test]
    fn matches_the_csharp_document_id_prefixes() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/conventions/document_id_prefix.json"
        );
        let cases: Vec<Value> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(cases.len() > 200);
        for case in cases {
            let collection = case["collection"].as_str().unwrap();
            assert_eq!(
                default_document_id_prefix(collection),
                case["prefix"].as_str().unwrap(),
                "{collection:?}"
            );
        }
    }
}
