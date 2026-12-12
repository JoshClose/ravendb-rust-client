//! Port of `FacetFactory.cs` (`IFacetBuilder<T>`, `IFacetOperations<T>`,
//! `IRangeFacetOperations<T>` and `FacetBuilder<T>`).

use super::facet::{
    Facet, FacetAggregation, FacetAggregationField, FacetBase, FacetOptions, RangeFacet,
};
use super::range_builder::FacetRange;
use crate::documents::queries::FieldPath;
use crate::exceptions::{Error, Result};

/// Port of `FacetBuilder<T>.RqlKeywords`: the field names the builder quotes.
const RQL_KEYWORDS: [&str; 8] = [
    "AS", "SELECT", "WHERE", "LOAD", "GROUP", "ORDER", "INCLUDE", "UPDATE",
];

/// Port of `IFacetBuilder<T>` and `IFacetOperations<T>`: the facet of
/// [`DocumentQuery::aggregate_by`](crate::documents::session::DocumentQuery::aggregate_by).
///
/// Start with [`by_field`](Self::by_field), [`by_ranges`](Self::by_ranges) or
/// [`all_results`](Self::all_results), then add a display name, options and aggregations:
///
/// ```no_run
/// # use ravendb_client::prelude::*;
/// # use ravendb_client::documents::queries::facets::RangeBuilder;
/// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
/// let facets = session
///     .query_index::<serde_json::Value>("Products/ByCategory")
///     .aggregate_by(|f| f.by_field("Category").sum_on("Price").with_display_name("Categories"))
///     .and_aggregate_by(|f| {
///         f.by_ranges([
///             RangeBuilder::for_path("Price").is_less_than(10),
///             RangeBuilder::for_path("Price").is_greater_than_or_equal_to(10),
///         ])
///     })
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Default)]
#[must_use]
pub struct FacetBuilder {
    range: Option<(Vec<FacetRange>, RangeFacet)>,
    default: Option<Facet>,
    error: Option<Error>,
}

impl FacetBuilder {
    /// A builder with no facet yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `ByRanges`: a facet with one value per range (RQL conditions or
    /// [`RangeBuilder`](super::RangeBuilder)s). Calling it again adds ranges.
    pub fn by_ranges(mut self, ranges: impl IntoIterator<Item = impl Into<FacetRange>>) -> Self {
        let ranges: Vec<FacetRange> = ranges.into_iter().map(Into::into).collect();
        if ranges.is_empty() {
            self.fail(Error::invalid_argument(
                "Value cannot be null. (Parameter 'path')",
            ));
            return self;
        }
        let (all, _) = self.range.get_or_insert_with(Default::default);
        all.extend(ranges);
        self
    }

    /// Port of `ByField(fieldName)`: a facet over the values of a field. Fields named like
    /// an RQL keyword are quoted.
    pub fn by_field(mut self, field: impl Into<FieldPath>) -> Self {
        let mut field_name = field.into().into_string();
        if RQL_KEYWORDS
            .iter()
            .any(|keyword| keyword.eq_ignore_ascii_case(&field_name))
        {
            field_name = format!("'{field_name}'");
        }
        self.default.get_or_insert_with(Facet::default).field_name = Some(field_name);
        self
    }

    /// Port of `AllResults`: a facet over all results (`facet()`), for aggregations.
    pub fn all_results(mut self) -> Self {
        self.default.get_or_insert_with(Facet::default).field_name = None;
        self
    }

    /// Port of `WithOptions`: paging and sorting of the values (field facets only).
    pub fn with_options(mut self, options: FacetOptions) -> Self {
        if let Some(facet) = &mut self.default {
            facet.options = Some(options);
        } else if self.range.is_none() {
            self.no_facet();
        }
        self
    }

    /// Port of `WithDisplayName`: the name of the facet in the results.
    pub fn with_display_name(mut self, display_name: impl Into<String>) -> Self {
        let display_name = display_name.into();
        if let Some(facet) = &mut self.default {
            facet.display_field_name = Some(display_name);
        } else if let Some((_, facet)) = &mut self.range {
            facet.display_field_name = Some(display_name);
        } else {
            self.no_facet();
        }
        self
    }

    fn aggregate(
        mut self,
        aggregation: FacetAggregation,
        path: FieldPath,
        display_name: Option<String>,
    ) -> Self {
        let field = FacetAggregationField {
            name: path.into_string(),
            display_name,
        };
        if let Some(facet) = &mut self.default {
            facet.aggregations.add(aggregation, field);
        } else if let Some((_, facet)) = &mut self.range {
            facet.aggregations.add(aggregation, field);
        } else {
            self.no_facet();
        }
        self
    }

