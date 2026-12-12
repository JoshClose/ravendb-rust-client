//! Port of `Raven.Client/Documents/Session/IncludesUtil.cs`: the ids an include path selects
//! in a document, which the session uses to tell whether everything a load asks for is
//! already in the session (C#'s `CheckIfIdAlreadyIncluded`) and which included documents are
//! missing (`RegisterMissingIncludes`).
//!
//! The path resolution follows the MIT Node.js client's `src/Documents/Session/IncludesUtil.ts`.
//! A path is a property path (`CompanyId`, `Address.CountryId`), with `[].` to step into
//! arrays (`Lines[].ProductId`) and an optional addition: a prefix, `Supplier(suppliers/)`,
//! or a suffix pattern, `Ref[{0}/details]`.

use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static PREFIX: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(\([^()]+\))$").ok());
static SUFFIX: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(\[[{0}/][^\[\]]+\])$").ok());
const COLLECTION_SEPARATOR: &str = "[].";

struct IncludePath<'a> {
    path: &'a str,
    addition: Option<String>,
    is_prefix: bool,
}

/// Port of `IncludesUtil.RequiresQuotes`: an include path with characters other than
/// letters, digits, `_` and `.` is quoted in RQL; this returns it with `'` escaped, or
/// `None` when it needs no quotes.
pub(crate) fn requires_quotes(include: &str) -> Option<String> {
    include
        .chars()
        .any(|ch| !ch.is_alphanumeric() && ch != '_' && ch != '.')
        .then(|| include.replace('\'', "\\'"))
}

/// Calls `load_id` with every id that `include` selects in `document`.
pub(crate) fn include(
    document: &Value,
    include: &str,
    identity_parts_separator: char,
    load_id: &mut dyn FnMut(&str),
) {
    if include.is_empty() || document.is_null() {
        return;
    }
    let Some(include_path) = include_path(include, identity_parts_separator) else {
        return;
    };
    for token in select_tokens(document, include_path.path) {
        execute(
            token,
            include_path.addition.as_deref(),
            &mut |value, addition| match addition {
                None => load_id(value),
                Some(addition) if include_path.is_prefix => load_id(&format!("{addition}{value}")),
                Some(addition) => load_id(&addition.replace("{0}", value)),
            },
        );
    }
}

fn include_path(include: &str, separator: char) -> Option<IncludePath<'_>> {
    let prefix_match = PREFIX.as_ref().and_then(|re| re.captures(include));
    let is_prefix = prefix_match.is_some();
    let Some(captures) =
        prefix_match.or_else(|| SUFFIX.as_ref().and_then(|re| re.captures(include)))
    else {
        return Some(IncludePath {
            path: include,
            addition: None,
            is_prefix: false,
        });
    };
    let whole = captures.get(1)?;
    let path = &include[..whole.start()];
    let addition = &whole.as_str()[1..whole.as_str().len() - 1];
    if is_prefix {
        return Some(IncludePath {
            path,
            addition: addition.ends_with(separator).then(|| addition.to_owned()),
            is_prefix: true,
        });
    }
    if !addition.starts_with(&format!("{{0}}{separator}")) {
        return None;
    }
    Some(IncludePath {
        path,
        addition: Some(addition.to_owned()),
        is_prefix: false,
    })
}

fn select_tokens<'a>(document: &'a Value, path: &str) -> Vec<&'a Value> {
    let (first, nested) = match path.split_once(COLLECTION_SEPARATOR) {
        Some((first, nested)) => (first, Some(nested)),
        None => (path, None),
    };
    let Some(result) = read_path(document, first) else {
        return Vec::new();
    };
    let Some(nested) = nested else {
        return vec![result];
    };
    match result {
        Value::Array(items) => items
            .iter()
            .flat_map(|item| {
                if item.is_object() {
                    select_tokens(item, nested)
                } else {
                    vec![item]
                }
            })
            .collect(),
        Value::Object(object) if !nested.contains(COLLECTION_SEPARATOR) => object
            .values()
            .filter(|value| value.is_object())
            .filter_map(|value| read_path(value, nested))
            .filter(|value| !value.is_array())
            .collect(),
        _ => Vec::new(),
    }
}

fn read_path<'a>(document: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = document;
    for property in path.split('.') {
        current = current.as_object()?.get(property)?;
    }
    Some(current)
}

