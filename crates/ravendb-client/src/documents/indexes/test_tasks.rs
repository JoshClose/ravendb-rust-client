//! Ports of the index tasks in `tests/fixtures/indexes/generator/Program.cs`, for the unit
//! tests that compare with what the C# client produced for them. The maps and reduces are the
//! text C#'s LINQ translation produced, read from the fixtures.

use super::spatial::{SpatialBounds, SpatialOptionsFactory, SpatialUnits};
use super::{
    AdditionalAssembly, FieldIndexing, FieldStorage, FieldTermVector, IndexCreationTask,
    IndexDefinition, IndexDefinitionBuilder, IndexDeploymentMode, IndexFieldOptions, IndexLockMode,
    IndexPriority, IndexState, SearchEngineType,
};
use crate::documents::conventions::DocumentConventions;
use crate::documents::data_archival::ArchivedDataProcessingBehavior;
use crate::exceptions::Result;
use serde_json::Value;

/// A definition from `definitions.json`, as C# serialized it.
pub(crate) fn definition_fixture(name: &str) -> String {
    let definitions: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/indexes/definitions.json"
    ))
    .unwrap();
    definitions[name]
        .as_str()
        .unwrap_or_else(|| panic!("no definition fixture named {name}"))
        .to_owned()
}

/// The maps and reduce of a definition fixture.
pub(crate) fn fixture_maps(name: &str) -> (Vec<String>, Option<String>) {
    let definition: Value = serde_json::from_str(&definition_fixture(name)).unwrap();
    let maps = definition["Maps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap().to_owned())
        .collect();
    (maps, definition["Reduce"].as_str().map(str::to_owned))
}

/// `Users_ByName`.
pub(crate) struct UsersByName;

impl IndexCreationTask for UsersByName {
    fn index_name(&self) -> String {
        "Users/ByName".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        let (maps, _) = fixture_maps("task_users_by_name");
        IndexDefinitionBuilder::new(self.index_name())
            .map(&maps[0])
            .index("Name", FieldIndexing::Search)
            .store("Name", FieldStorage::Yes)
            .analyze("Name", "StandardAnalyzer")
            .term_vector("Name", FieldTermVector::WithPositionsAndOffsets)
            .suggestion("Name")
            .index("LastName", FieldIndexing::Exact)
            .store("LastName", FieldStorage::No)
            .build()
    }
}

/// `Users_Full`: its settings are the task's, applied when deployed.
pub(crate) struct UsersFull;

impl IndexCreationTask for UsersFull {
    fn index_name(&self) -> String {
        "Users/Full".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        let (maps, _) = fixture_maps("task_users_full");
        let factory = SpatialOptionsFactory::new();
        IndexDefinitionBuilder::new(self.index_name())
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
                    .quad_prefix_tree_index(5, SpatialBounds::new(0.0, 0.0, 100.0, 200.0))?,
            )
            .store_all_fields(FieldStorage::Yes)
            .configuration("Indexing.MapBatchSize", "128")
            .additional_source("Helper", "public static class Helper { }")
            .additional_assembly(
                AdditionalAssembly::from_nuget(
                    "Bogus",
                    "34.0.2",
                    Some("https://api.nuget.org/v3/index.json"),
                )?
                .with_usings(["Bogus"]),
            )
            .additional_assembly(AdditionalAssembly::from_runtime("System.Net.Http")?)
            .compound_field("Name", "Wkt")
            .build()
    }

    fn priority(&self) -> Option<IndexPriority> {
        Some(IndexPriority::High)
    }

    fn lock_mode(&self) -> Option<IndexLockMode> {
        Some(IndexLockMode::LockedIgnore)
    }

    fn deployment_mode(&self) -> Option<IndexDeploymentMode> {
        Some(IndexDeploymentMode::Rolling)
    }

    fn state(&self) -> Option<IndexState> {
        Some(IndexState::Idle)
    }

    fn search_engine_type(&self) -> Option<SearchEngineType> {
        Some(SearchEngineType::Corax)
    }

    fn archived_data_processing_behavior(&self) -> Option<ArchivedDataProcessingBehavior> {
        Some(ArchivedDataProcessingBehavior::IncludeArchived)
    }
}

/// `Users_ByNameJs` (an `AbstractJavaScriptIndexCreationTask`).
pub(crate) struct UsersByNameJs;

impl IndexCreationTask for UsersByNameJs {
    fn index_name(&self) -> String {
        "Users/ByNameJs".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        let (maps, reduce) = fixture_maps("task_users_by_name_js");
        let mut definition = IndexDefinition::new();
        definition.maps.extend(maps);
        definition.reduce = reduce;
        definition.fields.insert(
            "Name".into(),
            IndexFieldOptions::new().indexing(FieldIndexing::Search),
        );
        Ok(definition)
    }

    fn priority(&self) -> Option<IndexPriority> {
        Some(IndexPriority::Low)
    }

    fn is_map_reduce(&self) -> bool {
        true
    }
}

/// `Dtos_ByVector` (7.2): vector fields set with `Vector(field, factory)`.
pub(crate) struct DtosByVector;

impl IndexCreationTask for DtosByVector {
    fn index_name(&self) -> String {
        "Dtos/ByVector".into()
    }

    fn create_index_definition(&self, _: &DocumentConventions) -> Result<IndexDefinition> {
        use super::vector::{VectorEmbeddingType, VectorOptionsFactory};
        let (maps, _) = fixture_maps("task_dtos_by_vector");
        IndexDefinitionBuilder::new(self.index_name())
            .map(&maps[0])
            .vector(
                "Embedding",
                VectorOptionsFactory::new()
                    .source_embedding(VectorEmbeddingType::Single)
                    .destination_embedding(VectorEmbeddingType::Int8)?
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
                    .destination_embedding(VectorEmbeddingType::Binary)?,
            )
            .store("Text", FieldStorage::Yes)
            .build()
    }

    fn search_engine_type(&self) -> Option<SearchEngineType> {
        Some(SearchEngineType::Corax)
    }
}
