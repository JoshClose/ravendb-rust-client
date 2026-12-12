//! Port of `Raven.Client/Documents/Indexes/IndexDefinitionBuilder.cs`
//! (`AbstractIndexDefinitionBuilder` and `IndexDefinitionBuilder`), with the string-keyed
//! members only: maps, reduces and field names are strings (ADR-0003).
//!
//! The counters and time-series builders (`CountersIndexDefinitionBuilder`,
//! `TimeSeriesIndexDefinitionBuilder`) are [`IndexDefinitionBuilder::for_counters`] and
//! [`IndexDefinitionBuilder::for_time_series`].
//!
//! Not ported: the expression-keyed dictionaries and their duplicate-key checks (there is one
//! dictionary per option here, so setting a field twice keeps the last value), and the
//! translation of LINQ maps, reduces and reference patterns into source text.

use super::spatial::SpatialOptions;
use super::vector::VectorOptions;
use super::{
    AdditionalAssembly, FieldIndexing, FieldStorage, FieldTermVector, IndexConfiguration,
    IndexDefinition, IndexDeploymentMode, IndexLockMode, IndexPriority, IndexState,
    SearchEngineType,
};
use crate::constants;
use crate::documents::data_archival::ArchivedDataProcessingBehavior;
use crate::exceptions::{Error, Result};
use indexmap::{IndexMap, IndexSet};

/// Builds an [`IndexDefinition`] the way C#'s `IndexDefinitionBuilder` does: maps and reduce
/// as strings, and per-field options set one at a time.
///
/// ```
/// use ravendb_client::documents::indexes::{
///     FieldIndexing, FieldStorage, IndexDefinitionBuilder, IndexType,
/// };
///
/// let definition = IndexDefinitionBuilder::new("Users/ByName")
///     .map("from u in docs.Users select new { u.Name, u.LastName }")
///     .index("Name", FieldIndexing::Search)
///     .store("Name", FieldStorage::Yes)
///     .suggestion("Name")
///     .build()?;
/// assert_eq!(definition.index_type()?, IndexType::Map);
/// assert_eq!(definition.fields["Name"].suggestions, Some(true));
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone)]
#[must_use]
pub struct IndexDefinitionBuilder {
    name: String,
    template: IndexDefinition,
    maps: IndexSet<String>,
    reduce: Option<String>,
    indexes: IndexMap<String, FieldIndexing>,
    stores: IndexMap<String, FieldStorage>,
    analyzers: IndexMap<String, String>,
    term_vectors: IndexMap<String, FieldTermVector>,
    spatial_indexes: IndexMap<String, SpatialOptions>,
    vector_indexes: IndexMap<String, VectorOptions>,
    suggestions: IndexSet<String>,
    lock_mode: Option<IndexLockMode>,
    priority: Option<IndexPriority>,
    state: Option<IndexState>,
    deployment_mode: Option<IndexDeploymentMode>,
    compound_fields: Vec<Vec<String>>,
    output_reduce_to_collection: Option<String>,
    pattern_for_output_reduce_to_collection_references: Option<String>,
    pattern_references_collection_name: Option<String>,
    additional_sources: IndexMap<String, String>,
    additional_assemblies: Vec<AdditionalAssembly>,
    configuration: IndexConfiguration,
    archived_data_processing_behavior: Option<ArchivedDataProcessingBehavior>,
}

impl IndexDefinitionBuilder {
    /// Port of `IndexDefinitionBuilder(indexName)`: a builder for a definition of an index
    /// over documents.
    pub fn new(index_name: impl Into<String>) -> Self {
        Self::with_template(index_name.into(), IndexDefinition::new())
    }

    /// Port of `CountersIndexDefinitionBuilder(indexName)`: a builder for an index over
    /// counters (see [`counters::query_source`](super::counters::query_source) for the
    /// source of its maps).
    pub fn for_counters(index_name: impl Into<String>) -> Self {
        Self::with_template(index_name.into(), IndexDefinition::for_counters())
    }

    /// Port of `TimeSeriesIndexDefinitionBuilder(indexName)`: a builder for an index over
    /// time series (see [`time_series::query_source`](super::time_series::query_source) for
    /// the source of its maps).
    pub fn for_time_series(index_name: impl Into<String>) -> Self {
        Self::with_template(index_name.into(), IndexDefinition::for_time_series())
    }

