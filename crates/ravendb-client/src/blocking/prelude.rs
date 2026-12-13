//! The types most programs need: `use ravendb_client::blocking::prelude::*;`.
//!
//! The blocking forms of the store, session and query types, with the async API's shared
//! types (documents, options, query helpers, errors) that [`crate::prelude`] also exports.

pub use super::documents::session::{
    AdvancedSessionOperations, AggregationDocumentQuery, DocumentQuery, DocumentSession,
    GroupByDocumentQuery, RawDocumentQuery, SuggestionDocumentQuery,
};
pub use super::documents::{DocumentStore, DocumentStoreBuilder};
pub use crate::documents::conventions::DocumentConventions;
pub use crate::documents::indexes::IndexCreationTask;
pub use crate::documents::indexes::spatial::{SpatialRelation, SpatialUnits};
pub use crate::documents::operations::{MaintenanceOperation, Operation};
pub use crate::documents::queries::explanation::{ExplanationOptions, Explanations};
pub use crate::documents::queries::facets::{
    Facet, FacetOptions, FacetResult, FacetSetup, RangeBuilder, RangeFacet,
};
pub use crate::documents::queries::highlighting::{HighlightingOptions, Highlightings};
pub use crate::documents::queries::more_like_this::{
    MoreLikeThisBase, MoreLikeThisOptions, MoreLikeThisStopWords,
};
pub use crate::documents::queries::spatial::{
    DynamicSpatialField, SpatialCriteria, SpatialCriteriaFactory,
};
pub use crate::documents::queries::suggestions::{SuggestionOptions, SuggestionResult};
pub use crate::documents::queries::timings::QueryTimings;
pub use crate::documents::queries::{
    FieldPath, GroupBy, ProjectionBehavior, QueryData, QueryOperator, SearchOperator,
};
pub use crate::documents::session::MetadataExt;
pub use crate::documents::session::{
    CmpXchg, Doc, Document, GroupByField, OrderingType, Projected, QueryStatistics, SessionOptions,
    Tracked, WhereParams,
};
pub use crate::exceptions::{Error, Result};
pub use crate::http::{Certificate, RavenCommand, RequestExecutor};
pub use crate::server_wide::operations::ServerOperation;
pub use ravendb_client_derive::Document;
