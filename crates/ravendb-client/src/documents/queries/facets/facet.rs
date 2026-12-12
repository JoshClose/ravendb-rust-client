//! Port of `Facet.cs`, `RangeFacet.cs`, `FacetBase.cs`, `FacetAggregation.cs`,
//! `FacetAggregationField.cs` and `FacetOptions.cs`.

use super::range_builder::FacetRange;
use crate::documents::indexes::server_enum;
use indexmap::IndexMap;
use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;

server_enum! {
    /// Port of `FacetAggregation`: what a facet computes over a field of each group.
    pub enum FacetAggregation {
        /// Port of `None`.
        None,
        /// Port of `Max`: `max(field)`.
        Max,
        /// Port of `Min`: `min(field)`.
        Min,
        /// Port of `Average`: `avg(field)`.
        Average,
        /// Port of `Sum`: `sum(field)`.
        Sum,
    }
}

server_enum! {
    /// Port of `FacetTermSortMode`: the order of a field facet's values.
    pub enum FacetTermSortMode {
        /// Port of `ValueAsc`: by value, ascending (the default).
        ValueAsc,
        /// Port of `ValueDesc`: by value, descending.
        ValueDesc,
        /// Port of `CountAsc`: by count, ascending.
        CountAsc,
        /// Port of `CountDesc`: by count, descending.
        CountDesc,
    }
}

/// Port of `FacetAggregationField`: a field to aggregate, with the name of the result.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct FacetAggregationField {
    /// Port of `Name`: the field.
    pub name: String,
    /// Port of `DisplayName`: the name of the aggregated value in the results.
    pub display_name: Option<String>,
}

impl FacetAggregationField {
    /// The field `name`, its result named after the aggregation.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            display_name: None,
        }
    }

    /// The field `name`, its result named `display_name`.
    pub fn with_display_name(mut self, display_name: impl Into<String>) -> Self {
        self.display_name = Some(display_name.into());
        self
    }
}

/// Port of `FacetBase.Aggregations` (`Dictionary<FacetAggregation,
/// HashSet<FacetAggregationField>>`): the aggregations of a facet, in the order they were
/// added (the order C# writes them in), each field once per aggregation.
///
/// Serialized as C# does: `{"Sum": [{"Name": "Price", "DisplayName": null}], …}`. Reading
/// also takes the old format, where the value is the field name.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FacetAggregations(IndexMap<FacetAggregation, Vec<FacetAggregationField>>);

impl FacetAggregations {
    /// No aggregations.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `field` to the fields of `aggregation`, unless it is already there.
    pub fn add(&mut self, aggregation: FacetAggregation, field: FacetAggregationField) {
        let fields = self.0.entry(aggregation).or_default();
        if !fields.contains(&field) {
            fields.push(field);
        }
    }

    /// The fields of `aggregation`.
    pub fn get(&self, aggregation: &FacetAggregation) -> Option<&[FacetAggregationField]> {
        self.0.get(aggregation).map(Vec::as_slice)
    }

    /// The aggregations and their fields, in the order added.
    pub fn iter(&self) -> impl Iterator<Item = (&FacetAggregation, &[FacetAggregationField])> {
        self.0.iter().map(|(k, v)| (k, v.as_slice()))
    }

