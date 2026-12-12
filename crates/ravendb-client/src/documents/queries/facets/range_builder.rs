//! The ranges of a range facet: RQL conditions, or bounds built with [`RangeBuilder`].
//!
//! C# builds ranges from expressions (`RangeFacet<T>.Parse`: `x => x.Age >= 18 && x.Age <
//! 65`). Rust takes the RQL text, or a `RangeBuilder`, ported from the MIT Node.js and Java
//! clients' `RangeBuilder`, which writes what C#'s parser writes: `Age >= $p0 and Age <
//! $p1`, or `Age between $p0 and $p1` when both bounds are inclusive.

use crate::documents::indexes::number_util;
use crate::documents::queries::parameters::{
    ParameterValue, dotnet_double, dotnet_single, to_parameter,
};
use crate::exceptions::{Error, Result};
use serde::Serialize;
use std::cmp::Ordering;

/// One bound of a range.
#[derive(Debug, Clone, PartialEq)]
struct Bound {
    value: ParameterValue,
    inclusive: bool,
}

/// A range of a range facet, from [`RangeBuilder::for_path`]: `Age < 18`, `Age >= 18 and
/// Age < 65`.
///
/// Each method returns a new builder; setting a bound twice fails when the facet is built.
///
/// ```
/// use ravendb_client::documents::queries::facets::RangeBuilder;
///
/// let teens = RangeBuilder::for_path("Age").is_greater_than_or_equal_to(13).is_less_than(20);
/// let adults = RangeBuilder::for_path("Age").is_greater_than_or_equal_to(20);
/// # let _ = (teens, adults);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct RangeBuilder {
    path: String,
    less: Option<Bound>,
    greater: Option<Bound>,
    error: Option<String>,
}

impl RangeBuilder {
    /// A range over the field `path`.
    pub fn for_path(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            less: None,
            greater: None,
            error: None,
        }
    }

    fn with_bound(mut self, less: bool, value: &impl Serialize, inclusive: bool) -> Self {
        if self.error.is_some() {
            return self;
        }
        let slot = if less {
            &mut self.less
        } else {
            &mut self.greater
        };
        if slot.is_some() {
            self.error = Some(if less {
                "Less bound was already set".to_owned()
            } else {
                "Greater bound was already set".to_owned()
            });
            return self;
        }
        match to_parameter(value) {
            Ok(value) => *slot = Some(Bound { value, inclusive }),
            Err(error) => self.error = Some(error.to_string()),
        }
        self
    }

    /// `path < value`.
    pub fn is_less_than(self, value: impl Serialize) -> Self {
        self.with_bound(true, &value, false)
    }

    /// `path <= value`.
    pub fn is_less_than_or_equal_to(self, value: impl Serialize) -> Self {
        self.with_bound(true, &value, true)
    }

    /// `path > value`.
    pub fn is_greater_than(self, value: impl Serialize) -> Self {
        self.with_bound(false, &value, false)
    }

    /// `path >= value`.
    pub fn is_greater_than_or_equal_to(self, value: impl Serialize) -> Self {
        self.with_bound(false, &value, true)
    }

    /// The RQL of the range, each value written by `value` (a parameter or a literal), as
    /// C#'s `RangeFacet<T>.Parse` writes it.
    fn render(&self, value: &mut dyn FnMut(&ParameterValue) -> Result<String>) -> Result<String> {
        if let Some(error) = &self.error {
            return Err(Error::invalid_operation(error.clone()));
        }
        match (&self.greater, &self.less) {
            (None, None) => Err(Error::invalid_operation("Bounds were not set")),
            (Some(bound), None) | (None, Some(bound)) => {
                let operator = operator(bound, self.less.is_some());
                Ok(format!("{} {operator} {}", self.path, value(&bound.value)?))
            }
            (Some(greater), Some(less)) => {
                if compare(&greater.value, &less.value) == Some(Ordering::Greater) {
                    return Err(Error::invalid_operation(format!(
                        "Invalid range: {}..{}",
                        display(&greater.value),
                        display(&less.value)
                    )));
                }
                if greater.inclusive && less.inclusive {
                    let low = value(&greater.value)?;
                    let high = value(&less.value)?;
                    return Ok(format!("{} between {low} and {high}", self.path));
                }
                let low = value(&greater.value)?;
                let high = value(&less.value)?;
                Ok(format!(
                    "{path} {} {low} and {path} {} {high}",
                    operator(greater, false),
                    operator(less, true),
                    path = self.path
                ))
            }
        }
    }
}

