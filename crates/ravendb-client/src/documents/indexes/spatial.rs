//! Port of `Raven.Client.Documents.Indexes.Spatial`: `SpatialOptions.cs` (with
//! `AutoSpatialOptions`, `SpatialFieldType`, `SpatialSearchStrategy`, `SpatialRelation` and
//! `SpatialUnits`) and `SpatialOptionsFactory.cs` (with the geography and cartesian factories
//! and `SpatialBounds`).
//!
//! ```
//! use ravendb_client::documents::indexes::IndexFieldOptions;
//! use ravendb_client::documents::indexes::spatial::{SpatialOptionsFactory, SpatialUnits};
//!
//! let options = IndexFieldOptions::new()
//!     .spatial(SpatialOptionsFactory::new().geography().quad_prefix_tree_index(12, SpatialUnits::Miles));
//! assert_eq!(options.spatial.unwrap().max_tree_level, 12);
//! ```

use crate::exceptions::{Error, Result};
use crate::util::macros::server_enum;
use serde::{Deserialize, Serialize};

server_enum! {
    /// Port of `SpatialFieldType`.
    pub enum SpatialFieldType {
        /// `Geography`: latitude and longitude on the globe.
        Geography,
        /// `Cartesian`: x and y on a plane.
        Cartesian,
    }
}

server_enum! {
    /// Port of `SpatialSearchStrategy`.
    pub enum SpatialSearchStrategy {
        /// `GeohashPrefixTree`.
        GeohashPrefixTree,
        /// `QuadPrefixTree`.
        QuadPrefixTree,
        /// `BoundingBox`.
        BoundingBox,
    }
}

server_enum! {
    /// Port of `SpatialRelation`: how a shape relates to the query shape.
    pub enum SpatialRelation {
        /// `Within`.
        Within,
        /// `Contains`.
        Contains,
        /// `Disjoint`.
        Disjoint,
        /// `Intersects`.
        Intersects,
    }
}

server_enum! {
    /// Port of `SpatialUnits`: the unit of circle radiuses.
    pub enum SpatialUnits {
        /// `Kilometers`.
        Kilometers,
        /// `Miles`.
        Miles,
    }
}

server_enum! {
    /// Port of `AutoSpatialOptions.AutoSpatialMethodType`.
    pub enum AutoSpatialMethodType {
        /// `Point`: built from a latitude and a longitude field.
        Point,
        /// `Wkt`: built from a WKT string.
        Wkt,
    }
}

/// Port of `SpatialOptions`: how a spatial field is indexed.
///
/// The default is C#'s: geography, geohash prefix tree, level 9 (about 4.78 meters at the
/// equator), the whole globe as bounds, kilometers.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct SpatialOptions {
    /// Port of `Type`.
    #[serde(rename = "Type")]
    pub field_type: SpatialFieldType,
    /// Port of `Strategy`.
    pub strategy: SpatialSearchStrategy,
    /// Port of `MaxTreeLevel`.
    pub max_tree_level: i32,
    /// Port of `MinX`.
    pub min_x: f64,
    /// Port of `MaxX`.
    pub max_x: f64,
    /// Port of `MinY`.
    pub min_y: f64,
    /// Port of `MaxY`.
    pub max_y: f64,
    /// Port of `Units`.
    pub units: SpatialUnits,
}

impl SpatialOptions {
    /// Port of `DefaultGeohashLevel`: about 4.78 meters at the equator.
    pub const DEFAULT_GEOHASH_LEVEL: i32 = 9;

    /// Port of `DefaultQuadTreeLevel`: about 4.78 meters at the equator.
    pub const DEFAULT_QUAD_TREE_LEVEL: i32 = 23;

    /// Port of `SpatialOptions()`: the defaults.
    pub fn new() -> Self {
        Self::default()
    }
}

impl Default for SpatialOptions {
    fn default() -> Self {
        Self {
            field_type: SpatialFieldType::Geography,
            strategy: SpatialSearchStrategy::GeohashPrefixTree,
            max_tree_level: Self::DEFAULT_GEOHASH_LEVEL,
            min_x: -180.0,
            max_x: 180.0,
            min_y: -90.0,
            max_y: 90.0,
            units: SpatialUnits::Kilometers,
        }
    }
}

/// C#'s `Equals`: units matter only for geography, the tree level only for tree strategies,
/// and the bounds only for cartesian trees.
impl PartialEq for SpatialOptions {
    fn eq(&self, other: &Self) -> bool {
        let mut result = self.field_type == other.field_type && self.strategy == other.strategy;
        if self.field_type == SpatialFieldType::Geography {
            result = result && self.units == other.units;
        }
        if self.strategy != SpatialSearchStrategy::BoundingBox {
            result = result && self.max_tree_level == other.max_tree_level;
            if self.field_type == SpatialFieldType::Cartesian {
                result = result
                    && self.min_x == other.min_x
                    && self.max_x == other.max_x
                    && self.min_y == other.min_y
                    && self.max_y == other.max_y;
            }
        }
        result
    }
}