    /// Whether there are no aggregations.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Serialize for FacetAggregations {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (aggregation, fields) in &self.0 {
            map.serialize_entry(aggregation.as_str(), fields)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for FacetAggregations {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct AggregationsVisitor;

        impl<'de> Visitor<'de> for AggregationsVisitor {
            type Value = FacetAggregations;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map of facet aggregations")
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(FacetAggregations::default())
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(FacetAggregations::default())
            }

            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                d.deserialize_map(self)
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut result = FacetAggregations::default();
                while let Some((key, value)) = map.next_entry::<String, Value>()? {
                    // C# parses the names ignoring case.
                    let aggregation = [
                        FacetAggregation::None,
                        FacetAggregation::Max,
                        FacetAggregation::Min,
                        FacetAggregation::Average,
                        FacetAggregation::Sum,
                    ]
                    .into_iter()
                    .find(|a| a.as_str().eq_ignore_ascii_case(&key))
                    .unwrap_or(FacetAggregation::Unknown(key));
                    let fields = match value {
                        Value::Array(items) => items
                            .into_iter()
                            .map(serde_json::from_value)
                            .collect::<Result<Vec<FacetAggregationField>, _>>()
                            .map_err(de::Error::custom)?,
                        // Backward compatibility (the old FacetSetup format): the field name.
                        Value::String(name) => vec![FacetAggregationField::new(name)],
                        other => vec![FacetAggregationField::new(other.to_string())],
                    };
                    let entry = result.0.entry(aggregation).or_default();
                    for field in fields {
                        if !entry.contains(&field) {
                            entry.push(field);
                        }
                    }
                }
                Ok(result)
            }
        }

        deserializer.deserialize_option(AggregationsVisitor)
    }
}

/// Port of `FacetOptions`: paging and sorting of a field facet's values.
///
/// Like C#, only the settings that differ from the type defaults (`0`, `false`,
/// `ValueAsc`) are written when the options are sent with a query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct FacetOptions {
    /// Port of `TermSortMode`.
    #[serde(skip_serializing_if = "is_value_asc")]
    pub term_sort_mode: FacetTermSortMode,
    /// Port of `IncludeRemainingTerms`: whether the result lists the terms past the page.
    #[serde(skip_serializing_if = "is_false")]
    pub include_remaining_terms: bool,
    /// Port of `Start`: the values to skip.
    #[serde(skip_serializing_if = "is_zero")]
    pub start: i32,
    /// Port of `PageSize`: the most values to return (`i32::MAX` by default).
    #[serde(skip_serializing_if = "is_zero")]
    pub page_size: i32,
}

fn is_value_asc(mode: &FacetTermSortMode) -> bool {
    *mode == FacetTermSortMode::ValueAsc
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

impl Default for FacetOptions {
    fn default() -> Self {
        Self {
            term_sort_mode: FacetTermSortMode::ValueAsc,
            include_remaining_terms: false,
            start: 0,
            page_size: i32::MAX,
        }
    }
}

impl FacetOptions {
    /// The defaults: all values, sorted by value.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`term_sort_mode`](Self::term_sort_mode).
    pub fn with_term_sort_mode(mut self, mode: FacetTermSortMode) -> Self {
        self.term_sort_mode = mode;
        self
    }

    /// Sets [`include_remaining_terms`](Self::include_remaining_terms).
    pub fn with_include_remaining_terms(mut self, include: bool) -> Self {
        self.include_remaining_terms = include;
        self
    }

    /// Sets [`start`](Self::start).
    pub fn with_start(mut self, start: i32) -> Self {
        self.start = start;
        self
    }

    /// Sets [`page_size`](Self::page_size).
    pub fn with_page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }
}

/// Port of `Facet`: a facet over the values of a field (`facet(Region)`), or over all
/// results when the field is `None` (`facet()`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct Facet {
    /// Port of `FieldName`.
    pub field_name: Option<String>,
    /// Port of `Options`.
    pub options: Option<FacetOptions>,
    /// Port of `Aggregations`.
    pub aggregations: FacetAggregations,
    /// Port of `DisplayFieldName`: the name of the facet in the results.
    pub display_field_name: Option<String>,
}

impl Facet {
    /// A facet over the values of `field_name`.
    pub fn new(field_name: impl Into<String>) -> Self {
        Self {
            field_name: Some(field_name.into()),
            ..Self::default()
        }
    }

    /// A facet over all results (`facet()`), for aggregations alone.
    pub fn all_results() -> Self {
        Self::default()
    }