    /// Port of `SumOn(path)`: `sum(path)`.
    pub fn sum_on(self, path: impl Into<FieldPath>) -> Self {
        self.aggregate(FacetAggregation::Sum, path.into(), None)
    }

    /// Port of `SumOn(path, displayName)`: `sum(path) as displayName`.
    pub fn sum_on_as(self, path: impl Into<FieldPath>, display_name: impl Into<String>) -> Self {
        self.aggregate(
            FacetAggregation::Sum,
            path.into(),
            Some(display_name.into()),
        )
    }

    /// Port of `MinOn(path)`: `min(path)`.
    pub fn min_on(self, path: impl Into<FieldPath>) -> Self {
        self.aggregate(FacetAggregation::Min, path.into(), None)
    }

    /// Port of `MinOn(path, displayName)`.
    pub fn min_on_as(self, path: impl Into<FieldPath>, display_name: impl Into<String>) -> Self {
        self.aggregate(
            FacetAggregation::Min,
            path.into(),
            Some(display_name.into()),
        )
    }

    /// Port of `MaxOn(path)`: `max(path)`.
    pub fn max_on(self, path: impl Into<FieldPath>) -> Self {
        self.aggregate(FacetAggregation::Max, path.into(), None)
    }

    /// Port of `MaxOn(path, displayName)`.
    pub fn max_on_as(self, path: impl Into<FieldPath>, display_name: impl Into<String>) -> Self {
        self.aggregate(
            FacetAggregation::Max,
            path.into(),
            Some(display_name.into()),
        )
    }

    /// Port of `AverageOn(path)`: `avg(path)`.
    pub fn average_on(self, path: impl Into<FieldPath>) -> Self {
        self.aggregate(FacetAggregation::Average, path.into(), None)
    }

    /// Port of `AverageOn(path, displayName)`.
    pub fn average_on_as(
        self,
        path: impl Into<FieldPath>,
        display_name: impl Into<String>,
    ) -> Self {
        self.aggregate(
            FacetAggregation::Average,
            path.into(),
            Some(display_name.into()),
        )
    }

    fn fail(&mut self, error: Error) {
        if self.error.is_none() {
            self.error = Some(error);
        }
    }

    fn no_facet(&mut self) {
        self.fail(Error::invalid_operation(
            "Choose the facet first: call by_field, by_ranges or all_results",
        ));
    }

    /// Port of the `Facet` property: the field facet if one was chosen, else the range
    /// facet.
    pub(crate) fn build(self) -> Result<FacetBase> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if let Some(facet) = self.default {
            return Ok(FacetBase::Facet(facet));
        }
        match self.range {
            Some((ranges, settings)) => {
                let mut facet = RangeFacet::from_builder_ranges(ranges);
                facet.aggregations = settings.aggregations;
                facet.display_field_name = settings.display_field_name;
                Ok(FacetBase::Range(facet))
            }
            None => Err(Error::invalid_operation(
                "The facet builder has no facet: call by_field, by_ranges or all_results",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::queries::facets::RangeBuilder;

    #[test]
    fn builds_field_and_range_facets() {
        let FacetBase::Facet(facet) = FacetBuilder::new()
            .by_field("Order")
            .with_display_name("Orders")
            .sum_on("Total")
            .build()
            .unwrap()
        else {
            panic!("a field facet")
        };
        assert_eq!(facet.field_name.as_deref(), Some("'Order'"));
        assert_eq!(facet.display_field_name.as_deref(), Some("Orders"));

        let FacetBase::Range(facet) = FacetBuilder::new()
            .by_ranges([RangeBuilder::for_path("Age").is_less_than(18)])
            .by_ranges(["Age >= 18"])
            .average_on_as("Age", "AvgAge")
            .build()
            .unwrap()
        else {
            panic!("a range facet")
        };
        assert_eq!(facet.ranges, ["Age < 18", "Age >= 18"]);
        assert!(facet.parameterized.is_some());
        assert_eq!(
            facet.aggregations.get(&FacetAggregation::Average).unwrap()[0]
                .display_name
                .as_deref(),
            Some("AvgAge")
        );
    }

    #[test]
    fn a_builder_without_a_facet_fails() {
        assert!(FacetBuilder::new().build().is_err());
        assert!(
            FacetBuilder::new()
                .sum_on("x")
                .by_field("y")
                .build()
                .is_err()
        );
        assert!(
            FacetBuilder::new()
                .by_ranges(Vec::<String>::new())
                .build()
                .is_err()
        );
    }
}