/// Port of `AutoSpatialOptions`: the spatial options of an auto index field.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AutoSpatialOptions {
    /// Port of `MethodType`.
    #[serde(default)]
    pub method_type: AutoSpatialMethodType,
    /// Port of `MethodArguments`: the fields the shape is built from.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub method_arguments: Vec<String>,
    /// The options inherited from `SpatialOptions`.
    #[serde(flatten)]
    pub options: SpatialOptions,
}

impl AutoSpatialOptions {
    /// Port of `AutoSpatialOptions(methodType, methodArguments)`.
    pub fn new(method_type: AutoSpatialMethodType, method_arguments: Vec<String>) -> Self {
        Self {
            method_type,
            method_arguments,
            options: SpatialOptions::default(),
        }
    }
}

/// C#'s `Equals`.
impl PartialEq for AutoSpatialOptions {
    fn eq(&self, other: &Self) -> bool {
        self.options == other.options
            && self.method_type == other.method_type
            && self.method_arguments == other.method_arguments
    }
}

/// Port of `SpatialOptionsFactory`: builds [`SpatialOptions`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SpatialOptionsFactory;

impl SpatialOptionsFactory {
    /// A factory.
    pub fn new() -> Self {
        Self
    }

    /// Port of `Geography`.
    pub fn geography(&self) -> GeographySpatialOptionsFactory {
        GeographySpatialOptionsFactory
    }

    /// Port of `Cartesian`.
    pub fn cartesian(&self) -> CartesianSpatialOptionsFactory {
        CartesianSpatialOptionsFactory
    }
}

/// Port of `GeographySpatialOptionsFactory`.
#[derive(Debug, Clone, Copy, Default)]
pub struct GeographySpatialOptionsFactory;

impl GeographySpatialOptionsFactory {
    /// Port of `Default(circleRadiusUnits)`: a geohash prefix tree of the default level.
    pub fn default_index(&self, circle_radius_units: SpatialUnits) -> SpatialOptions {
        self.geohash_prefix_tree_index(0, circle_radius_units)
    }

    /// Port of `BoundingBoxIndex(circleRadiusUnits)`.
    pub fn bounding_box_index(&self, circle_radius_units: SpatialUnits) -> SpatialOptions {
        SpatialOptions {
            field_type: SpatialFieldType::Geography,
            strategy: SpatialSearchStrategy::BoundingBox,
            units: circle_radius_units,
            ..SpatialOptions::default()
        }
    }

    /// Port of `GeohashPrefixTreeIndex(maxTreeLevel, circleRadiusUnits)`: level 0 means
    /// [`SpatialOptions::DEFAULT_GEOHASH_LEVEL`].
    pub fn geohash_prefix_tree_index(
        &self,
        max_tree_level: i32,
        circle_radius_units: SpatialUnits,
    ) -> SpatialOptions {
        SpatialOptions {
            field_type: SpatialFieldType::Geography,
            max_tree_level: if max_tree_level == 0 {
                SpatialOptions::DEFAULT_GEOHASH_LEVEL
            } else {
                max_tree_level
            },
            strategy: SpatialSearchStrategy::GeohashPrefixTree,
            units: circle_radius_units,
            ..SpatialOptions::default()
        }
    }

    /// Port of `QuadPrefixTreeIndex(maxTreeLevel, circleRadiusUnits)`: level 0 means
    /// [`SpatialOptions::DEFAULT_QUAD_TREE_LEVEL`].
    pub fn quad_prefix_tree_index(
        &self,
        max_tree_level: i32,
        circle_radius_units: SpatialUnits,
    ) -> SpatialOptions {
        SpatialOptions {
            field_type: SpatialFieldType::Geography,
            max_tree_level: if max_tree_level == 0 {
                SpatialOptions::DEFAULT_QUAD_TREE_LEVEL
            } else {
                max_tree_level
            },
            strategy: SpatialSearchStrategy::QuadPrefixTree,
            units: circle_radius_units,
            ..SpatialOptions::default()
        }
    }
}

/// Port of `CartesianSpatialOptionsFactory`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CartesianSpatialOptionsFactory;

impl CartesianSpatialOptionsFactory {
    /// Port of `BoundingBoxIndex()`.
    pub fn bounding_box_index(&self) -> SpatialOptions {
        SpatialOptions {
            field_type: SpatialFieldType::Cartesian,
            strategy: SpatialSearchStrategy::BoundingBox,
            ..SpatialOptions::default()
        }
    }

