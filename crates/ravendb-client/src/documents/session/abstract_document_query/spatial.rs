//! Spatial conditions and ordering: port of `AbstractDocumentQuery.Spatial.cs`.

use super::AbstractDocumentQuery;
use crate::documents::indexes::spatial::{SpatialRelation, SpatialUnits};
use crate::documents::queries::parameters::ParameterValue;
use crate::documents::queries::spatial::{DynamicSpatialField, SpatialCriteria, where_operator};
use crate::documents::session::tokens::{
    OrderByToken, ShapeToken, WhereOperator, WhereOptions, WhereToken,
};
use crate::exceptions::{Error, Result};

impl AbstractDocumentQuery<'_> {
    /// Port of `WithinRadiusOf`.
    pub(crate) fn within_radius_of(
        &mut self,
        field_name: &str,
        radius: f64,
        latitude: f64,
        longitude: f64,
        radius_units: Option<&SpatialUnits>,
        distance_error_pct: f64,
    ) -> Result<()> {
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.append_operator_if_needed()?;
        self.negate_if_needed(Some(&field_name))?;
        let radius = self.add_query_parameter(ParameterValue::F64(radius));
        let latitude = self.add_query_parameter(ParameterValue::F64(latitude));
        let longitude = self.add_query_parameter(ParameterValue::F64(longitude));
        let shape = ShapeToken::circle(&radius, &latitude, &longitude, radius_units);
        self.push_where(WhereToken::create(
            WhereOperator::SpatialWithin,
            field_name,
            None,
            Some(WhereOptions::shape(shape, distance_error_pct)),
        ))
    }

    /// Port of `Spatial(fieldName, shapeWkt, relation, units, distErrorPercent)`.
    pub(crate) fn spatial_shape(
        &mut self,
        field_name: &str,
        shape_wkt: &str,
        relation: &SpatialRelation,
        units: Option<&SpatialUnits>,
        distance_error_pct: f64,
    ) -> Result<()> {
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.append_operator_if_needed()?;
        self.negate_if_needed(Some(&field_name))?;
        let shape = ShapeToken::wkt(
            &self.add_query_parameter(ParameterValue::String(shape_wkt.to_owned())),
            units,
        );
        let where_operator = where_operator(relation)?;
        self.push_where(WhereToken::create(
            where_operator,
            field_name,
            None,
            Some(WhereOptions::shape(shape, distance_error_pct)),
        ))
    }

    /// Port of `Spatial(DynamicSpatialField, SpatialCriteria)`.
    pub(crate) fn spatial_dynamic(
        &mut self,
        field: &DynamicSpatialField,
        criteria: &SpatialCriteria,
    ) -> Result<()> {
        self.assert_is_dynamic_query(field, "Spatial")?;
        self.append_operator_if_needed()?;
        self.negate_if_needed(None)?;
        let field_name = field.to_field(|name, nested| self.ensure_valid_field_name(name, nested));
        self.push_criteria(field_name, criteria)
    }

    /// Port of `Spatial(string fieldName, SpatialCriteria)`.
    pub(crate) fn spatial(&mut self, field_name: &str, criteria: &SpatialCriteria) -> Result<()> {
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.append_operator_if_needed()?;
        self.negate_if_needed(Some(&field_name))?;
        self.push_criteria(field_name, criteria)
    }

    fn push_criteria(&mut self, field_name: String, criteria: &SpatialCriteria) -> Result<()> {
        let parameters = &mut self.parameters;
        let token = criteria.to_query_token(field_name, &mut |value| {
            super::add_parameter_to(parameters, value)
        })?;
        self.push_where(token)
    }

    /// Port of `OrderByDistance(DynamicSpatialField, latitude, longitude)` and its
    /// descending twin.
    pub(crate) fn order_by_distance_dynamic_point(
        &mut self,
        field: &DynamicSpatialField,
        latitude: f64,
        longitude: f64,
        descending: bool,
    ) -> Result<()> {
        let method = if descending {
            "OrderByDistanceDescending"
        } else {
            "OrderByDistance"
        };
        self.assert_is_dynamic_query(field, method)?;
        let field_name = field.to_field(|name, nested| self.ensure_valid_field_name(name, nested));
        self.order_by_distance_point(
            &field_name,
            latitude,
            longitude,
            field.round_factor(),
            descending,
        )
    }

    /// Port of `OrderByDistance(DynamicSpatialField, shapeWkt)` and its descending twin.
    pub(crate) fn order_by_distance_dynamic_wkt(
        &mut self,
        field: &DynamicSpatialField,
        shape_wkt: &str,
        descending: bool,
    ) -> Result<()> {
        let method = if descending {
            "OrderByDistanceDescending"
        } else {
            "OrderByDistance"
        };
        self.assert_is_dynamic_query(field, method)?;
        let field_name = field.to_field(|name, nested| self.ensure_valid_field_name(name, nested));
        self.order_by_distance_wkt(&field_name, shape_wkt, field.round_factor(), descending)
    }

    /// Port of `OrderByDistance(fieldName, latitude, longitude, roundFactor)` and its
    /// descending twin. As in C#, the field name is used as given.
    pub(crate) fn order_by_distance_point(
        &mut self,
        field_name: &str,
        latitude: f64,
        longitude: f64,
        round_factor: f64,
        descending: bool,
    ) -> Result<()> {
        let round_factor = self.round_factor_parameter(round_factor);
        let latitude = self.add_query_parameter(ParameterValue::F64(latitude));
        let longitude = self.add_query_parameter(ParameterValue::F64(longitude));
        self.push_order_by(OrderByToken::create_distance_point(
            field_name,
            &latitude,
            &longitude,
            round_factor.as_deref(),
            descending,
        ))
    }

    /// Port of `OrderByDistance(fieldName, shapeWkt, roundFactor)` and its descending twin.
    pub(crate) fn order_by_distance_wkt(
        &mut self,
        field_name: &str,
        shape_wkt: &str,
        round_factor: f64,
        descending: bool,
    ) -> Result<()> {
        let round_factor = self.round_factor_parameter(round_factor);
        let shape = self.add_query_parameter(ParameterValue::String(shape_wkt.to_owned()));
        self.push_order_by(OrderByToken::create_distance_wkt(
            field_name,
            &shape,
            round_factor.as_deref(),
            descending,
        ))
    }

    /// The round-factor parameter of the distance ordering; none for `0`.
    fn round_factor_parameter(&mut self, round_factor: f64) -> Option<String> {
        #[allow(clippy::float_cmp, reason = "C# compares with 0 exactly")]
        let no_rounding = round_factor == 0.0;
        (!no_rounding).then(|| self.add_query_parameter(ParameterValue::F64(round_factor)))
    }

    /// Port of `AssertIsDynamicQuery`.
    fn assert_is_dynamic_query(
        &self,
        field: &DynamicSpatialField,
        method_name: &str,
    ) -> Result<()> {
        if self.from_token.is_dynamic() {
            return Ok(());
        }
        Err(Error::invalid_operation(format!(
            "Cannot execute query method '{method_name}'. Field '{}' cannot be used when static index '{}' is queried. Dynamic spatial fields can only be used with dynamic queries, for static index queries please use valid spatial fields defined in index definition.",
            field.to_field(|name, nested| self.ensure_valid_field_name(name, nested)),
            self.from_token.index_name.as_deref().unwrap_or_default()
        )))
    }
}
