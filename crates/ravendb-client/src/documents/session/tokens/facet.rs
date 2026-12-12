//! Port of `FacetToken.cs` (with its nested `FacetAggregationToken`).

use super::write_field;
use crate::documents::queries::facets::{FacetAggregation, FacetBase};
use crate::documents::queries::parameters::{ParameterValue, to_parameter};
use crate::documents::queries::query_field_util::escape_if_necessary;
use crate::exceptions::{Error, Result};

/// Port of `FacetToken`: `facet(Field | ranges, aggregations[, $options]) as Alias`, or
/// `facet(id('setup'))`.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct FacetToken {
    facet_setup_document_id: Option<String>,
    aggregate_by_field_name: Option<String>,
    alias: Option<String>,
    ranges: Option<Vec<String>>,
    options_parameter_name: Option<String>,
    aggregations: Vec<FacetAggregationToken>,
}

impl FacetToken {
    /// Port of `Create(string facetSetupDocumentId)`.
    pub(crate) fn for_setup(facet_setup_document_id: &str) -> Result<Self> {
        if facet_setup_document_id.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'facetSetupDocumentId')",
            ));
        }
        Ok(Self {
            facet_setup_document_id: Some(facet_setup_document_id.to_owned()),
            ..Self::default()
        })
    }

    /// Port of `Create(FacetBase, addQueryParameter, conventions)` and the `Facet`,
    /// `RangeFacet` and `RangeFacet<T>` overloads it dispatches to.
    pub(crate) fn create(
        facet: &FacetBase,
        add_parameter: &mut dyn FnMut(ParameterValue) -> String,
    ) -> Result<Self> {
        let escape = |name: &Option<String>| name.as_deref().map(|n| escape_if_necessary(n, false));
        let mut token = match facet {
            FacetBase::Facet(facet) => {
                // C# sends any options object but its internal default instance.
                let options_parameter_name = match &facet.options {
                    Some(options) => Some(add_parameter(to_parameter(options)?)),
                    None => None,
                };
                Self {
                    aggregate_by_field_name: escape(&facet.field_name),
                    alias: escape(&facet.display_field_name),
                    options_parameter_name,
                    ..Self::default()
                }
            }
            FacetBase::Range(facet) => {
                let ranges = match &facet.parameterized {
                    Some(ranges) => ranges
                        .iter()
                        .map(|range| range.to_rql(add_parameter))
                        .collect::<Result<Vec<_>>>()?,
                    None => facet.ranges.clone(),
                };
                Self {
                    alias: escape(&facet.display_field_name),
                    ranges: Some(ranges),
                    ..Self::default()
                }
            }
        };
        // Port of `ApplyAggregations`.
        for (aggregation, fields) in facet.aggregations().iter() {
            for field in fields {
                token.aggregations.push(FacetAggregationToken::new(
                    aggregation,
                    &field.name,
                    field.display_name.clone(),
                )?);
            }
        }
        Ok(token)
    }

    /// Port of `FacetToken.WriteTo`.
    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str("facet(");
        if let Some(id) = &self.facet_setup_document_id {
            writer.push_str("id('");
            writer.push_str(id);
            writer.push_str("'))");
            return;
        }
        let mut first_argument = false;
        if let Some(field) = &self.aggregate_by_field_name {
            writer.push_str(field);
        } else if let Some(ranges) = &self.ranges {
            writer.push_str(&ranges.join(", "));
        } else {
            first_argument = true;
        }
        for aggregation in &self.aggregations {
            if !first_argument {
                writer.push_str(", ");
            }
            first_argument = false;
            aggregation.write_to(writer);
        }
        if let Some(options) = self
            .options_parameter_name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
        {
            writer.push_str(", $");
            writer.push_str(options);
        }
        writer.push(')');
        let Some(alias) = self.alias.as_deref() else {
            return;
        };
        if alias.trim().is_empty() || self.aggregate_by_field_name.as_deref() == Some(alias) {
            return;
        }
        writer.push_str(" as ");
        writer.push_str(alias);
    }
}