    /// Port of `QuadPrefixTreeIndex(maxTreeLevel, bounds)`. Fails if `max_tree_level` is 0,
    /// as C# does.
    pub fn quad_prefix_tree_index(
        &self,
        max_tree_level: i32,
        bounds: SpatialBounds,
    ) -> Result<SpatialOptions> {
        if max_tree_level == 0 {
            return Err(Error::invalid_argument(
                "Specified argument was out of the range of valid values. (Parameter 'maxTreeLevel')",
            ));
        }
        Ok(SpatialOptions {
            field_type: SpatialFieldType::Cartesian,
            max_tree_level,
            strategy: SpatialSearchStrategy::QuadPrefixTree,
            min_x: bounds.min_x,
            min_y: bounds.min_y,
            max_x: bounds.max_x,
            max_y: bounds.max_y,
            ..SpatialOptions::default()
        })
    }
}

/// Port of `SpatialBounds`: the bounds of a cartesian plane.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SpatialBounds {
    /// Port of `MinX`.
    pub min_x: f64,
    /// Port of `MaxX`.
    pub max_x: f64,
    /// Port of `MinY`.
    pub min_y: f64,
    /// Port of `MaxY`.
    pub max_y: f64,
}

impl SpatialBounds {
    /// Port of `SpatialBounds(minX, minY, maxX, maxY)` (note the argument order).
    pub fn new(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> Self {
        Self {
            min_x,
            max_x,
            min_y,
            max_y,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_options_like_csharp() {
        let options = SpatialOptionsFactory::new()
            .cartesian()
            .quad_prefix_tree_index(6, SpatialBounds::new(-10.5, -20.0, 30.0, 40.25))
            .unwrap();
        assert_eq!(
            serde_json::to_string(&options).unwrap(),
            r#"{"Type":"Cartesian","Strategy":"QuadPrefixTree","MaxTreeLevel":6,"MinX":-10.5,"MaxX":30.0,"MinY":-20.0,"MaxY":40.25,"Units":"Kilometers"}"#
        );
        assert!(
            SpatialOptionsFactory::new()
                .cartesian()
                .quad_prefix_tree_index(0, SpatialBounds::new(0.0, 0.0, 1.0, 1.0))
                .is_err()
        );
    }

    #[test]
    fn factory_defaults() {
        let geography = SpatialOptionsFactory::new().geography();
        assert_eq!(
            geography.default_index(SpatialUnits::Miles).max_tree_level,
            9
        );
        assert_eq!(
            geography
                .quad_prefix_tree_index(0, SpatialUnits::Kilometers)
                .max_tree_level,
            23
        );
        let bbox = geography.bounding_box_index(SpatialUnits::Miles);
        assert_eq!(bbox.strategy, SpatialSearchStrategy::BoundingBox);
        assert_eq!(bbox.units, SpatialUnits::Miles);
        assert_eq!(
            SpatialOptionsFactory::new()
                .cartesian()
                .bounding_box_index()
                .field_type,
            SpatialFieldType::Cartesian
        );
    }

    #[test]
    fn compares_like_csharp() {
        let a = SpatialOptionsFactory::new()
            .geography()
            .bounding_box_index(SpatialUnits::Kilometers);
        let mut b = a.clone();
        b.max_tree_level = 3; // ignored for bounding boxes
        assert_eq!(a, b);
        b.units = SpatialUnits::Miles;
        assert_ne!(a, b);

        let c = SpatialOptionsFactory::new()
            .cartesian()
            .quad_prefix_tree_index(5, SpatialBounds::new(0.0, 0.0, 10.0, 10.0))
            .unwrap();
        let mut d = c.clone();
        d.units = SpatialUnits::Miles; // ignored for cartesian
        assert_eq!(c, d);
        d.max_x = 11.0;
        assert_ne!(c, d);
    }

    #[test]
    fn reads_auto_spatial_options() {
        let options: AutoSpatialOptions = serde_json::from_str(
            r#"{"MethodType":"Wkt","MethodArguments":["Shape"],"Type":"Geography","Strategy":"GeohashPrefixTree","MaxTreeLevel":9,"MinX":-180.0,"MaxX":180.0,"MinY":-90.0,"MaxY":90.0,"Units":"Miles"}"#,
        )
        .unwrap();
        assert_eq!(options.method_type, AutoSpatialMethodType::Wkt);
        assert_eq!(options.options.units, SpatialUnits::Miles);
        assert_eq!(
            options,
            AutoSpatialOptions {
                options: SpatialOptions {
                    units: SpatialUnits::Miles,
                    ..SpatialOptions::default()
                },
                ..AutoSpatialOptions::new(AutoSpatialMethodType::Wkt, vec!["Shape".into()])
            }
        );
    }
}
