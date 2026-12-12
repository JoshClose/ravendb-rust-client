//! Port of `Raven.Client/Documents/Indexes/AutoIndexDefinition.cs`.

use super::index_definition::IndexDefinitionClusterState;
use super::spatial::AutoSpatialOptions;
use super::{
    AggregationOperation, AutoFieldIndexing, FieldStorage, GroupByArrayBehavior,
    IndexDefinitionCompareDifferences, IndexPriority, IndexState, IndexType,
};
use crate::http::server_node::null_as_default;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

/// Port of `AutoIndexDefinition`: the definition of an index the server created for a
/// dynamic query. Found in the database record
/// ([`DatabaseRecord::auto_indexes`](crate::server_wide::DatabaseRecord::auto_indexes)).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AutoIndexDefinition {
    #[serde(default, deserialize_with = "null_as_default")]
    cluster_state: IndexDefinitionClusterState,
    /// Port of `Type`: `AutoMap` or `AutoMapReduce`.
    #[serde(default, rename = "Type")]
    pub index_type: IndexType,
    /// Port of `Collection`.
    #[serde(default)]
    pub collection: Option<String>,
    /// Port of `MapFields`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub map_fields: IndexMap<String, AutoIndexFieldOptions>,
    /// Port of `GroupByFields`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub group_by_fields: IndexMap<String, AutoIndexFieldOptions>,
    /// Port of `GroupByFieldNames`.
    #[serde(default)]
    pub group_by_field_names: Option<Vec<String>>,
    /// Port of `Name`.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `Priority`.
    #[serde(default)]
    pub priority: Option<IndexPriority>,
    /// Port of `State`.
    #[serde(default)]
    pub state: Option<IndexState>,
}

impl AutoIndexDefinition {
    /// Port of `Compare`: collection and map fields count as `Maps`, group-by fields as
    /// `Reduce`.
    pub fn compare(&self, other: &AutoIndexDefinition) -> IndexDefinitionCompareDifferences {
        type D = IndexDefinitionCompareDifferences;
        let mut result = D::NONE;
        if std::ptr::eq(self, other) {
            return result;
        }
        if self.collection != other.collection || self.map_fields != other.map_fields {
            result |= D::MAPS;
        }
        if self.group_by_fields != other.group_by_fields {
            result |= D::REDUCE;
        }
        if self.priority != other.priority {
            result |= D::PRIORITY;
        }
        if self.state != other.state {
            result |= D::STATE;
        }
        result
    }
}

/// Port of `AutoIndexDefinition.AutoIndexFieldOptions`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AutoIndexFieldOptions {
    /// Port of `Storage`.
    #[serde(default)]
    pub storage: Option<FieldStorage>,
    /// Port of `Indexing`.
    #[serde(default)]
    pub indexing: Option<AutoFieldIndexing>,
    /// Port of `Aggregation`.
    #[serde(default)]
    pub aggregation: AggregationOperation,
    /// Port of `Spatial`.
    #[serde(default)]
    pub spatial: Option<AutoSpatialOptions>,
    /// Port of `GroupByArrayBehavior`.
    #[serde(default)]
    pub group_by_array_behavior: GroupByArrayBehavior,
    /// Port of `Suggestions`.
    #[serde(default)]
    pub suggestions: Option<bool>,
    /// Port of `IsNameQuoted`.
    #[serde(default)]
    pub is_name_quoted: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::indexes::spatial::AutoSpatialMethodType;
    use serde_json::Value;

    fn fixture(name: &str) -> String {
        let others: Value =
            serde_json::from_str(include_str!("../../../tests/fixtures/indexes/others.json"))
                .unwrap();
        others[name].as_str().unwrap().to_owned()
    }

    #[test]
    fn round_trips_the_csharp_auto_index() {
        let json = fixture("auto_index");
        let definition: AutoIndexDefinition = serde_json::from_str(&json).unwrap();
        assert_eq!(definition.index_type, IndexType::AutoMapReduce);
        assert_eq!(definition.collection.as_deref(), Some("Users"));
        assert_eq!(definition.state, Some(IndexState::Idle));
        let location = &definition.map_fields["Location"];
        assert!(location.is_name_quoted);
        assert_eq!(
            location.indexing,
            Some(
                AutoFieldIndexing::SEARCH
                    | AutoFieldIndexing::EXACT
                    | AutoFieldIndexing::HIGHLIGHTING
            )
        );
        assert_eq!(
            location.spatial.as_ref().unwrap().method_type,
            AutoSpatialMethodType::Point
        );
        assert_eq!(
            definition.map_fields["Count"].aggregation,
            AggregationOperation::Count
        );
        assert_eq!(
            definition.group_by_fields["LastName"].group_by_array_behavior,
            GroupByArrayBehavior::ByContent
        );
        assert_eq!(serde_json::to_string(&definition).unwrap(), json);
    }

    #[test]
    fn compares_like_csharp() {
        type D = IndexDefinitionCompareDifferences;
        let a: AutoIndexDefinition = serde_json::from_str(&fixture("auto_index")).unwrap();
        let mut b = a.clone();
        assert_eq!(a.compare(&b), D::NONE);
        b.collection = Some("Other".into());
        b.group_by_fields.clear();
        b.priority = Some(IndexPriority::High);
        b.state = None;
        assert_eq!(a.compare(&b), D::MAPS | D::REDUCE | D::PRIORITY | D::STATE);
    }
}
