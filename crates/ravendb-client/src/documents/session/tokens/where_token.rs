//! Ports of `WhereToken.cs`, `WhereOperator.cs` and `ShapeToken.cs`.
//!
//! `WhereToken.AddAlias` (and its `VectorSearchToken` and `MoreLikeThisToken` overrides) is
//! used only by the LINQ provider and is not ported.

use super::vector_search::{self, VectorSearchOptionsToken};
use super::write_field;
use crate::constants::documents::indexing::spatial::DEFAULT_DISTANCE_ERROR_PCT;
use crate::documents::indexes::spatial::SpatialUnits;
use crate::documents::queries::SearchOperator;
use crate::documents::queries::hash_calculator::dotnet_decimal;
use crate::documents::queries::parameters::dotnet_double;

/// Port of `WhereOperator`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WhereOperator {
    Equals,
    NotEquals,
    GreaterThan,
    GreaterThanOrEqual,
    LessThan,
    LessThanOrEqual,
    In,
    AllIn,
    Between,
    Search,
    Lucene,
    StartsWith,
    EndsWith,
    Exists,
    SpatialWithin,
    SpatialContains,
    SpatialDisjoint,
    SpatialIntersects,
    Regex,
    /// `Vector_Search` (RavenDB 7.2), written by [`super::vector_search`].
    VectorSearch,
}

/// Port of `WhereToken.MethodsType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MethodsType {
    CmpXchg,
    Now,
    Today,
}

/// Port of `WhereToken.WhereMethodCall`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WhereMethodCall {
    pub(crate) method_type: MethodsType,
    pub(crate) parameters: Vec<String>,
    pub(crate) property: Option<String>,
}

/// Port of `ShapeToken`: a spatial shape (`spatial.circle(…)` or `spatial.wkt(…)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShapeToken(String);

impl ShapeToken {
    fn units(units: Option<&SpatialUnits>) -> String {
        match units {
            None => String::new(),
            Some(SpatialUnits::Kilometers) => ", 'Kilometers'".to_owned(),
            Some(_) => ", 'Miles'".to_owned(),
        }
    }

    /// Port of `ShapeToken.Circle`.
    pub(crate) fn circle(
        radius_parameter: &str,
        latitude_parameter: &str,
        longitude_parameter: &str,
        radius_units: Option<&SpatialUnits>,
    ) -> Self {
        Self(format!(
            "spatial.circle(${radius_parameter}, ${latitude_parameter}, ${longitude_parameter}{})",
            Self::units(radius_units)
        ))
    }

    /// Port of `ShapeToken.Wkt`.
    pub(crate) fn wkt(shape_wkt_parameter: &str, units: Option<&SpatialUnits>) -> Self {
        Self(format!(
            "spatial.wkt(${shape_wkt_parameter}{})",
            Self::units(units)
        ))
    }

    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str(&self.0);
    }
}

/// Port of `WhereToken.WhereOptions`.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct WhereOptions {
    pub(crate) search_operator: Option<SearchOperator>,
    pub(crate) from_parameter_name: Option<String>,
    pub(crate) to_parameter_name: Option<String>,
    pub(crate) boost: Option<f64>,
    pub(crate) fuzzy: Option<f64>,
    pub(crate) proximity: Option<i32>,
    pub(crate) exact: bool,
    pub(crate) method: Option<WhereMethodCall>,
    pub(crate) where_shape: Option<ShapeToken>,
    pub(crate) distance_error_pct: f64,
    /// The options of a `VectorSearchToken`.
    pub(crate) vector: Option<Box<VectorSearchOptionsToken>>,
}

impl WhereOptions {
    /// Port of `WhereOptions(bool exact)`.
    pub(crate) fn exact(exact: bool) -> Self {
        Self {
            exact,
            ..Self::default()
        }
    }

    /// Port of `WhereOptions(bool exact, string from, string to)`.
    pub(crate) fn between(exact: bool, from: String, to: String) -> Self {
        Self {
            exact,
            from_parameter_name: Some(from),
            to_parameter_name: Some(to),
            ..Self::default()
        }
    }

    /// Port of `WhereOptions(SearchOperator search)`.
    pub(crate) fn search(search: SearchOperator) -> Self {
        Self {
            search_operator: Some(search),
            ..Self::default()
        }
    }

    /// Port of `WhereOptions(ShapeToken shape, double distance)`.
    pub(crate) fn shape(shape: ShapeToken, distance_error_pct: f64) -> Self {
        Self {
            where_shape: Some(shape),
            distance_error_pct,
            ..Self::default()
        }
    }

    /// Port of `WhereOptions(MethodsType, string[], string, bool)`.
    pub(crate) fn method(
        method_type: MethodsType,
        parameters: Vec<String>,
        property: Option<String>,
        exact: bool,
    ) -> Self {
        Self {
            method: Some(WhereMethodCall {
                method_type,
                parameters,
                property,
            }),
            exact,
            ..Self::default()
        }
    }
}

/// Port of `WhereToken`: one condition of `where` or `filter`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WhereToken {
    pub(crate) field_name: String,
    pub(crate) where_operator: WhereOperator,
    pub(crate) parameter_name: Option<String>,
    pub(crate) options: WhereOptions,
}

impl WhereToken {
    /// Port of `WhereToken.Create`.
    pub(crate) fn create(
        where_operator: WhereOperator,
        field_name: String,
        parameter_name: Option<String>,
        options: Option<WhereOptions>,
    ) -> Self {
        Self {
            field_name,
            where_operator,
            parameter_name,
            options: options.unwrap_or_default(),
        }
    }

