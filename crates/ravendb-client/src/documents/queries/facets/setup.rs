//! Port of `FacetSetup.cs`.

use super::facet::{Facet, RangeFacet};
use serde::{Deserialize, Serialize};

/// Port of `FacetSetup`: facets stored in a document, for
/// [`DocumentQuery::aggregate_using`](crate::documents::session::DocumentQuery::aggregate_using).
///
/// Store one with the session like any entity (in the `FacetSetups` collection); range
/// facets made from [`RangeBuilder`](super::RangeBuilder)s are stored with their values
/// written out.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, crate::Document)]
#[serde(rename_all = "PascalCase", default)]
#[ravendb(type_name = "Raven.Client.Documents.Queries.Facets.FacetSetup, Raven.Client")]
#[non_exhaustive]
pub struct FacetSetup {
    /// Port of `Id`: the document id.
    pub id: Option<String>,
    /// Port of `Facets`.
    pub facets: Vec<Facet>,
    /// Port of `RangeFacets`.
    pub range_facets: Vec<RangeFacet>,
}

impl FacetSetup {
    /// A setup to store under `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: Some(id.into()),
            ..Self::default()
        }
    }

    /// Adds a field facet.
    pub fn with_facet(mut self, facet: Facet) -> Self {
        self.facets.push(facet);
        self
    }

    /// Adds a range facet.
    pub fn with_range_facet(mut self, facet: RangeFacet) -> Self {
        self.range_facets.push(facet);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::queries::facets::{
        FacetAggregation, FacetAggregationField, FacetOptions, RangeBuilder,
    };
    use serde_json::json;

    #[test]
    fn serializes_like_csharp() {
        let setup = FacetSetup::new("facets/1")
            .with_facet(
                Facet::new("Region")
                    .with_options(FacetOptions::new().with_page_size(5))
                    .with_aggregation(FacetAggregation::Sum, FacetAggregationField::new("Age")),
            )
            .with_range_facet(
                RangeFacet::from_ranges([
                    RangeBuilder::for_path("Age").is_less_than(18),
                    RangeBuilder::for_path("Age").is_greater_than_or_equal_to(18),
                ])
                .unwrap(),
            );
        let json = serde_json::to_value(&setup).unwrap();
        assert_eq!(json["Facets"][0]["FieldName"], "Region");
        assert_eq!(json["Facets"][0]["Options"], json!({ "PageSize": 5 }));
        assert_eq!(
            json["Facets"][0]["Aggregations"],
            json!({ "Sum": [{ "Name": "Age", "DisplayName": null }] })
        );
        assert_eq!(
            json["RangeFacets"][0]["Ranges"],
            json!(["Age < 18", "Age >= 18"])
        );
        let back: FacetSetup = serde_json::from_value(json).unwrap();
        assert_eq!(back.range_facets[0].ranges, ["Age < 18", "Age >= 18"]);
        assert_eq!(back.facets, setup.facets);
    }
}