/// Port of `FacetToken.FacetAggregationToken`: `sum(Field) as Name`.
#[derive(Debug, Clone, PartialEq)]
struct FacetAggregationToken {
    function: &'static str,
    field_name: String,
    field_display_name: Option<String>,
}

impl FacetAggregationToken {
    /// Port of `Max`, `Min`, `Average` and `Sum` (with `ApplyAggregations`' check).
    fn new(
        aggregation: &FacetAggregation,
        field_name: &str,
        field_display_name: Option<String>,
    ) -> Result<Self> {
        let function = match aggregation {
            FacetAggregation::Max => "max",
            FacetAggregation::Min => "min",
            FacetAggregation::Average => "avg",
            FacetAggregation::Sum => "sum",
            other => {
                return Err(Error::invalid_operation(format!(
                    "Unsupported aggregation method: {other}"
                )));
            }
        };
        if field_name.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'fieldName')",
            ));
        }
        Ok(Self {
            function,
            field_name: field_name.to_owned(),
            field_display_name,
        })
    }

    fn write_to(&self, writer: &mut String) {
        writer.push_str(self.function);
        writer.push('(');
        writer.push_str(&self.field_name);
        writer.push(')');
        if let Some(display) = self
            .field_display_name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
        {
            writer.push_str(" as ");
            write_field(writer, display);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::queries::facets::{
        Facet, FacetAggregationField, FacetOptions, RangeBuilder, RangeFacet,
    };

    fn write(facet: impl Into<FacetBase>) -> (String, Vec<ParameterValue>) {
        let mut parameters = Vec::new();
        let token = FacetToken::create(&facet.into(), &mut |value| {
            parameters.push(value);
            format!("p{}", parameters.len() - 1)
        })
        .unwrap();
        let mut rql = String::new();
        token.write_to(&mut rql);
        (rql, parameters)
    }

    #[test]
    fn writes_facets() {
        assert_eq!(write(Facet::new("Region")).0, "facet(Region)");
        assert_eq!(write(Facet::all_results()).0, "facet()");
        assert_eq!(
            write(Facet::new("Region").with_display_name("Region")).0,
            "facet(Region)"
        );
        assert_eq!(
            write(Facet::new("First Name").with_display_name("The Name")).0,
            "facet('First Name') as 'The Name'"
        );
        let (rql, parameters) = write(
            Facet::new("Region")
                .with_options(FacetOptions::new())
                .with_aggregation(
                    FacetAggregation::Sum,
                    FacetAggregationField::new("Age").with_display_name("Order"),
                ),
        );
        assert_eq!(rql, "facet(Region, sum(Age) as 'Order', $p0)");
        assert_eq!(parameters.len(), 1);
        assert_eq!(
            write(RangeFacet::new(["Age < 1", "Age >= 1"]).with_display_name("Ages")).0,
            "facet(Age < 1, Age >= 1) as Ages"
        );
        let (rql, parameters) = write(
            RangeFacet::from_ranges([RangeBuilder::for_path("Age").is_less_than(5)]).unwrap(),
        );
        assert_eq!(rql, "facet(Age < $p0)");
        assert_eq!(parameters, [ParameterValue::I32(5)]);
        let mut setup = String::new();
        FacetToken::for_setup("facets/1")
            .unwrap()
            .write_to(&mut setup);
        assert_eq!(setup, "facet(id('facets/1'))");
        assert!(FacetToken::for_setup(" ").is_err());
    }

    #[test]
    fn rejects_bad_aggregations() {
        let facet: FacetBase = Facet::new("Region")
            .with_aggregation(FacetAggregation::None, FacetAggregationField::new("Age"))
            .into();
        let error = FacetToken::create(&facet, &mut |_| String::new()).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Unsupported aggregation method: None")
        );
        let facet: FacetBase = Facet::new("Region")
            .with_aggregation(FacetAggregation::Sum, FacetAggregationField::new(""))
            .into();
        assert!(FacetToken::create(&facet, &mut |_| String::new()).is_err());
    }
}