    fn with_template(name: String, template: IndexDefinition) -> Self {
        Self {
            name,
            template,
            maps: IndexSet::new(),
            reduce: None,
            indexes: IndexMap::new(),
            stores: IndexMap::new(),
            analyzers: IndexMap::new(),
            term_vectors: IndexMap::new(),
            spatial_indexes: IndexMap::new(),
            vector_indexes: IndexMap::new(),
            suggestions: IndexSet::new(),
            lock_mode: None,
            priority: None,
            state: None,
            deployment_mode: None,
            compound_fields: Vec::new(),
            output_reduce_to_collection: None,
            pattern_for_output_reduce_to_collection_references: None,
            pattern_references_collection_name: None,
            additional_sources: IndexMap::new(),
            additional_assemblies: Vec::new(),
            configuration: IndexConfiguration::new(),
            archived_data_processing_behavior: None,
        }
    }

    /// Port of `Map` (and of the multi-map tasks' `AddMap`): adds a map, in C# LINQ syntax
    /// (`from u in docs.Users select new { u.Name }`, `docs.Users.Select(u => …)`) or
    /// JavaScript (`map('Users', u => ({ Name: u.Name }))`). Call it once per map.
    pub fn map(mut self, map: impl Into<String>) -> Self {
        self.maps.insert(map.into());
        self
    }

    /// Port of `Reduce`.
    pub fn reduce(mut self, reduce: impl Into<String>) -> Self {
        self.reduce = Some(reduce.into());
        self
    }

    /// Port of `Index(field, indexing)`.
    pub fn index(mut self, field: impl Into<String>, indexing: FieldIndexing) -> Self {
        self.indexes.insert(field.into(), indexing);
        self
    }

    /// Port of `Store(field, storage)`.
    pub fn store(mut self, field: impl Into<String>, storage: FieldStorage) -> Self {
        self.stores.insert(field.into(), storage);
        self
    }

    /// Port of `StoreAllFields(storage)`: the storage of every field without its own.
    pub fn store_all_fields(self, storage: FieldStorage) -> Self {
        self.store(constants::documents::indexing::fields::ALL_FIELDS, storage)
    }

    /// Port of `Analyze(field, analyzer)`.
    pub fn analyze(mut self, field: impl Into<String>, analyzer: impl Into<String>) -> Self {
        self.analyzers.insert(field.into(), analyzer.into());
        self
    }

    /// Port of `TermVector(field, termVector)`.
    pub fn term_vector(mut self, field: impl Into<String>, term_vector: FieldTermVector) -> Self {
        self.term_vectors.insert(field.into(), term_vector);
        self
    }

    /// Port of `Spatial(field, indexing)`: makes `field` a spatial field. Build the options
    /// with [`SpatialOptionsFactory`](super::spatial::SpatialOptionsFactory).
    pub fn spatial(mut self, field: impl Into<String>, options: SpatialOptions) -> Self {
        self.spatial_indexes.insert(field.into(), options);
        self
    }

    /// Port of `Vector(field, indexing)` (7.2): makes `field` a vector field. Pass
    /// [`VectorOptions`] or a [`VectorOptionsFactory`](super::vector::VectorOptionsFactory);
    /// [`build`](Self::build) checks them.
    pub fn vector(mut self, field: impl Into<String>, options: impl Into<VectorOptions>) -> Self {
        self.vector_indexes.insert(field.into(), options.into());
        self
    }

    /// Port of `Suggestion(field)`: enables suggestions on `field`.
    pub fn suggestion(mut self, field: impl Into<String>) -> Self {
        self.suggestions.insert(field.into());
        self
    }

    /// Port of `CompoundField(first, second)`: a field pair the Corax engine can use to
    /// optimize queries.
    pub fn compound_field(mut self, first: impl Into<String>, second: impl Into<String>) -> Self {
        self.compound_fields.push(vec![first.into(), second.into()]);
        self
    }

    /// Port of `LockMode`.
    pub fn lock_mode(mut self, lock_mode: IndexLockMode) -> Self {
        self.lock_mode = Some(lock_mode);
        self
    }

    /// Port of `Priority`.
    pub fn priority(mut self, priority: IndexPriority) -> Self {
        self.priority = Some(priority);
        self
    }

    /// Port of `State`.
    pub fn state(mut self, state: IndexState) -> Self {
        self.state = Some(state);
        self
    }

    /// Port of `DeploymentMode`.
    pub fn deployment_mode(mut self, deployment_mode: IndexDeploymentMode) -> Self {
        self.deployment_mode = Some(deployment_mode);
        self
    }

    /// Port of `OutputReduceToCollection`: writes the reduce results to `collection` as
    /// documents.
    pub fn output_reduce_to_collection(mut self, collection: impl Into<String>) -> Self {
        self.output_reduce_to_collection = Some(collection.into());
        self
    }

