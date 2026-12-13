//! The types most programs need: `use ravendb_client::prelude::*;`.

pub use crate::documents::DocumentStore;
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
    AdvancedSessionOperations, AggregationDocumentQuery, CmpXchg, Doc, Document, DocumentQuery,
    DocumentSession, GroupByDocumentQuery, GroupByField, OrderingType, Projected, QueryStatistics,
    RawDocumentQuery, SessionOptions, SuggestionDocumentQuery, Tracked, WhereParams,
};
pub use crate::exceptions::{Error, Result};
pub use crate::http::{Certificate, RavenCommand, RequestExecutor};
pub use crate::server_wide::operations::ServerOperation;
pub use ravendb_client_derive::Document;