fn execute(token: &Value, addition: Option<&str>, load_id: &mut dyn FnMut(&str, Option<&str>)) {
    let values: &[Value] = match token {
        Value::Array(items) => items,
        other => std::slice::from_ref(other),
    };
    for value in values {
        match value {
            Value::String(text) if !text.is_empty() => {
                load_id(text, addition);
                if addition.is_some() {
                    load_id(text, None);
                }
            }
            Value::Number(number) if number.is_i64() || number.is_u64() => {
                load_id(&number.to_string(), addition);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    // Ported from the Node.js client's test/Ported/IncludesUtilTest.ts (MIT).
    use super::*;
    use serde_json::json;

    fn included_ids(document: Value, path: &str) -> Vec<String> {
        included_ids_with(document, path, '/')
    }

    fn included_ids_with(document: Value, path: &str, separator: char) -> Vec<String> {
        let mut found = Vec::new();
        include(&document, path, separator, &mut |id| {
            found.push(id.to_owned())
        });
        found
    }

    #[test]
    fn prefixes() {
        let doc = json!({ "customerId": "1", "number": "abc" });
        assert_eq!(
            included_ids(doc, "customerId(customer/)"),
            ["customer/1", "1"]
        );
        // A prefix not ending with the identity parts separator yields only the raw id.
        assert_eq!(
            included_ids(json!({ "customerId": "1" }), "customerId(customer-)"),
            ["1"]
        );
        assert_eq!(
            included_ids_with(json!({ "customerId": "1" }), "customerId(customer-)", '-'),
            ["customer-1", "1"]
        );
        assert_eq!(
            included_ids(json!({ "supplierId": 5 }), "supplierId(suppliers/)"),
            ["suppliers/5"]
        );
    }

    #[test]
    fn suffixes() {
        let doc = json!({ "customerId": "1", "number": "abc" });
        assert_eq!(
            included_ids(doc, "customerId[{0}/customer]"),
            ["1/customer", "1"]
        );
        let doc = json!({ "customerId": "1" });
        assert!(included_ids(doc.clone(), "customerId[{0}-customer]").is_empty());
        assert!(included_ids(doc.clone(), "customerId[{0}]").is_empty());
        assert!(included_ids(doc.clone(), "customerId[/customer]").is_empty());
        assert_eq!(
            included_ids_with(doc, "customerId[{0}-customer]", '-'),
            ["1-customer", "1"]
        );
    }

    #[test]
    fn properties_and_arrays() {
        assert_eq!(
            included_ids(json!({ "address": { "id": "addresses/1" } }), "address.id"),
            ["addresses/1"]
        );
        assert!(included_ids(json!({ "address": null }), "address.id").is_empty());
        assert!(included_ids(json!({}), "address.id").is_empty());
        assert!(included_ids(json!({ "customerId": "" }), "customerId").is_empty());
        assert_eq!(
            included_ids(
                json!({ "supplierIds": ["suppliers/1", "suppliers/2"] }),
                "supplierIds"
            ),
            ["suppliers/1", "suppliers/2"]
        );
        assert_eq!(
            included_ids(
                json!({ "supplierIds": [["suppliers/1"], "suppliers/2"] }),
                "supplierIds"
            ),
            ["suppliers/2"]
        );
        assert_eq!(
            included_ids(
                json!({ "lines": [{ "products": ["products/1", ["products/2"]] }] }),
                "lines[].products"
            ),
            ["products/1"]
        );
        assert_eq!(
            included_ids(
                json!({ "lines": [{ "product": "products/1" }, { "product": "products/2" }] }),
                "lines[].product"
            ),
            ["products/1", "products/2"]
        );
        assert_eq!(
            included_ids(
                json!({ "orders": [
                    { "lines": [{ "product": "products/1" }, { "product": "products/2" }] },
                    { "lines": [{ "product": "products/3" }] }
                ] }),
                "orders[].lines[].product"
            ),
            ["products/1", "products/2", "products/3"]
        );
    }

    #[test]
    fn dictionaries() {
        assert_eq!(
            included_ids(
                json!({ "lines": { "first": { "product": "products/1" }, "second": { "product": "products/2" } } }),
                "lines[].product"
            ),
            ["products/1", "products/2"]
        );
        assert_eq!(
            included_ids(
                json!({ "lines": { "first": { "product": "products/1" }, "second": "products/2" } }),
                "lines[].product"
            ),
            ["products/1"]
        );
        assert_eq!(
            included_ids(
                json!({ "lines": { "first": { "product": ["products/1"] }, "second": { "product": "products/2" } } }),
                "lines[].product"
            ),
            ["products/2"]
        );
        assert!(
            included_ids(
                json!({ "lines": { "first": { "parts": [{ "product": "products/1" }] } } }),
                "lines[].parts[].product"
            )
            .is_empty()
        );
    }

    #[test]
    fn unresolved_syntax_yields_nothing() {
        let lines = json!([{ "product": "products/1" }, { "product": "products/2" }]);
        assert!(included_ids(json!({ "lines": lines.clone() }), "lines[1].product").is_empty());
        assert!(included_ids(json!({ "lines": lines.clone() }), "lines.count").is_empty());
        assert!(included_ids(json!({ "address.id": "addresses/1" }), r"address\.id").is_empty());
        assert!(included_ids(json!({ "lines": lines }), "lines[x].product").is_empty());
        assert!(included_ids(json!({ "a": "b" }), "").is_empty());
        assert!(included_ids(Value::Null, "a").is_empty());
    }
}
