//! Port of `Raven.Client.Documents.Queries.Spatial`: the shapes and fields of spatial queries
//! ([`DocumentQuery::spatial`](crate::documents::session::DocumentQuery::spatial) and its
//! siblings).
//!
//! | C# | Rust |
//! |---|---|
//! | `DynamicSpatialField`, `PointField`, `WktField`, `DynamicSpatialFieldFactory<T>` | [`DynamicSpatialField`] ([`point`](DynamicSpatialField::point), [`wkt`](DynamicSpatialField::wkt)) |
//! | `SpatialCriteria`, `WktCriteria`, `CircleCriteria` | [`SpatialCriteria`] |
//! | `SpatialCriteriaFactory` | [`SpatialCriteriaFactory`] |
//!
//! `WktSanitizer` serves only the LINQ provider and isn't ported.

use crate::constants::documents::indexing::spatial::DEFAULT_DISTANCE_ERROR_PCT;
use crate::documents::indexes::spatial::{SpatialRelation, SpatialUnits};
use crate::documents::queries::FieldPath;
use crate::documents::queries::parameters::ParameterValue;
use crate::documents::session::tokens::{ShapeToken, WhereOperator, WhereOptions, WhereToken};
use crate::exceptions::{Error, Result};

/// Port of `DynamicSpatialField` (`PointField`, `WktField`): a spatial field computed at
/// query time from document fields, for dynamic (collection) queries.
///
/// ```
/// use ravendb_client::documents::queries::spatial::DynamicSpatialField;
///
/// let location = DynamicSpatialField::point("Latitude", "Longitude").round_to(10.0);
/// let shape = DynamicSpatialField::wkt("Shape");
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct DynamicSpatialField {
    kind: DynamicFieldKind,
    round_factor: f64,
}

#[derive(Debug, Clone, PartialEq)]
enum DynamicFieldKind {
    Point { latitude: String, longitude: String },
    Wkt(String),
}

impl DynamicSpatialField {
    /// Port of `PointField` (`DynamicSpatialFieldFactory.Point`): a point from a latitude
    /// and a longitude field (`spatial.point(Latitude, Longitude)`).
    pub fn point(latitude: impl Into<FieldPath>, longitude: impl Into<FieldPath>) -> Self {
        Self {
            kind: DynamicFieldKind::Point {
                latitude: latitude.into().into_string(),
                longitude: longitude.into().into_string(),
            },
            round_factor: 0.0,
        }
    }

    /// Port of `WktField` (`DynamicSpatialFieldFactory.Wkt`): a shape from a field holding
    /// WKT text (`spatial.wkt(Shape)`).
    pub fn wkt(wkt: impl Into<FieldPath>) -> Self {
        Self {
            kind: DynamicFieldKind::Wkt(wkt.into().into_string()),
            round_factor: 0.0,
        }
    }

    /// Port of `RoundTo`: distances are rounded to multiples of `factor` when ordering by
    /// distance (`0` doesn't round).
    #[must_use]
    pub fn round_to(mut self, factor: f64) -> Self {
        self.round_factor = factor;
        self
    }

    /// Port of `RoundFactor`.
    pub fn round_factor(&self) -> f64 {
        self.round_factor
    }

    /// Port of `ToField`: the RQL of the field, with the field names made valid by
    /// `ensure_valid_field_name`.
    pub(crate) fn to_field(
        &self,
        ensure_valid_field_name: impl Fn(&str, bool) -> String,
    ) -> String {
        match &self.kind {
            DynamicFieldKind::Point {
                latitude,
                longitude,
            } => format!(
                "spatial.point({}, {})",
                ensure_valid_field_name(latitude, false),
                ensure_valid_field_name(longitude, false)
            ),
            DynamicFieldKind::Wkt(wkt) => {
                format!("spatial.wkt({})", ensure_valid_field_name(wkt, false))
            }
        }
    }
}

