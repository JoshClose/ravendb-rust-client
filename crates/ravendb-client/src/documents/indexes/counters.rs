//! Port of `Raven.Client.Documents.Indexes.Counters`: indexes over counters.
//!
//! | C# | Rust |
//! |---|---|
//! | `CountersIndexDefinition` | [`IndexDefinition::for_counters`](super::IndexDefinition::for_counters) |
//! | `CountersIndexDefinitionBuilder` | [`IndexDefinitionBuilder::for_counters`](super::IndexDefinitionBuilder::for_counters) |
//! | `AbstractCountersIndexCreationTask`, `AbstractMultiMapCountersIndexCreationTask`, `AbstractJavaScriptCountersIndexCreationTask`, `AbstractGenericCountersIndexCreationTask` | [`IndexCreationTask`](super::IndexCreationTask) |
//! | the query source of `AddMap(counter, map)` | [`query_source`] |
//!
//! Not ported: `CounterEntry`, the type of LINQ map parameters (maps are strings).
//!
//! ```
//! use ravendb_client::documents::indexes::{IndexDefinitionBuilder, IndexSourceType, counters};
//!
//! let source = counters::query_source(Some("Companies"), Some("Likes"))?;
//! let definition = IndexDefinitionBuilder::for_counters("Companies/ByLikes")
//!     .map(format!("from c in {source} select new {{ Likes = c.Value, Company = c.DocumentId }}"))
//!     .build()?;
//! assert_eq!(definition.source_type()?, IndexSourceType::Counters);
//! # Ok::<(), ravendb_client::Error>(())
//! ```

use super::IndexSourceType;
use super::index_definition_helper::{named_query_source, query_source as collection_source};
use crate::exceptions::{Error, Result};

/// The source a counters map starts from, as the C# counters tasks build it: `counters`
/// (every counter of every document), `counters.Companies` (the counters of a collection),
/// `counters.Companies.Likes` or `counters.Companies[@"Heart Rate"]` (one counter).
///
/// Fails if `counter` is blank, or set without a collection (C# then asks for
/// `AddMapForAll` and a filter in the map).
pub fn query_source(collection: Option<&str>, counter: Option<&str>) -> Result<String> {
    named_source(
        collection,
        counter,
        IndexSourceType::Counters,
        "counters",
        "Counter",
    )
}

pub(crate) fn named_source(
    collection: Option<&str>,
    name: Option<&str>,
    source_type: IndexSourceType,
    all: &str,
    what: &str,
) -> Result<String> {
    let source = match collection {
        Some(collection) => collection_source(collection, source_type)?,
        None => all.to_owned(),
    };
    let Some(name) = name else {
        return Ok(source);
    };
    if collection.is_none() {
        return Err(Error::not_supported(format!(
            "{what} name cannot be specified when indexing all documents. Use 'AddMapForAll' method and filter by {what} name in map expression if needed."
        )));
    }
    if name.trim().is_empty() {
        let parameter = if what == "Counter" {
            "counter"
        } else {
            "timeSeries"
        };
        return Err(Error::invalid_argument(format!(
            "{what} name cannot be null or whitespace. (Parameter '{parameter}')"
        )));
    }
    Ok(named_query_source(&source, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_sources_like_csharp() {
        assert_eq!(query_source(None, None).unwrap(), "counters");
        assert_eq!(
            query_source(Some("Companies"), None).unwrap(),
            "counters.Companies"
        );
        assert_eq!(
            query_source(Some("Companies"), Some("HeartRate")).unwrap(),
            "counters.Companies.HeartRate"
        );
        assert_eq!(
            query_source(Some("Companies"), Some("Heart Rate")).unwrap(),
            r#"counters.Companies[@"Heart Rate"]"#
        );
        assert!(matches!(
            query_source(None, Some("Likes")),
            Err(Error::NotSupported { .. })
        ));
        assert!(matches!(
            query_source(Some("Companies"), Some(" ")),
            Err(Error::InvalidArgument { .. })
        ));
    }
}