    /// Port of `PatternForOutputReduceToCollectionReferences`, as the pattern text C#
    /// generates from its expression: `reports/daily/{OrderedAt}`.
    pub fn pattern_for_output_reduce_to_collection_references(
        mut self,
        pattern: impl Into<String>,
    ) -> Self {
        self.pattern_for_output_reduce_to_collection_references = Some(pattern.into());
        self
    }

    /// Port of `PatternReferencesCollectionName`.
    ///
    /// As in C#, when no [pattern](Self::pattern_for_output_reduce_to_collection_references)
    /// is set the collection name is also sent as the pattern.
    pub fn pattern_references_collection_name(mut self, collection: impl Into<String>) -> Self {
        self.pattern_references_collection_name = Some(collection.into());
        self
    }

    /// Port of `AdditionalSources`: adds a C# source file compiled with the index.
    pub fn additional_source(mut self, name: impl Into<String>, source: impl Into<String>) -> Self {
        self.additional_sources.insert(name.into(), source.into());
        self
    }

    /// Port of `AdditionalAssemblies` (the tasks' `AddAssembly`).
    pub fn additional_assembly(mut self, assembly: AdditionalAssembly) -> Self {
        self.additional_assemblies.push(assembly);
        self
    }

    /// Port of `Configuration[key] = value`.
    pub fn configuration(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.configuration.insert(key.into(), value.into());
        self
    }

    /// The tasks' `SearchEngineType`: sets `Indexing.Static.SearchEngineType` in the
    /// configuration.
    pub fn search_engine_type(self, search_engine_type: SearchEngineType) -> Self {
        self.configuration(
            constants::configuration::indexes::INDEXING_STATIC_SEARCH_ENGINE_TYPE,
            search_engine_type.as_str(),
        )
    }

    /// Port of `ArchivedDataProcessingBehavior`.
    pub fn archived_data_processing_behavior(
        mut self,
        behavior: ArchivedDataProcessingBehavior,
    ) -> Self {
        self.archived_data_processing_behavior = Some(behavior);
        self
    }

    /// Port of `ToIndexDefinition`: the definition.
    ///
    /// Fails if the name is longer than 256 characters, there is no map, or vector options
    /// are invalid (C#'s `VectorOptions.Validate`; C# wraps that error in an
    /// `IndexCompilationException` "Failed to create index …", here it is returned as it
    /// is). Field options are applied in C#'s order: indexing, storage, analyzers, term
    /// vectors, spatial, vector and suggestions, each field taking its place the first time
    /// it appears.
    pub fn build(self) -> Result<IndexDefinition> {
        if self.name.encode_utf16().count() > 256 {
            return Err(Error::invalid_argument(format!(
                "The index name is limited to 256 characters, but was: {} (Parameter 'indexName')",
                self.name
            )));
        }
        if self.maps.is_empty() {
            return Err(Error::invalid_operation(format!(
                "Map is required to generate an index, you cannot create an index without a valid Map property (in index {}).",
                self.name
            )));
        }

        for options in self.vector_indexes.values() {
            options.validate()?;
        }

        let mut definition = self.template;
        definition.name = self.name;
        definition.maps = self.maps;
        definition.reduce = self.reduce;
        definition.lock_mode = self.lock_mode;
        definition.priority = self.priority;
        definition.deployment_mode = self.deployment_mode;
        definition.state = self.state;
        definition.output_reduce_to_collection = self.output_reduce_to_collection;
        // C# initializes the pattern with the collection name and replaces it only when a
        // pattern expression is set.
        definition.pattern_for_output_reduce_to_collection_references = self
            .pattern_for_output_reduce_to_collection_references
            .or_else(|| self.pattern_references_collection_name.clone());
        definition.pattern_references_collection_name = self.pattern_references_collection_name;
        definition.compound_fields = self.compound_fields;

        let fields = &mut definition.fields;
        for (field, indexing) in self.indexes {
            fields.entry(field).or_default().indexing = Some(indexing);
        }
        for (field, storage) in self.stores {
            fields.entry(field).or_default().storage = Some(storage);
        }
        for (field, analyzer) in self.analyzers {
            fields.entry(field).or_default().analyzer = Some(analyzer);
        }
        for (field, term_vector) in self.term_vectors {
            fields.entry(field).or_default().term_vector = Some(term_vector);
        }
        for (field, spatial) in self.spatial_indexes {
            fields.entry(field).or_default().spatial = Some(spatial);
        }
        for (field, vector) in self.vector_indexes {
            fields.entry(field).or_default().vector = Some(vector);
        }
        for field in self.suggestions {
            fields.entry(field).or_default().suggestions = Some(true);
        }

        definition.additional_sources = self.additional_sources;
        definition.additional_assemblies = self.additional_assemblies;
        definition.configuration = self.configuration;
        definition.archived_data_processing_behavior = self.archived_data_processing_behavior;
        Ok(definition)
    }
}