fn operator(bound: &Bound, less: bool) -> &'static str {
    match (less, bound.inclusive) {
        (true, false) => "<",
        (true, true) => "<=",
        (false, false) => ">",
        (false, true) => ">=",
    }
}

fn as_number(value: &ParameterValue) -> Option<f64> {
    #[allow(clippy::cast_precision_loss)]
    Some(match value {
        ParameterValue::I8(v) => f64::from(*v),
        ParameterValue::I16(v) => f64::from(*v),
        ParameterValue::I32(v) => f64::from(*v),
        ParameterValue::I64(v) => *v as f64,
        ParameterValue::U8(v) => f64::from(*v),
        ParameterValue::U16(v) => f64::from(*v),
        ParameterValue::U32(v) => f64::from(*v),
        ParameterValue::U64(v) => *v as f64,
        ParameterValue::F32(v) => f64::from(*v),
        ParameterValue::F64(v) | ParameterValue::Decimal(v) => *v,
        _ => return None,
    })
}

/// C#'s `IComparable.CompareTo` check of the two bounds.
fn compare(left: &ParameterValue, right: &ParameterValue) -> Option<Ordering> {
    match (left, right) {
        (ParameterValue::String(l), ParameterValue::String(r)) => Some(l.cmp(r)),
        _ => as_number(left)?.partial_cmp(&as_number(right)?),
    }
}

/// A value as C#'s `object.ToString()` writes it (for the invalid range message).
fn display(value: &ParameterValue) -> String {
    match value {
        ParameterValue::String(s) => s.clone(),
        ParameterValue::F64(v) | ParameterValue::Decimal(v) => dotnet_double(*v),
        ParameterValue::F32(v) => dotnet_single(*v),
        other => other.to_json().to_string(),
    }
}

/// Port of `RangeFacet<T>.DefaultGetStringValue`: a value written into the range text.
fn literal(value: &ParameterValue) -> Result<String> {
    Ok(match value {
        ParameterValue::Null => "null".to_owned(),
        ParameterValue::String(s) => format!("'{}'", s.replace('\'', "''")),
        ParameterValue::I8(v) => number_util::long_to_string(i64::from(*v)),
        ParameterValue::I16(v) => number_util::long_to_string(i64::from(*v)),
        ParameterValue::I32(v) => number_util::long_to_string(i64::from(*v)),
        ParameterValue::I64(v) => number_util::long_to_string(*v),
        ParameterValue::U8(v) => number_util::long_to_string(i64::from(*v)),
        ParameterValue::U16(v) => number_util::long_to_string(i64::from(*v)),
        ParameterValue::U32(v) => number_util::long_to_string(i64::from(*v)),
        ParameterValue::U64(v) => v.to_string(),
        ParameterValue::F32(v) => number_util::float_to_string(*v),
        ParameterValue::F64(v) | ParameterValue::Decimal(v) => number_util::double_to_string(*v),
        other => {
            let kind = match other {
                ParameterValue::Bool(_) => "Boolean",
                ParameterValue::Char(_) => "Char",
                ParameterValue::Seq(_) => "Array",
                _ => "Object",
            };
            return Err(Error::invalid_operation(format!(
                "Unable to parse the given type {kind}, into a facet range!!! "
            )));
        }
    })
}

#[derive(Debug, Clone, PartialEq)]
enum RangeKind {
    Rql(String),
    Builder(RangeBuilder),
}

/// A range of a [`RangeFacet`](super::RangeFacet): an RQL condition (`"Age < 18"`, from a
/// string) or a [`RangeBuilder`].
#[derive(Debug, Clone, PartialEq)]
pub struct FacetRange(RangeKind);

