//! Port of the string parts of `Raven.Client/Documents/Indexes/IndexDefinitionHelper.cs`
//! (`DetectStaticIndexType`, `DetectStaticIndexSourceType`, `GetQuerySource`) and of
//! `StringExtensions.IsIdentifier` and `EscapeString`, which they use.
//!
//! Not ported: the LINQ-expression-to-source translation (`PruneToFailureLinqQueryAsString…`,
//! `ValidateReduce`), which needs expression trees (ADR-0003).

use super::{IndexSourceType, IndexType};
use crate::exceptions::{Error, Result};
use regex::Regex;
use std::sync::LazyLock;

static COMMENTS_STRIPPER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)\s+|/\*[\s\S]*?\*/|//.*$").expect("valid regex"));

static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("valid regex"));

/// Port of `DetectStaticIndexSourceType`: what a map reads, from how it starts.
///
/// Maps starting with `timeSeries` or `counters` (in any case), or `from x in timeSeries…`
/// / `from x in counters…`, read time series or counters; everything else reads documents.
///
/// ```
/// use ravendb_client::documents::indexes::{IndexSourceType, detect_static_index_source_type};
///
/// assert_eq!(
///     detect_static_index_source_type("from c in counters.Companies.Likes select c")?,
///     IndexSourceType::Counters
/// );
/// assert_eq!(
///     detect_static_index_source_type("map('Users', u => u)")?,
///     IndexSourceType::Documents
/// );
/// # Ok::<(), ravendb_client::Error>(())
/// ```
pub fn detect_static_index_source_type(map: &str) -> Result<IndexSourceType> {
    let map = normalize(map)?;

    // detect first supported syntax: timeseries.Companies.HeartRate.Where
    if starts_with_ignore_case(&map, "timeSeries") {
        return Ok(IndexSourceType::TimeSeries);
    }
    if starts_with_ignore_case(&map, "counters") {
        return Ok(IndexSourceType::Counters);
    }
    if map.starts_with("from") {
        // detect `from ts in timeseries` or `from ts in timeseries.Users.HeartRate`
        let tokens: Vec<&str> = map.splitn(4, ' ').filter(|t| !t.is_empty()).collect();
        if tokens.len() >= 4 && tokens[2] == "in" {
            if starts_with_ignore_case(tokens[3], "timeSeries") {
                return Ok(IndexSourceType::TimeSeries);
            }
            if starts_with_ignore_case(tokens[3], "counters") {
                return Ok(IndexSourceType::Counters);
            }
        }
    }

    // fallback to documents based index
    Ok(IndexSourceType::Documents)
}

/// Port of `DetectStaticIndexType`: C# maps (starting with `from`, `docs`, `timeSeries` or
/// `counters`, but not `timeSeries.map` or `counters.map`) make `Map` or `MapReduce`
/// indexes; anything else is JavaScript. A blank `reduce` means no reduce.
///
/// ```
/// use ravendb_client::documents::indexes::{IndexType, detect_static_index_type};
///
/// assert_eq!(
///     detect_static_index_type("docs.Users.Select(u => new { u.Name })", None)?,
///     IndexType::Map
/// );
/// assert_eq!(
///     detect_static_index_type("map('Users', u => u)", Some("groupBy(x => x.Name)"))?,
///     IndexType::JavaScriptMapReduce
/// );
/// # Ok::<(), ravendb_client::Error>(())
/// ```
pub fn detect_static_index_type(map: &str, reduce: Option<&str>) -> Result<IndexType> {
    let map = normalize(map)?;
    let has_reduce = reduce.is_some_and(|r| !r.trim().is_empty());

    if map.starts_with("from")
        || map.starts_with("docs")
        || (starts_with_ignore_case(&map, "timeSeries")
            && !starts_with_ignore_case(&map, "timeSeries.map"))
        || (starts_with_ignore_case(&map, "counters")
            && !starts_with_ignore_case(&map, "counters.map"))
    {
        // C# indexes must start with "from" for query syntax or
        // "docs" for method syntax
        return Ok(if has_reduce {
            IndexType::MapReduce
        } else {
            IndexType::Map
        });
    }

    Ok(if has_reduce {
        IndexType::JavaScriptMapReduce
    } else {
        IndexType::JavaScriptMap
    })
}

/// Port of `GetQuerySource`: the C# source a map over `collection` starts from:
/// `docs.Users`, `counters.Users`, `timeSeries.Users`, or `docs[@"Weird Name"]` when the
/// collection name isn't an identifier.
///
/// C# takes the collection from the conventions and an entity type; get it with
/// [`DocumentConventions::collection_name`](crate::DocumentConventions::collection_name).
///
/// ```
/// use ravendb_client::documents::indexes::{IndexSourceType, query_source};
///
/// assert_eq!(query_source("Users", IndexSourceType::Documents)?, "docs.Users");
/// assert_eq!(
///     query_source("Order Lines", IndexSourceType::TimeSeries)?,
///     r#"timeSeries[@"Order Lines"]"#
/// );
/// # Ok::<(), ravendb_client::Error>(())
/// ```
pub fn query_source(collection: &str, source_type: IndexSourceType) -> Result<String> {
    let source = match source_type {
        IndexSourceType::Documents => "docs",
        IndexSourceType::Counters => "counters",
        IndexSourceType::TimeSeries => "timeSeries",
        other => {
            return Err(Error::not_supported(format!(
                "Not supported index source type '{other}'."
            )));
        }
    };

    if is_identifier(collection) {
        return Ok(format!("{source}.{collection}"));
    }

    let mut builder = format!("{source}[@\"");
    escape_string(&mut builder, collection);
    builder.push_str("\"]");
    Ok(builder)
}