/// Port of `SpatialCriteria` (`WktCriteria`, `CircleCriteria`): a spatial condition, from a
/// [`SpatialCriteriaFactory`].
///
/// The units and the allowed distance error default to C#'s (no units: the index's;
/// `0.025`); set them with [`units`](Self::units) and
/// [`distance_error_pct`](Self::distance_error_pct).
#[derive(Debug, Clone, PartialEq)]
pub struct SpatialCriteria {
    relation: SpatialRelation,
    distance_error_pct: f64,
    shape: CriteriaShape,
}

#[derive(Debug, Clone, PartialEq)]
enum CriteriaShape {
    Wkt {
        shape_wkt: String,
        units: Option<SpatialUnits>,
    },
    Circle {
        radius: f64,
        latitude: f64,
        longitude: f64,
        units: Option<SpatialUnits>,
    },
}

impl SpatialCriteria {
    fn wkt(shape_wkt: String, relation: SpatialRelation) -> Self {
        Self {
            relation,
            distance_error_pct: DEFAULT_DISTANCE_ERROR_PCT,
            shape: CriteriaShape::Wkt {
                shape_wkt,
                units: None,
            },
        }
    }

    /// The units of the shape: the radius of a circle, or the distances in a WKT shape
    /// (`spatial.circle(…, 'Kilometers')`).
    #[must_use]
    pub fn units(mut self, units: SpatialUnits) -> Self {
        match &mut self.shape {
            CriteriaShape::Wkt { units: u, .. } | CriteriaShape::Circle { units: u, .. } => {
                *u = Some(units);
            }
        }
        self
    }

    /// Port of `distErrorPercent`: the error allowed in the shape's distances, as a fraction
    /// of its size (`0.025` by default).
    #[must_use]
    pub fn distance_error_pct(mut self, distance_error_pct: f64) -> Self {
        self.distance_error_pct = distance_error_pct;
        self
    }

    /// Port of `ToQueryToken`: the condition on `field_name`, adding the shape's parameters
    /// with `add_query_parameter`.
    pub(crate) fn to_query_token(
        &self,
        field_name: String,
        add_query_parameter: &mut dyn FnMut(ParameterValue) -> String,
    ) -> Result<WhereToken> {
        let where_operator = where_operator(&self.relation)?;
        let shape = match &self.shape {
            CriteriaShape::Wkt { shape_wkt, units } => ShapeToken::wkt(
                &add_query_parameter(ParameterValue::String(shape_wkt.clone())),
                units.as_ref(),
            ),
            CriteriaShape::Circle {
                radius,
                latitude,
                longitude,
                units,
            } => {
                let radius = add_query_parameter(ParameterValue::F64(*radius));
                let latitude = add_query_parameter(ParameterValue::F64(*latitude));
                let longitude = add_query_parameter(ParameterValue::F64(*longitude));
                ShapeToken::circle(&radius, &latitude, &longitude, units.as_ref())
            }
        };
        Ok(WhereToken::create(
            where_operator,
            field_name,
            None,
            Some(WhereOptions::shape(shape, self.distance_error_pct)),
        ))
    }
}

/// The `where` operator of a spatial relation (the switch in `ToQueryToken` and `Spatial`).
pub(crate) fn where_operator(relation: &SpatialRelation) -> Result<WhereOperator> {
    match relation {
        SpatialRelation::Within => Ok(WhereOperator::SpatialWithin),
        SpatialRelation::Contains => Ok(WhereOperator::SpatialContains),
        SpatialRelation::Disjoint => Ok(WhereOperator::SpatialDisjoint),
        SpatialRelation::Intersects => Ok(WhereOperator::SpatialIntersects),
        other => Err(Error::invalid_argument(format!(
            "Unsupported spatial relation: {other:?}"
        ))),
    }
}

