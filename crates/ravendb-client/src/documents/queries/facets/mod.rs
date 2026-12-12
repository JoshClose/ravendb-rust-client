//! Port of `Raven.Client.Documents.Queries.Facets`: aggregation (faceted) queries.
//!
//! | C# | Rust |
//! |---|---|
//! | `Facet`, `Facet<T>` | [`Facet`] |
//! | `RangeFacet`, `RangeFacet<T>` (ranges from expressions) | [`RangeFacet`], with ranges as RQL or [`RangeBuilder`]s |
//! | `FacetBase` | [`FacetBase`] |
//! | `FacetAggregation`, `FacetAggregationField`, `FacetBase.Aggregations` | [`FacetAggregation`], [`FacetAggregationField`], [`FacetAggregations`] |
//! | `FacetOptions`, `FacetTermSortMode` | [`FacetOptions`], [`FacetTermSortMode`] |
//! | `FacetResult`, `FacetValue` | [`FacetResult`], [`FacetValue`] |
//! | `FacetSetup` | [`FacetSetup`] |
//! | `IFacetBuilder<T>`, `IFacetOperations<T>`, `FacetBuilder<T>` | [`FacetBuilder`] |
//! | `IAsyncAggregationDocumentQuery<T>`, `AsyncAggregationDocumentQuery<T>` | [`AggregationDocumentQuery`](crate::documents::session::AggregationDocumentQuery) |
//!
//! Start an aggregation query with
//! [`DocumentQuery::aggregate_by`](crate::documents::session::DocumentQuery::aggregate_by).

mod builder;
mod facet;
mod range_builder;
mod result;
mod setup;

pub use builder::FacetBuilder;
pub use facet::{
    Facet, FacetAggregation, FacetAggregationField, FacetAggregations, FacetBase, FacetOptions,
    FacetTermSortMode, RangeFacet,
};
pub use range_builder::{FacetRange, RangeBuilder};
pub use result::{FacetResult, FacetValue};
pub use setup::FacetSetup;
