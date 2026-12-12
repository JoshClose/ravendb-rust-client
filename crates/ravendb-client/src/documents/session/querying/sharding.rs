//! Port of `Raven.Client/Documents/Session/Querying/Sharding/QueryShardedContextBuilder.cs`
//! and `IQueryShardedContextBuilder.cs`.

use serde::Serialize;

/// Port of `IQueryShardedContextBuilder`: limits a query on a sharded database to the shards
/// that hold the given documents or id prefixes. Used by
/// [`DocumentQuery::shard_context`](crate::documents::session::DocumentQuery::shard_context).
///
/// Ids and prefixes are compared without regard to case, and each is kept once, as C#'s
/// `HashSet<string>(StringComparer.OrdinalIgnoreCase)` does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct QueryShardedContextBuilder {
    /// Port of `DocumentIds`.
    pub document_ids: Vec<String>,
    /// Port of `Prefixes`.
    pub prefixes: Vec<String>,
}

fn add_ignoring_case(set: &mut Vec<String>, value: String) {
    let lower = value.to_lowercase();
    if !set.iter().any(|existing| existing.to_lowercase() == lower) {
        set.push(value);
    }
}

impl QueryShardedContextBuilder {
    /// Port of `ByDocumentId`: the shard that holds this document.
    pub fn by_document_id(&mut self, id: impl Into<String>) -> &mut Self {
        add_ignoring_case(&mut self.document_ids, id.into());
        self
    }

    /// Port of `ByDocumentIds`.
    pub fn by_document_ids<I, S>(&mut self, ids: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for id in ids {
            self.by_document_id(id);
        }
        self
    }

    /// Port of `ByPrefix`: the shards of an id prefix (for prefixed sharding).
    pub fn by_prefix(&mut self, prefix: impl Into<String>) -> &mut Self {
        add_ignoring_case(&mut self.prefixes, prefix.into());
        self
    }

    /// Port of `ByPrefixes`.
    pub fn by_prefixes<I, S>(&mut self, prefixes: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for prefix in prefixes {
            self.by_prefix(prefix);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_each_id_and_prefix_once_ignoring_case() {
        let mut builder = QueryShardedContextBuilder::default();
        builder
            .by_document_ids(["users/1", "USERS/1", "users/2"])
            .by_prefix("users/")
            .by_prefixes(["Users/", "orders/"]);
        assert_eq!(builder.document_ids, ["users/1", "users/2"]);
        assert_eq!(builder.prefixes, ["users/", "orders/"]);
        assert_eq!(
            serde_json::to_value(&builder).unwrap(),
            serde_json::json!({
                "DocumentIds": ["users/1", "users/2"],
                "Prefixes": ["users/", "orders/"],
            })
        );
    }
}
