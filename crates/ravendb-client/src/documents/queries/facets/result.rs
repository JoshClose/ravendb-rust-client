//! Port of `FacetResult.cs` and `FacetValue.cs`.

use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Port of `FacetResult`: the values of one facet of an aggregation query.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct FacetResult {
    /// Port of `Name`: the facet's display name, else its field name (or the ranges).
    pub name: String,
    /// Port of `Values`: one per term or range.
    #[serde(deserialize_with = "null_as_default")]
    pub values: Vec<FacetValue>,
    /// Port of `RemainingTerms`: the terms past the page, when asked for
    /// ([`FacetOptions::include_remaining_terms`](super::FacetOptions::include_remaining_terms)).
    #[serde(deserialize_with = "null_as_default")]
    pub remaining_terms: Vec<String>,
    /// Port of `RemainingTermsCount`.
    pub remaining_terms_count: i32,
    /// Port of `RemainingHits`.
    pub remaining_hits: i32,
}

/// Port of `FacetValue`: a term or range of a facet, with its count and aggregations.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct FacetValue {
    /// Port of `Name`: the name of the aggregated field, for aggregation values.
    pub name: Option<String>,
    /// Port of `Range`: the term, or the range's RQL.
    pub range: Option<String>,
    /// Port of `Count`: the matching documents.
    pub count: i32,
    /// Port of `Sum`.
    pub sum: Option<f64>,
    /// Port of `Max`.
    pub max: Option<f64>,
    /// Port of `Min`.
    pub min: Option<f64>,
    /// Port of `Average`.
    pub average: Option<f64>,
}

impl fmt::Display for FacetValue {
    /// Port of `ToString`: `range -  Count: 3,Sum: 10`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use crate::documents::queries::parameters::dotnet_double;
        let mut message = format!(
            "{} -  Count: {},",
            self.range.as_deref().unwrap_or_default(),
            self.count
        );
        for (label, value) in [
            ("Sum", self.sum),
            ("Max", self.max),
            ("Min", self.min),
            ("Average", self.average),
        ] {
            if let Some(value) = value {
                message.push_str(&format!("{label}: {},", dotnet_double(value)));
            }
        }
        if let Some(name) = &self.name {
            message.push_str(&format!("Name: {name},"));
        }
        f.write_str(message.trim_end_matches([',', ' ']))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_facet_results() {
        // The shape of a 6.2 server's facet result.
        let result: FacetResult = serde_json::from_value(json!({
            "Name": "Region",
            "Values": [
                { "Name": "Age", "Range": "east", "Count": 2, "Sum": 10.0, "Max": null, "Min": 1, "Average": 5.5 },
                { "Range": "west", "Count": 1 }
            ],
            "RemainingTerms": null,
            "RemainingTermsCount": 3,
            "RemainingHits": 4,
            "Unknown": true
        }))
        .unwrap();
        assert_eq!(result.name, "Region");
        assert_eq!(result.values.len(), 2);
        assert_eq!(result.values[0].sum, Some(10.0));
        assert_eq!(result.values[0].min, Some(1.0));
        assert_eq!(result.values[0].max, None);
        assert!(result.remaining_terms.is_empty());
        assert_eq!(
            (result.remaining_terms_count, result.remaining_hits),
            (3, 4)
        );
        assert_eq!(
            result.values[0].to_string(),
            "east -  Count: 2,Sum: 10,Min: 1,Average: 5.5,Name: Age"
        );
        assert_eq!(result.values[1].to_string(), "west -  Count: 1");
    }
}