    fn write_method(&self, writer: &mut String) -> bool {
        let Some(method) = &self.options.method else {
            return false;
        };
        match method.method_type {
            MethodsType::CmpXchg => writer.push_str("cmpxchg("),
            MethodsType::Now => {
                // Only the offset, and no access path.
                writer.push_str("now(");
                if let Some(offset) = method.parameters.first() {
                    writer.push('$');
                    writer.push_str(offset);
                }
                writer.push(')');
                return true;
            }
            MethodsType::Today => {
                writer.push_str("today()");
                return true;
            }
        }
        for (i, parameter) in method.parameters.iter().enumerate() {
            if i > 0 {
                writer.push(',');
            }
            writer.push('$');
            writer.push_str(parameter);
        }
        writer.push(')');
        if let Some(property) = &method.property {
            writer.push('.');
            writer.push_str(property);
        }
        true
    }

    /// Port of `WriteTo`.
    pub(crate) fn write_to(&self, writer: &mut String) {
        if let Some(vector) = &self.options.vector {
            vector_search::write_to(self, vector, writer);
            return;
        }
        let options = &self.options;
        if options.boost.is_some() {
            writer.push_str("boost(");
        }
        if options.fuzzy.is_some() {
            writer.push_str("fuzzy(");
        }
        if options.proximity.is_some() {
            writer.push_str("proximity(");
        }
        if options.exact {
            writer.push_str("exact(");
        }
        match self.where_operator {
            WhereOperator::Search => writer.push_str("search("),
            WhereOperator::Lucene => writer.push_str("lucene("),
            WhereOperator::StartsWith => writer.push_str("startsWith("),
            WhereOperator::EndsWith => writer.push_str("endsWith("),
            WhereOperator::Exists => writer.push_str("exists("),
            WhereOperator::SpatialWithin => writer.push_str("spatial.within("),
            WhereOperator::SpatialContains => writer.push_str("spatial.contains("),
            WhereOperator::SpatialDisjoint => writer.push_str("spatial.disjoint("),
            WhereOperator::SpatialIntersects => writer.push_str("spatial.intersects("),
            WhereOperator::Regex => writer.push_str("regex("),
            WhereOperator::VectorSearch => writer.push_str("vector.search("),
            _ => {}
        }
        self.write_inner_where(writer);
        if options.exact {
            writer.push(')');
        }
        if let Some(proximity) = options.proximity {
            writer.push_str(", ");
            writer.push_str(&proximity.to_string());
            writer.push(')');
        }
        if let Some(fuzzy) = options.fuzzy {
            writer.push_str(", ");
            writer.push_str(&dotnet_decimal(fuzzy));
            writer.push(')');
        }
        if let Some(boost) = options.boost {
            writer.push_str(", ");
            writer.push_str(&dotnet_decimal(boost));
            writer.push(')');
        }
    }

    fn write_inner_where(&self, writer: &mut String) {
        write_field(writer, &self.field_name);
        let operator = match self.where_operator {
            WhereOperator::Equals => " = ",
            WhereOperator::NotEquals => " != ",
            WhereOperator::GreaterThan => " > ",
            WhereOperator::GreaterThanOrEqual => " >= ",
            WhereOperator::LessThan => " < ",
            WhereOperator::LessThanOrEqual => " <= ",
            _ => {
                self.special_operator(writer);
                return;
            }
        };
        writer.push_str(operator);
        if !self.write_method(writer) {
            writer.push('$');
            writer.push_str(self.parameter());
        }
    }

    fn parameter(&self) -> &str {
        self.parameter_name.as_deref().unwrap_or_default()
    }

    fn special_operator(&self, writer: &mut String) {
        let options = &self.options;
        match self.where_operator {
            WhereOperator::In => {
                writer.push_str(" in ($");
                writer.push_str(self.parameter());
                writer.push(')');
            }
            WhereOperator::AllIn => {
                writer.push_str(" all in ($");
                writer.push_str(self.parameter());
                writer.push(')');
            }
            WhereOperator::Between => {
                writer.push_str(" between $");
                writer.push_str(options.from_parameter_name.as_deref().unwrap_or_default());
                writer.push_str(" and $");
                writer.push_str(options.to_parameter_name.as_deref().unwrap_or_default());
            }
            WhereOperator::Search => {
                writer.push_str(", $");
                writer.push_str(self.parameter());
                if options.search_operator == Some(SearchOperator::And) {
                    writer.push_str(", and");
                }
                writer.push(')');
            }
            WhereOperator::Lucene
            | WhereOperator::StartsWith
            | WhereOperator::EndsWith
            | WhereOperator::Regex => {
                writer.push_str(", $");
                writer.push_str(self.parameter());
                writer.push(')');
            }
            WhereOperator::Exists => writer.push(')'),
            WhereOperator::SpatialWithin
            | WhereOperator::SpatialContains
            | WhereOperator::SpatialDisjoint
            | WhereOperator::SpatialIntersects => {
                writer.push_str(", ");
                if let Some(shape) = &options.where_shape {
                    shape.write_to(writer);
                }
                if !almost_equals(options.distance_error_pct, DEFAULT_DISTANCE_ERROR_PCT) {
                    writer.push_str(", ");
                    writer.push_str(&dotnet_double(options.distance_error_pct));
                }
                writer.push(')');
            }
            _ => {}
        }
    }
}

/// Port of Sparrow's `NumberExtensions.AlmostEquals`: equal within one unit in the last
/// place.
fn almost_equals(a: f64, b: f64) -> bool {
    #[allow(
        clippy::float_cmp,
        reason = "exact equality is the first check, as in C#"
    )]
    let equal = a == b;
    equal
        || (a.is_sign_negative() == b.is_sign_negative() && a.to_bits().abs_diff(b.to_bits()) <= 1)
}