/// The source of a counter or time-series map for one counter or time series
/// (`counters.Companies.Likes`, `counters.Companies[@"Heart Rate"]`), as
/// `CountersIndexDefinitionBuilder.GetQuerySource` and the multi-map tasks build it.
pub(crate) fn named_query_source(source: &str, name: &str) -> String {
    if is_identifier(name) {
        format!("{source}.{name}")
    } else {
        format!("{source}[@\"{}\"]", name.replace('"', "\"\""))
    }
}

/// Port of `StringExtensions.IsIdentifier`: 1 to 256 UTF-16 code units, starting with a
/// letter or `_`, then letters, digits and `_`.
///
/// C# uses `char.IsLetter` and `char.IsLetterOrDigit`; this uses Rust's Unicode
/// `is_alphabetic` and `is_alphanumeric`, which agree on every letter and decimal digit.
pub(crate) fn is_identifier(token: &str) -> bool {
    let length = token.encode_utf16().count();
    if length == 0 || length > 256 {
        return false;
    }
    let mut chars = token.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_alphabetic() && first != '_' {
        return false;
    }
    chars.all(|c| c.is_alphanumeric() || c == '_')
}

/// Port of `StringExtensions.EscapeString`: C# escapes for quotes, backslashes and control
/// characters, and `\uXXXX` for other characters C# doesn't consider letters, digits,
/// whitespace, symbols or punctuation. Of those, control characters and characters outside
/// the Basic Multilingual Plane (which C# sees as surrogate pairs) are escaped here.
pub(crate) fn escape_string(builder: &mut String, value: &str) {
    for c in value.chars() {
        match c {
            '\'' => builder.push_str("\\'"),
            '"' => builder.push_str("\\\""),
            '\\' => builder.push_str("\\\\"),
            '\u{7}' => builder.push_str("\\a"),
            '\u{8}' => builder.push_str("\\b"),
            '\u{c}' => builder.push_str("\\f"),
            '\n' => builder.push_str("\\n"),
            '\r' => builder.push_str("\\r"),
            '\t' => builder.push_str("\\t"),
            '\u{b}' => builder.push_str("\\v"),
            c if c.is_control() || u32::from(c) > 0xFFFF => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    builder.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => builder.push(c),
        }
    }
}

/// `StripComments` then `UnifyWhiteSpace`, after C#'s null-or-whitespace check.
fn normalize(map: &str) -> Result<String> {
    if map.trim().is_empty() {
        return Err(Error::invalid_argument(
            "Value cannot be null or whitespace. (Parameter 'map')",
        ));
    }
    Ok(WHITESPACE
        .replace_all(strip_comments(map), " ")
        .into_owned())
}

/// Port of `StripComments`: removes leading whitespace and comments.
fn strip_comments(input: &str) -> &str {
    let mut input = input;
    loop {
        // strip whitespace, comments, etc
        match COMMENTS_STRIPPER.find(input) {
            Some(m) if m.start() == 0 && !m.is_empty() => input = &input[m.end()..],
            _ => break,
        }
    }
    input.trim()
}

/// C#'s `StartsWith(prefix, StringComparison.OrdinalIgnoreCase)` for an ASCII prefix.
fn starts_with_ignore_case(value: &str, prefix: &str) -> bool {
    value
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const HELPERS: &str = include_str!("../../../tests/fixtures/indexes/helpers.json");

    #[test]
    fn detects_types_like_csharp() {
        let helpers: Value = serde_json::from_str(HELPERS).unwrap();
        let cases = helpers["detect"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let map = case["map"].as_str().unwrap();
            let reduce = case["reduce"].as_str();
            assert_eq!(
                detect_static_index_type(map, reduce).unwrap().as_str(),
                case["type"],
                "type of {map:?}"
            );
            assert_eq!(
                detect_static_index_source_type(map).unwrap().as_str(),
                case["source_type"],
                "source type of {map:?}"
            );
        }
        assert!(detect_static_index_type("  ", None).is_err());
        assert!(detect_static_index_source_type("").is_err());
    }

    #[test]
    fn builds_query_sources_like_csharp() {
        let helpers: Value = serde_json::from_str(HELPERS).unwrap();
        let cases = helpers["query_sources"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let collection = case["collection"].as_str().unwrap();
            let source_type = IndexSourceType::from(case["source_type"].as_str().unwrap());
            assert_eq!(
                query_source(collection, source_type.clone()).unwrap(),
                case["query_source"].as_str().unwrap(),
                "{collection} / {source_type}"
            );
        }
        assert!(query_source("Users", IndexSourceType::None).is_err());
    }

    #[test]
    fn named_sources() {
        assert_eq!(
            named_query_source("counters.Companies", "Likes"),
            "counters.Companies.Likes"
        );
        assert_eq!(
            named_query_source("timeSeries.Users", "Heart \"Rate\""),
            r#"timeSeries.Users[@"Heart ""Rate"""]"#
        );
    }

    #[test]
    fn escapes_like_csharp() {
        let mut out = String::new();
        escape_string(&mut out, "a'b\u{1}c😀é—");
        assert_eq!(out, "a\\'b\\u0001c\\ud83d\\ude00é—");
        assert!(is_identifier("_Ünïcode1"));
        assert!(!is_identifier("1a"));
        assert!(!is_identifier(&"a".repeat(257)));
    }
}