    /// Sets [`display_field_name`](Self::display_field_name).
    pub fn with_display_name(mut self, display_name: impl Into<String>) -> Self {
        self.display_field_name = Some(display_name.into());
        self
    }

    /// Sets [`options`](Self::options).
    pub fn with_options(mut self, options: FacetOptions) -> Self {
        self.options = Some(options);
        self
    }

    /// Adds an aggregation.
    pub fn with_aggregation(
        mut self,
        aggregation: FacetAggregation,
        field: FacetAggregationField,
    ) -> Self {
        self.aggregations.add(aggregation, field);
        self
    }
}

/// Port of `RangeFacet`: a facet with one value per range (`facet(Age < 18, Age >= 18)`).
///
/// [`ranges`](Self::ranges) are RQL conditions, written as they are. A facet made from
/// [`RangeBuilder`](super::RangeBuilder)s (with [`RangeFacet::from_ranges`] or
/// [`FacetBuilder::by_ranges`](super::FacetBuilder::by_ranges)) sends their values as query
/// parameters, as C#'s `RangeFacet<T>` does, and its `ranges` hold the values written out
/// (C#'s conversion of `RangeFacet<T>` to `RangeFacet`), for storing in a
/// [`FacetSetup`](super::FacetSetup).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct RangeFacet {
    /// Port of `Ranges`.
    pub ranges: Vec<String>,
    /// Port of `Aggregations`.
    pub aggregations: FacetAggregations,
    /// Port of `DisplayFieldName`: the name of the facet in the results.
    pub display_field_name: Option<String>,
    /// The ranges the facet was made from, when they hold values to send as parameters (C#'s
    /// `_parent`).
    #[serde(skip)]
    pub(crate) parameterized: Option<Vec<FacetRange>>,
}

impl RangeFacet {
    /// A facet over RQL range conditions (`"Age < 18"`, `"Age between 18 and 65"`).
    pub fn new(ranges: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            ranges: ranges.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// A facet over ranges given as RQL conditions or [`RangeBuilder`](super::RangeBuilder)s.
    /// Fails when a range builder has no bounds or an empty range, or holds a value that
    /// can't be written out.
    pub fn from_ranges(
        ranges: impl IntoIterator<Item = impl Into<FacetRange>>,
    ) -> crate::Result<Self> {
        let ranges: Vec<FacetRange> = ranges.into_iter().map(Into::into).collect();
        let literal = ranges
            .iter()
            .map(FacetRange::to_literal)
            .collect::<crate::Result<Vec<_>>>()?;
        Ok(Self::with_parameterized(literal, ranges))
    }

    /// The facet a [`FacetBuilder`](super::FacetBuilder) makes: the ranges written out where
    /// possible (the token writes them from `parameterized`).
    pub(crate) fn from_builder_ranges(ranges: Vec<FacetRange>) -> Self {
        let literal = ranges.iter().filter_map(|r| r.to_literal().ok()).collect();
        Self::with_parameterized(literal, ranges)
    }

    fn with_parameterized(literal: Vec<String>, ranges: Vec<FacetRange>) -> Self {
        let parameterized = ranges.iter().any(FacetRange::has_values).then_some(ranges);
        Self {
            ranges: literal,
            parameterized,
            ..Self::default()
        }
    }

    /// Sets [`display_field_name`](Self::display_field_name).
    pub fn with_display_name(mut self, display_name: impl Into<String>) -> Self {
        self.display_field_name = Some(display_name.into());
        self
    }

    /// Adds an aggregation.
    pub fn with_aggregation(
        mut self,
        aggregation: FacetAggregation,
        field: FacetAggregationField,
    ) -> Self {
        self.aggregations.add(aggregation, field);
        self
    }
}

/// Port of `FacetBase`: a [`Facet`] or a [`RangeFacet`], for
/// [`DocumentQuery::aggregate_by_facet`](crate::documents::session::DocumentQuery::aggregate_by_facet).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum FacetBase {
    /// A field facet.
    Facet(Facet),
    /// A range facet.
    Range(RangeFacet),
}

