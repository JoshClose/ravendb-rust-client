//! The spatial methods of [`DocumentQuery`]: port of `AsyncDocumentQuery.Spatial.cs` (with
//! `DocumentQuery.Spatial.cs`, merged) and the spatial members of `IFilterDocumentQueryBase`
//! and `IDocumentQueryBase`.

use super::DocumentQuery;
use crate::constants::documents::indexing::spatial::DEFAULT_DISTANCE_ERROR_PCT;
use crate::documents::indexes::spatial::{SpatialRelation, SpatialUnits};
use crate::documents::queries::FieldPath;
use crate::documents::queries::spatial::{
    DynamicSpatialField, SpatialCriteria, SpatialCriteriaFactory,
};

impl<T, M> DocumentQuery<'_, T, M> {
    /// Port of `Spatial(fieldName, clause)`: a spatial condition on an indexed spatial
    /// field, built by `clause`.
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// let near = session
    ///     .query_index::<serde_json::Value>("Events/ByLocation")
    ///     .spatial("Location", |f| f.within_radius(10.0, 32.1, -85.4))
    ///     .as_projection::<serde_json::Value>()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn spatial(
        mut self,
        field: impl Into<FieldPath>,
        clause: impl FnOnce(&SpatialCriteriaFactory) -> SpatialCriteria,
    ) -> Self {
        let field = field.into();
        let criteria = clause(&SpatialCriteriaFactory);
        self.inner_mut()
            .apply(|q| q.spatial(field.as_str(), &criteria));
        self
    }

    /// Port of `Spatial(DynamicSpatialField, clause)`: a spatial condition on a field
    /// computed from document fields (dynamic queries only).
    pub fn spatial_dynamic(
        mut self,
        field: DynamicSpatialField,
        clause: impl FnOnce(&SpatialCriteriaFactory) -> SpatialCriteria,
    ) -> Self {
        let criteria = clause(&SpatialCriteriaFactory);
        self.inner_mut()
            .apply(|q| q.spatial_dynamic(&field, &criteria));
        self
    }

    /// Port of `WithinRadiusOf(fieldName, radius, latitude, longitude)`: within `radius` (in
    /// the index's units) of the point.
    pub fn within_radius_of(
        self,
        field: impl Into<FieldPath>,
        radius: f64,
        latitude: f64,
        longitude: f64,
    ) -> Self {
        self.within_radius_of_with(
            field,
            radius,
            latitude,
            longitude,
            None,
            DEFAULT_DISTANCE_ERROR_PCT,
        )
    }

    /// Port of `WithinRadiusOf(fieldName, radius, latitude, longitude, radiusUnits,
    /// distanceErrorPct)`.
    pub fn within_radius_of_with(
        mut self,
        field: impl Into<FieldPath>,
        radius: f64,
        latitude: f64,
        longitude: f64,
        radius_units: Option<SpatialUnits>,
        distance_error_pct: f64,
    ) -> Self {
        let field = field.into();
        self.inner_mut().apply(|q| {
            q.within_radius_of(
                field.as_str(),
                radius,
                latitude,
                longitude,
                radius_units.as_ref(),
                distance_error_pct,
            )
        });
        self
    }

    /// Port of `RelatesToShape(fieldName, shapeWkt, relation)`: the field relates to the
    /// WKT shape as `relation` says.
    pub fn relates_to_shape(
        self,
        field: impl Into<FieldPath>,
        shape_wkt: impl AsRef<str>,
        relation: SpatialRelation,
    ) -> Self {
        self.relates_to_shape_with(field, shape_wkt, relation, None, DEFAULT_DISTANCE_ERROR_PCT)
    }

    /// Port of `RelatesToShape(fieldName, shapeWkt, relation, units, distanceErrorPct)`.
    pub fn relates_to_shape_with(
        mut self,
        field: impl Into<FieldPath>,
        shape_wkt: impl AsRef<str>,
        relation: SpatialRelation,
        units: Option<SpatialUnits>,
        distance_error_pct: f64,
    ) -> Self {
        let field = field.into();
        self.inner_mut().apply(|q| {
            q.spatial_shape(
                field.as_str(),
                shape_wkt.as_ref(),
                &relation,
                units.as_ref(),
                distance_error_pct,
            )
        });
        self
    }

    fn distance_point(
        mut self,
        field: FieldPath,
        latitude: f64,
        longitude: f64,
        round_factor: f64,
        descending: bool,
    ) -> Self {
        self.inner_mut().apply(|q| {
            q.order_by_distance_point(
                field.as_str(),
                latitude,
                longitude,
                round_factor,
                descending,
            )
        });
        self
    }

    fn distance_wkt(
        mut self,
        field: FieldPath,
        shape_wkt: &str,
        round_factor: f64,
        descending: bool,
    ) -> Self {
        self.inner_mut().apply(|q| {
            q.order_by_distance_wkt(field.as_str(), shape_wkt, round_factor, descending)
        });
        self
    }

    /// Port of `OrderByDistance(fieldName, latitude, longitude)`: nearest to the point first.
    pub fn order_by_distance(
        self,
        field: impl Into<FieldPath>,
        latitude: f64,
        longitude: f64,
    ) -> Self {
        self.distance_point(field.into(), latitude, longitude, 0.0, false)
    }

    /// Port of `OrderByDistance(fieldName, latitude, longitude, roundFactor)`: distances are
    /// rounded to multiples of `round_factor` (then ordered by the next ordering).
    pub fn order_by_distance_rounded(
        self,
        field: impl Into<FieldPath>,
        latitude: f64,
        longitude: f64,
        round_factor: f64,
    ) -> Self {
        self.distance_point(field.into(), latitude, longitude, round_factor, false)
    }

    /// Port of `OrderByDistance(fieldName, shapeWkt)`: nearest to the WKT shape first.
    pub fn order_by_distance_wkt(
        self,
        field: impl Into<FieldPath>,
        shape_wkt: impl AsRef<str>,
    ) -> Self {
        self.distance_wkt(field.into(), shape_wkt.as_ref(), 0.0, false)
    }

    /// Port of `OrderByDistance(fieldName, shapeWkt, roundFactor)`.
    pub fn order_by_distance_wkt_rounded(
        self,
        field: impl Into<FieldPath>,
        shape_wkt: impl AsRef<str>,
        round_factor: f64,
    ) -> Self {
        self.distance_wkt(field.into(), shape_wkt.as_ref(), round_factor, false)
    }

    /// Port of `OrderByDistance(DynamicSpatialField, latitude, longitude)`, rounding by the
    /// field's [`round_to`](DynamicSpatialField::round_to) factor.
    pub fn order_by_distance_dynamic(
        mut self,
        field: DynamicSpatialField,
        latitude: f64,
        longitude: f64,
    ) -> Self {
        self.inner_mut()
            .apply(|q| q.order_by_distance_dynamic_point(&field, latitude, longitude, false));
        self
    }

    /// Port of `OrderByDistance(DynamicSpatialField, shapeWkt)`.
    pub fn order_by_distance_dynamic_wkt(
        mut self,
        field: DynamicSpatialField,
        shape_wkt: impl AsRef<str>,
    ) -> Self {
        self.inner_mut()
            .apply(|q| q.order_by_distance_dynamic_wkt(&field, shape_wkt.as_ref(), false));
        self
    }

    /// Port of `OrderByDistanceDescending(fieldName, latitude, longitude)`: farthest first.
    pub fn order_by_distance_descending(
        self,
        field: impl Into<FieldPath>,
        latitude: f64,
        longitude: f64,
    ) -> Self {
        self.distance_point(field.into(), latitude, longitude, 0.0, true)
    }

    /// Port of `OrderByDistanceDescending(fieldName, latitude, longitude, roundFactor)`.
    pub fn order_by_distance_descending_rounded(
        self,
        field: impl Into<FieldPath>,
        latitude: f64,
        longitude: f64,
        round_factor: f64,
    ) -> Self {
        self.distance_point(field.into(), latitude, longitude, round_factor, true)
    }

    /// Port of `OrderByDistanceDescending(fieldName, shapeWkt)`.
    pub fn order_by_distance_descending_wkt(
        self,
        field: impl Into<FieldPath>,
        shape_wkt: impl AsRef<str>,
    ) -> Self {
        self.distance_wkt(field.into(), shape_wkt.as_ref(), 0.0, true)
    }

    /// Port of `OrderByDistanceDescending(fieldName, shapeWkt, roundFactor)`.
    pub fn order_by_distance_descending_wkt_rounded(
        self,
        field: impl Into<FieldPath>,
        shape_wkt: impl AsRef<str>,
        round_factor: f64,
    ) -> Self {
        self.distance_wkt(field.into(), shape_wkt.as_ref(), round_factor, true)
    }

    /// Port of `OrderByDistanceDescending(DynamicSpatialField, latitude, longitude)`.
    pub fn order_by_distance_descending_dynamic(
        mut self,
        field: DynamicSpatialField,
        latitude: f64,
        longitude: f64,
    ) -> Self {
        self.inner_mut()
            .apply(|q| q.order_by_distance_dynamic_point(&field, latitude, longitude, true));
        self
    }

    /// Port of `OrderByDistanceDescending(DynamicSpatialField, shapeWkt)`.
    pub fn order_by_distance_descending_dynamic_wkt(
        mut self,
        field: DynamicSpatialField,
        shape_wkt: impl AsRef<str>,
    ) -> Self {
        self.inner_mut()
            .apply(|q| q.order_by_distance_dynamic_wkt(&field, shape_wkt.as_ref(), true));
        self
    }
}
