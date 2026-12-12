//! Port of `Raven.Client.Documents.Indexes`: index definitions, index creation tasks and the
//! index statistics the server reports (ADR-0003).
//!
//! Rust has no expression trees, so maps and reduces are strings: C# LINQ syntax
//! (`from u in docs.Users select new { u.Name }`) or JavaScript
//! (`map('Users', u => ({ Name: u.Name }))`), as the server compiles them.
//!
//! | C# | Rust |
//! |---|---|
//! | `IndexDefinition`, `CountersIndexDefinition`, `TimeSeriesIndexDefinition` | [`IndexDefinition`] ([`IndexDefinition::for_counters`], [`IndexDefinition::for_time_series`]) |
//! | `IndexDefinitionBuilder`, `CountersIndexDefinitionBuilder`, `TimeSeriesIndexDefinitionBuilder` | [`IndexDefinitionBuilder`] ([`IndexDefinitionBuilder::for_counters`], [`IndexDefinitionBuilder::for_time_series`]) |
//! | `AbstractIndexCreationTask` and its variants (multi-map, JavaScript, counters, time series) | the [`IndexCreationTask`] trait |
//! | `IndexCreation` | [`IndexCreation`] |
//! | `AbstractCommonApiForIndexes.IndexName` (`Users_ByName` → `Users/ByName`) | [`index_name_for_type`] |
//! | `IndexDefinitionHelper.DetectStaticIndexType`, `DetectStaticIndexSourceType`, `GetQuerySource` | [`detect_static_index_type`], [`detect_static_index_source_type`], [`query_source`] ([`counters::query_source`], [`time_series::query_source`]) |
//! | `IndexFieldOptions`, `FieldStorage`, `FieldIndexing`, `FieldTermVector` | [`IndexFieldOptions`], [`FieldStorage`], [`FieldIndexing`], [`FieldTermVector`] |
//! | `Spatial.SpatialOptions`, `SpatialOptionsFactory` | [`spatial::SpatialOptions`], [`spatial::SpatialOptionsFactory`] |
//! | `Vector.VectorOptions`, `AutoVectorOptions`, `VectorOptionsFactory`, `VectorEmbeddingType` | [`vector::VectorOptions`], [`vector::AutoVectorOptions`], [`vector::VectorOptionsFactory`], [`vector::VectorEmbeddingType`] |
//! | `IndexSchemaDefinitions` | [`IndexSchemaDefinitions`] |
//! | `Analysis.AnalyzerDefinition` | [`analysis::AnalyzerDefinition`] |
//! | `MapReduce.OutputReduceToCollectionReference` | [`map_reduce::OutputReduceToCollectionReference`] |
//! | `AutoIndexDefinition`, `RollingIndex` | [`AutoIndexDefinition`], [`RollingIndex`] |
//! | `IndexStats`, `IndexingStatus`, `IndexErrors`, `IndexPerformanceStats` | [`IndexStats`], [`IndexingStatus`], [`IndexErrors`], [`IndexPerformanceStats`] |
//!
//! Not ported (LINQ or server-side only): `ExpressionStringBuilder`,
//! `ExpressionOperatorPrecedence`, `JSBeautify`, `RavenMethodAttribute`, `IAttachmentObject`,
//! `IJsonObject`, `BoostedValue`, `CreateFieldOptions`, `CounterEntry`, `TimeSeriesSegment`,
//! `RavenIndexMetadataAttribute` (metadata for the C# analyzers), and the internal
//! `IndexingOperation` and `IndexProgress`. `NumberUtil` and
//! `Suggestions.SuggestionOptions` come with queries.
//!
//! The index operations (put, get, delete, reset, statistics, …) are in
//! [`operations::indexes`](crate::documents::operations::indexes).

/// Declares a server enum: the C# names, plus `Unknown(String)` for names this client version
/// doesn't know. The first variant is the default, as C#'s `default(T)`.
macro_rules! server_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $(#[$first_meta:meta])* $first:ident,
            $( $(#[$vmeta:meta])* $variant:ident ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        #[serde(from = "String", into = "String")]
        #[non_exhaustive]
        pub enum $name {
            $(#[$first_meta])* $first,
            $( $(#[$vmeta])* $variant, )*
            /// A value this client version doesn't know.
            Unknown(String),
        }

        impl $name {
            /// The C# name.
            pub fn as_str(&self) -> &str {
                match self {
                    Self::$first => stringify!($first),
                    $( Self::$variant => stringify!($variant), )*
                    Self::Unknown(value) => value,
                }
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::$first
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                match value.as_str() {
                    stringify!($first) => Self::$first,
                    $( stringify!($variant) => Self::$variant, )*
                    _ => Self::Unknown(value),
                }
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self::from(value.to_owned())
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.as_str().to_owned()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

pub(crate) use server_enum;

mod additional_assembly;
pub mod analysis;
mod auto_index_definition;
pub mod counters;
mod enums;
mod field_options;
pub(crate) mod field_util;
mod index_configuration;
mod index_creation;
mod index_creation_task;
mod index_definition;
mod index_definition_builder;
mod index_definition_helper;
mod index_errors;
mod index_failure_information;
mod index_schema_definitions;
mod index_stats;
mod indexing_status;
pub mod map_reduce;
mod performance;
mod put_index_result;
mod rolling_index;
pub mod spatial;
#[cfg(test)]
pub(crate) mod test_tasks;
pub mod time_series;
pub mod vector;

pub use additional_assembly::AdditionalAssembly;
pub use auto_index_definition::{AutoIndexDefinition, AutoIndexFieldOptions};
pub use enums::{
    AggregationOperation, GroupByArrayBehavior, IndexDeploymentMode, IndexLockMode, IndexPriority,
    IndexResetMode, IndexRunningStatus, IndexSourceType, IndexState, IndexType,
    LuceneIndexInputType, RangeType, SearchEngineType,
};
pub use field_options::{
    AutoFieldIndexing, FieldIndexing, FieldStorage, FieldTermVector, IndexFieldOptions,
};
pub use index_configuration::IndexConfiguration;
pub use index_creation::{CreateIndexes, ExecuteIndexes, IndexCreation};
pub use index_creation_task::{ExecuteIndex, IndexCreationTask, index_name_for_type};
pub use index_definition::{IndexDefinition, IndexDefinitionCompareDifferences};
pub use index_definition_builder::IndexDefinitionBuilder;
pub(crate) use index_definition_helper::escape_string;
pub use index_definition_helper::{
    detect_static_index_source_type, detect_static_index_type, query_source,
};
pub use index_errors::{IndexErrors, IndexingError};
pub use index_failure_information::IndexFailureInformation;
pub use index_schema_definitions::IndexSchemaDefinitions;
pub use index_stats::{CollectionStats, IndexStats, MemoryStats};
pub use indexing_status::{IndexStatus, IndexingStatus};
pub use indexmap::{IndexMap, IndexSet};
pub use performance::{
    CleanupRunDetails, IndexPerformanceStats, IndexingPerformanceBasicStats,
    IndexingPerformanceOperation, IndexingPerformanceStats, LuceneMergeDetails, MapRunDetails,
    ReduceRunDetails, ReferenceRunDetails, StorageCommitDetails, TreesReduceDetails,
};
pub use put_index_result::PutIndexResult;
pub use rolling_index::{RollingIndex, RollingIndexDeployment, RollingIndexState};