impl FacetBase {
    /// Port of `DisplayFieldName`.
    pub fn display_field_name(&self) -> Option<&str> {
        match self {
            FacetBase::Facet(facet) => facet.display_field_name.as_deref(),
            FacetBase::Range(facet) => facet.display_field_name.as_deref(),
        }
    }

    /// Port of `Aggregations`.
    pub fn aggregations(&self) -> &FacetAggregations {
        match self {
            FacetBase::Facet(facet) => &facet.aggregations,
            FacetBase::Range(facet) => &facet.aggregations,
        }
    }
}

impl From<Facet> for FacetBase {
    fn from(facet: Facet) -> Self {
        FacetBase::Facet(facet)
    }
}

impl From<RangeFacet> for FacetBase {
    fn from(facet: RangeFacet) -> Self {
        FacetBase::Range(facet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aggregations_keep_order_and_dedupe() {
        let mut aggregations = FacetAggregations::new();
        aggregations.add(FacetAggregation::Sum, FacetAggregationField::new("Age"));
        aggregations.add(FacetAggregation::Min, FacetAggregationField::new("Age"));
        aggregations.add(FacetAggregation::Sum, FacetAggregationField::new("Score"));
        aggregations.add(FacetAggregation::Sum, FacetAggregationField::new("Age"));
        let order: Vec<_> = aggregations
            .iter()
            .map(|(a, f)| (a.as_str().to_owned(), f.len()))
            .collect();
        assert_eq!(order, [("Sum".to_owned(), 2), ("Min".to_owned(), 1)]);
        assert_eq!(
            serde_json::to_value(&aggregations).unwrap(),
            json!({
                "Sum": [{ "Name": "Age", "DisplayName": null }, { "Name": "Score", "DisplayName": null }],
                "Min": [{ "Name": "Age", "DisplayName": null }]
            })
        );
    }

    #[test]
    fn reads_facets_like_csharp_fill() {
        let facet: Facet = serde_json::from_value(json!({
            "FieldName": "Region",
            "DisplayFieldName": "R",
            "Options": { "TermSortMode": "CountDesc", "Start": 2 },
            "Aggregations": {
                "max": [{ "Name": "Age", "DisplayName": "Oldest" }],
                "Sum": "Score"
            }
        }))
        .unwrap();
        assert_eq!(facet.field_name.as_deref(), Some("Region"));
        let options = facet.options.unwrap();
        assert_eq!(options.term_sort_mode, FacetTermSortMode::CountDesc);
        assert_eq!(options.start, 2);
        assert_eq!(options.page_size, i32::MAX);
        assert_eq!(
            facet.aggregations.get(&FacetAggregation::Max).unwrap(),
            [FacetAggregationField::new("Age").with_display_name("Oldest")]
        );
        assert_eq!(
            facet.aggregations.get(&FacetAggregation::Sum).unwrap(),
            [FacetAggregationField::new("Score")]
        );
        let range: RangeFacet =
            serde_json::from_value(json!({ "Ranges": ["Age < 1"], "Aggregations": null })).unwrap();
        assert_eq!(range.ranges, ["Age < 1"]);
        assert!(range.aggregations.is_empty());
    }

    #[test]
    fn options_write_only_what_differs_from_the_type_defaults() {
        assert_eq!(
            serde_json::to_value(FacetOptions::default()).unwrap(),
            json!({ "PageSize": i32::MAX })
        );
        assert_eq!(
            serde_json::to_value(
                FacetOptions::new()
                    .with_term_sort_mode(FacetTermSortMode::CountDesc)
                    .with_start(1)
                    .with_page_size(5)
                    .with_include_remaining_terms(true)
            )
            .unwrap(),
            json!({ "TermSortMode": "CountDesc", "IncludeRemainingTerms": true, "Start": 1, "PageSize": 5 })
        );
    }
}