impl IndexDefinition {
    /// A [`IndexDefinitionBuilder`] for an index named `index_name`.
    pub fn builder(index_name: impl Into<String>) -> IndexDefinitionBuilder {
        IndexDefinitionBuilder::new(index_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::indexes::IndexType;
    use crate::documents::indexes::spatial::{SpatialBounds, SpatialOptionsFactory, SpatialUnits};
    use crate::documents::indexes::test_tasks::{definition_fixture as fixture, fixture_maps};

    fn users_by_name() -> IndexDefinitionBuilder {
        let (maps, _) = fixture_maps("task_users_by_name");
        IndexDefinitionBuilder::new("Users/ByName")
            .map(&maps[0])
            .index("Name", FieldIndexing::Search)
            .store("Name", FieldStorage::Yes)
            .analyze("Name", "StandardAnalyzer")
            .term_vector("Name", FieldTermVector::WithPositionsAndOffsets)
            .suggestion("Name")
            .index("LastName", FieldIndexing::Exact)
            .store("LastName", FieldStorage::No)
    }

    fn users_full() -> IndexDefinitionBuilder {
        let (maps, _) = fixture_maps("task_users_full");
        let factory = SpatialOptionsFactory::new();
        IndexDefinitionBuilder::new("Users/Full")
            .map(&maps[0])
            .spatial(
                "Location",
                factory
                    .geography()
                    .quad_prefix_tree_index(12, SpatialUnits::Miles),
            )
            .spatial(
                "Wkt",
                factory
                    .cartesian()
                    .quad_prefix_tree_index(5, SpatialBounds::new(0.0, 0.0, 100.0, 200.0))
                    .unwrap(),
            )
            .store_all_fields(FieldStorage::Yes)
            .priority(IndexPriority::High)
            .lock_mode(IndexLockMode::LockedIgnore)
            .deployment_mode(IndexDeploymentMode::Rolling)
            .state(IndexState::Idle)
            .archived_data_processing_behavior(ArchivedDataProcessingBehavior::IncludeArchived)
            .configuration("Indexing.MapBatchSize", "128")
            .search_engine_type(SearchEngineType::Corax)
            .additional_source("Helper", "public static class Helper { }")
            .additional_assembly(
                AdditionalAssembly::from_nuget(
                    "Bogus",
                    "34.0.2",
                    Some("https://api.nuget.org/v3/index.json"),
                )
                .unwrap()
                .with_usings(["Bogus"]),
            )
            .additional_assembly(AdditionalAssembly::from_runtime("System.Net.Http").unwrap())
            .compound_field("Name", "Wkt")
    }

    fn json(definition: &IndexDefinition) -> String {
        serde_json::to_string(definition).unwrap()
    }

    #[test]
    fn builds_what_the_csharp_tasks_build() {
        assert_eq!(
            json(&users_by_name().build().unwrap()),
            fixture("task_users_by_name")
        );
        assert_eq!(
            json(&users_full().build().unwrap()),
            fixture("task_users_full")
        );

        let (maps, reduce) = fixture_maps("task_orders_totals");
        let orders = IndexDefinitionBuilder::new("Orders/Totals")
            .map(&maps[0])
            .reduce(reduce.clone().unwrap())
            .output_reduce_to_collection("OrderTotals")
            .pattern_references_collection_name("OrderTotalsReferences")
            .pattern_for_output_reduce_to_collection_references("reports/{Company}")
            .store("Count", FieldStorage::Yes)
            .build()
            .unwrap();
        assert_eq!(json(&orders), fixture("task_orders_totals"));
        assert_eq!(orders.index_type().unwrap(), IndexType::MapReduce);

        let pattern_bug = IndexDefinitionBuilder::new("Orders/PatternBug")
            .map(&maps[0])
            .reduce(reduce.unwrap())
            .output_reduce_to_collection("OrderTotals")
            .pattern_references_collection_name("OrderTotalsReferences")
            .build()
            .unwrap();
        assert_eq!(json(&pattern_bug), fixture("task_orders_pattern_bug"));

        let (maps, _) = fixture_maps("task_people_by_name");
        let people = maps
            .iter()
            .fold(IndexDefinitionBuilder::new("People/ByName"), |b, m| {
                b.map(m)
            })
            .index("Name", FieldIndexing::Search)
            .build()
            .unwrap();
        assert_eq!(json(&people), fixture("task_people_by_name"));
    }

    #[test]
    fn builds_counters_and_time_series_definitions_like_csharp() {
        for (name, fixture_name, counters) in [
            ("Companies/ByCounter", "task_companies_by_counter", true),
            ("Counters/All", "task_counters_all", true),
            ("Counters/MultiMap", "task_counters_multi_map", true),
            ("Companies/ByCounterJs", "task_counters_js", true),
            (
                "Companies/ByTimeSeries",
                "task_companies_by_time_series",
                false,
            ),
            ("TimeSeries/MultiMap", "task_time_series_multi_map", false),
            ("Companies/ByTimeSeriesJs", "task_time_series_js", false),
        ] {
            let (maps, _) = fixture_maps(fixture_name);
            let builder = if counters {
                IndexDefinitionBuilder::for_counters(name)
            } else {
                IndexDefinitionBuilder::for_time_series(name)
            };
            let definition = maps.iter().fold(builder, |b, m| b.map(m)).build().unwrap();
            assert_eq!(json(&definition), fixture(fixture_name), "{fixture_name}");
        }
    }

    #[test]
    fn validates_like_csharp() {
        let error = IndexDefinitionBuilder::new("Users/ByName")
            .build()
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Map is required to generate an index, you cannot create an index without a valid Map property (in index Users/ByName)."
        );
        let error = IndexDefinitionBuilder::new("x".repeat(257))
            .map("docs.Users.Select(u => u)")
            .build()
            .unwrap_err();
        assert!(matches!(error, Error::InvalidArgument { .. }));
        assert!(
            IndexDefinitionBuilder::new("x".repeat(256))
                .map("docs.Users.Select(u => u)")
                .build()
                .is_ok()
        );
    }

    #[test]
    fn builds_vector_fields_like_csharp() {
        use crate::documents::indexes::vector::{VectorEmbeddingType, VectorOptionsFactory};
        let (maps, _) = fixture_maps("task_dtos_by_vector");
        let definition = IndexDefinitionBuilder::new("Dtos/ByVector")
            .map(&maps[0])
            .vector(
                "Embedding",
                VectorOptionsFactory::new()
                    .source_embedding(VectorEmbeddingType::Single)
                    .destination_embedding(VectorEmbeddingType::Int8)
                    .unwrap()
                    .dimensions(Some(3))
                    .number_of_candidates(20)
                    .number_of_edges(10),
            )
            .vector(
                "Quantized",
                VectorOptionsFactory::new().source_embedding(VectorEmbeddingType::Int8),
            )
            .vector(
                "Text",
                VectorOptionsFactory::new()
                    .source_embedding(VectorEmbeddingType::Text)
                    .destination_embedding(VectorEmbeddingType::Binary)
                    .unwrap(),
            )
            .store("Text", FieldStorage::Yes)
            .search_engine_type(SearchEngineType::Corax)
            .build()
            .unwrap();
        assert_eq!(json(&definition), fixture("task_dtos_by_vector"));
    }

    #[test]
    fn validates_vector_options_like_csharp() {
        use crate::documents::indexes::vector::VectorOptionsFactory;
        // definitions.json "task_dtos_invalid_vector": C# wraps this message in an
        // IndexCompilationException.
        let expected = fixture("task_dtos_invalid_vector");
        let error = IndexDefinitionBuilder::new("Dtos/InvalidVector")
            .map("docs.Dtos.Select(d => new { Embedding = this.CreateVector(d.Embedding) })")
            .vector("Embedding", VectorOptionsFactory::new().dimensions(Some(0)))
            .build()
            .unwrap_err();
        let Error::InvalidOperation { message } = &error else {
            panic!("expected an invalid operation, got {error:?}");
        };
        assert!(expected.ends_with(&format!("InvalidOperationException: {message}")));
    }

    #[test]
    fn the_last_value_of_a_field_option_wins() {
        let definition = IndexDefinition::builder("x")
            .map("docs.Users.Select(u => u)")
            .index("Name", FieldIndexing::Search)
            .index("Name", FieldIndexing::Exact)
            .build()
            .unwrap();
        assert_eq!(
            definition.fields["Name"].indexing,
            Some(FieldIndexing::Exact)
        );
    }
}