/// Port of `SpatialCriteriaFactory`: builds the [`SpatialCriteria`] of
/// [`DocumentQuery::spatial`](crate::documents::session::DocumentQuery::spatial).
///
/// ```no_run
/// # use ravendb_client::prelude::*;
/// # use ravendb_client::documents::indexes::spatial::SpatialUnits;
/// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
/// let nearby: Vec<serde_json::Value> = session
///     .query_index::<serde_json::Value>("Events/ByLocation")
///     .spatial("Location", |f| f.within_radius(10.0, 32.1, -85.4).units(SpatialUnits::Kilometers))
///     .as_projection()
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct SpatialCriteriaFactory;

impl SpatialCriteriaFactory {
    /// Port of `RelatesToShape`: the field relates to the WKT shape as `relation` says.
    pub fn relates_to_shape(
        &self,
        shape_wkt: impl Into<String>,
        relation: SpatialRelation,
    ) -> SpatialCriteria {
        SpatialCriteria::wkt(shape_wkt.into(), relation)
    }

    /// Port of `Intersects`.
    pub fn intersects(&self, shape_wkt: impl Into<String>) -> SpatialCriteria {
        self.relates_to_shape(shape_wkt, SpatialRelation::Intersects)
    }

    /// Port of `Contains`.
    pub fn contains(&self, shape_wkt: impl Into<String>) -> SpatialCriteria {
        self.relates_to_shape(shape_wkt, SpatialRelation::Contains)
    }

    /// Port of `Disjoint`.
    pub fn disjoint(&self, shape_wkt: impl Into<String>) -> SpatialCriteria {
        self.relates_to_shape(shape_wkt, SpatialRelation::Disjoint)
    }

    /// Port of `Within`.
    pub fn within(&self, shape_wkt: impl Into<String>) -> SpatialCriteria {
        self.relates_to_shape(shape_wkt, SpatialRelation::Within)
    }

    /// Port of `WithinRadius`: within `radius` of the point (in the index's units unless
    /// [`units`](SpatialCriteria::units) says otherwise).
    pub fn within_radius(&self, radius: f64, latitude: f64, longitude: f64) -> SpatialCriteria {
        SpatialCriteria {
            relation: SpatialRelation::Within,
            distance_error_pct: DEFAULT_DISTANCE_ERROR_PCT,
            shape: CriteriaShape::Circle {
                radius,
                latitude,
                longitude,
                units: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(criteria: &SpatialCriteria) -> String {
        let mut count = 0;
        let mut add = |_: ParameterValue| {
            count += 1;
            format!("p{}", count - 1)
        };
        let token = criteria
            .to_query_token("Location".into(), &mut add)
            .unwrap();
        let mut out = String::new();
        token.write_to(&mut out);
        out
    }

    #[test]
    fn criteria_write_like_csharp() {
        let f = SpatialCriteriaFactory;
        assert_eq!(
            token(&f.within_radius(1.0, 2.0, 3.0)),
            "spatial.within(Location, spatial.circle($p0, $p1, $p2))"
        );
        assert_eq!(
            token(
                &f.within_radius(1.0, 2.0, 3.0)
                    .units(SpatialUnits::Miles)
                    .distance_error_pct(0.05)
            ),
            "spatial.within(Location, spatial.circle($p0, $p1, $p2, 'Miles'), 0.05)"
        );
        assert_eq!(
            token(&f.contains("POINT(1 2)").units(SpatialUnits::Kilometers)),
            "spatial.contains(Location, spatial.wkt($p0, 'Kilometers'))"
        );
        let unknown = f.relates_to_shape("POINT(1 2)", SpatialRelation::Unknown("Near".into()));
        assert!(
            unknown
                .to_query_token("x".into(), &mut |_| String::new())
                .is_err()
        );
    }

    #[test]
    fn dynamic_fields_write_like_csharp() {
        let ensure = |name: &str, _: bool| name.to_owned();
        assert_eq!(
            DynamicSpatialField::point("Lat", "Lng").to_field(ensure),
            "spatial.point(Lat, Lng)"
        );
        let field = DynamicSpatialField::wkt("Shape").round_to(0.5);
        assert_eq!(field.to_field(ensure), "spatial.wkt(Shape)");
        assert!((field.round_factor() - 0.5).abs() < f64::EPSILON);
    }
}