impl FacetRange {
    /// Whether the range holds values to send as parameters.
    pub(crate) fn has_values(&self) -> bool {
        matches!(self.0, RangeKind::Builder(_))
    }

    /// The range with its values written out (C#'s `RangeFacet<T>` to `RangeFacet`).
    pub(crate) fn to_literal(&self) -> Result<String> {
        match &self.0 {
            RangeKind::Rql(rql) => Ok(rql.clone()),
            RangeKind::Builder(builder) => builder.render(&mut |value| literal(value)),
        }
    }

    /// The range with its values as query parameters, added by `add_parameter`.
    pub(crate) fn to_rql(
        &self,
        add_parameter: &mut dyn FnMut(ParameterValue) -> String,
    ) -> Result<String> {
        match &self.0 {
            RangeKind::Rql(rql) => Ok(rql.clone()),
            RangeKind::Builder(builder) => {
                builder.render(&mut |value| Ok(format!("${}", add_parameter(value.clone()))))
            }
        }
    }
}

impl From<RangeBuilder> for FacetRange {
    fn from(builder: RangeBuilder) -> Self {
        FacetRange(RangeKind::Builder(builder))
    }
}

impl From<String> for FacetRange {
    fn from(rql: String) -> Self {
        FacetRange(RangeKind::Rql(rql))
    }
}

impl From<&str> for FacetRange {
    fn from(rql: &str) -> Self {
        FacetRange(RangeKind::Rql(rql.to_owned()))
    }
}

impl From<&String> for FacetRange {
    fn from(rql: &String) -> Self {
        FacetRange(RangeKind::Rql(rql.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parameters(range: &FacetRange) -> (String, Vec<ParameterValue>) {
        let mut values = Vec::new();
        let rql = range
            .to_rql(&mut |value| {
                values.push(value);
                format!("p{}", values.len() - 1)
            })
            .unwrap();
        (rql, values)
    }

    #[test]
    fn writes_ranges_like_csharp_range_facet_parse() {
        let range: FacetRange = RangeBuilder::for_path("Age").is_less_than(18).into();
        assert_eq!(
            parameters(&range),
            ("Age < $p0".to_owned(), vec![ParameterValue::I32(18)])
        );
        assert_eq!(range.to_literal().unwrap(), "Age < 18");

        let range: FacetRange = RangeBuilder::for_path("Age")
            .is_less_than(65)
            .is_greater_than_or_equal_to(18)
            .into();
        assert_eq!(parameters(&range).0, "Age >= $p0 and Age < $p1");
        assert_eq!(range.to_literal().unwrap(), "Age >= 18 and Age < 65");

        let range: FacetRange = RangeBuilder::for_path("Age")
            .is_greater_than_or_equal_to(18)
            .is_less_than_or_equal_to(65)
            .into();
        assert_eq!(parameters(&range).0, "Age between $p0 and $p1");

        let range: FacetRange = RangeBuilder::for_path("Price").is_greater_than(1.5).into();
        assert_eq!(range.to_literal().unwrap(), "Price > 1.5");
        let range: FacetRange = RangeBuilder::for_path("Name").is_less_than("it's").into();
        assert_eq!(range.to_literal().unwrap(), "Name < 'it''s'");
    }

    #[test]
    fn fails_like_csharp_and_node() {
        let check = |builder: RangeBuilder, message: &str| {
            let error = FacetRange::from(builder)
                .to_literal()
                .unwrap_err()
                .to_string();
            assert!(error.contains(message), "{error}");
        };
        check(RangeBuilder::for_path("Age"), "Bounds were not set");
        check(
            RangeBuilder::for_path("Age")
                .is_less_than(1)
                .is_less_than(2),
            "Less bound was already set",
        );
        check(
            RangeBuilder::for_path("Age")
                .is_greater_than(1)
                .is_greater_than_or_equal_to(2),
            "Greater bound was already set",
        );
        check(
            RangeBuilder::for_path("Age")
                .is_greater_than(65)
                .is_less_than(18),
            "Invalid range: 65..18",
        );
        check(
            RangeBuilder::for_path("Active").is_less_than(true),
            "Unable to parse the given type Boolean",
        );
    }
}
