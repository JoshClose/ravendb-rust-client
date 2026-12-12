//! Port of `Raven.Client/Documents/Indexes/IndexDefinition.cs` (with
//! `IndexDefinitionCompareDifferences`), `IndexDefinitionBase.cs`,
//! `IndexDefinitionClusterState.cs`, and the `CountersIndexDefinition` and
//! `TimeSeriesIndexDefinition` subclasses.
//!
//! Not ported: `GetHashCode` and `GetIndexHash` (the server uses them to compute index etags).

use super::field_options::eq_ignore_case;
use super::index_definition_helper::{detect_static_index_source_type, detect_static_index_type};
use super::{
    AdditionalAssembly, FieldIndexing, FieldStorage, FieldTermVector, IndexConfiguration,
    IndexDeploymentMode, IndexFieldOptions, IndexLockMode, IndexPriority, IndexSchemaDefinitions,
    IndexSourceType, IndexState, IndexType,
};
use crate::constants;
use crate::documents::data_archival::ArchivedDataProcessingBehavior;
use crate::exceptions::{Error, Result};
use indexmap::{IndexMap, IndexSet};
use serde::ser::{Error as _, SerializeMap};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::ops::{BitOr, BitOrAssign};

/// Which C# class a definition stands for: `CountersIndexDefinition` and
/// `TimeSeriesIndexDefinition` always report their source type (and C# writes it first).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum DefinitionKind {
    #[default]
    Index,
    Counters,
    TimeSeries,
}

/// Port of the internal `IndexDefinitionClusterState`, written by the server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct IndexDefinitionClusterState {
    #[serde(default)]
    last_index: i64,
    #[serde(default)]
    last_state_index: i64,
    #[serde(default)]
    last_rolling_deployment_index: i64,
}

/// The definition of a static index (C#'s `IndexDefinition`): its maps and reduce, written
/// in C# LINQ syntax or JavaScript, and how its fields are stored and indexed.
///
/// Build one with [`IndexDefinitionBuilder`](super::IndexDefinitionBuilder), or set the
/// fields directly:
///
/// ```
/// use ravendb_client::documents::indexes::{IndexDefinition, IndexType};
///
/// let mut definition = IndexDefinition::new();
/// definition.name = "Users/ByName".into();
/// definition.maps.insert("from u in docs.Users select new { u.Name }".into());
/// assert_eq!(definition.index_type()?, IndexType::Map);
/// # Ok::<(), ravendb_client::Error>(())
/// ```
///
/// The type and source type are detected from the maps unless the definition came from
/// the server, which reports them. Equality is C#'s `Equals`: two definitions are equal
/// when their maps, reduce, fields and configuration are (see [`compare`](Self::compare)).
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct IndexDefinition {
    /// Port of `Name`.
    pub name: String,
    /// Port of `Priority`.
    pub priority: Option<IndexPriority>,
    /// Port of `State`.
    pub state: Option<IndexState>,
    /// Port of `LockMode`.
    pub lock_mode: Option<IndexLockMode>,
    /// Port of `AdditionalSources`: C# source files compiled with the index, by name.
    pub additional_sources: IndexMap<String, String>,
    /// Port of `CompoundFields`: field pairs the Corax engine can use to optimize queries.
    pub compound_fields: Vec<Vec<String>>,
    /// Port of `AdditionalAssemblies`.
    pub additional_assemblies: Vec<AdditionalAssembly>,
    /// Port of `Maps` (a set in C#, kept in insertion order).
    pub maps: IndexSet<String>,
    /// Port of `Reduce`.
    pub reduce: Option<String>,
    /// Port of `Fields`: field options by field name ([`ALL_FIELDS`] for every field).
    ///
    /// [`ALL_FIELDS`]: crate::constants::documents::indexing::fields::ALL_FIELDS
    pub fields: IndexMap<String, IndexFieldOptions>,
    /// Port of `Configuration`.
    pub configuration: IndexConfiguration,
    /// Port of `SchemaDefinitions` (7.2): JSON schemas by collection, for
    /// `Schema.GetErrorsFor(doc)` in the maps.
    pub schema_definitions: Option<IndexSchemaDefinitions>,
    /// Port of `ArchivedDataProcessingBehavior`.
    pub archived_data_processing_behavior: Option<ArchivedDataProcessingBehavior>,
    /// Port of `OutputReduceToCollection`: the collection the reduce results are written to
    /// as documents.
    pub output_reduce_to_collection: Option<String>,
    /// Port of `ReduceOutputIndex`: part of the ids of the output documents.
    pub reduce_output_index: Option<i64>,
    /// Port of `PatternForOutputReduceToCollectionReferences`: the id pattern of the
    /// reference documents pointing at the output documents (`reports/daily/{OrderedAt}`).
    pub pattern_for_output_reduce_to_collection_references: Option<String>,
    /// Port of `PatternReferencesCollectionName`: the collection of the reference documents.
    pub pattern_references_collection_name: Option<String>,
    /// Port of `DeploymentMode`.
    pub deployment_mode: Option<IndexDeploymentMode>,
    source_type: Option<IndexSourceType>,
    index_type: Option<IndexType>,
    kind: DefinitionKind,
    cluster_state: IndexDefinitionClusterState,
}

impl IndexDefinition {
    /// Port of `IndexDefinition()`: an empty definition.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `CountersIndexDefinition()`: an empty definition of an index over counters.
    /// Its [`source_type`](Self::source_type) is always `Counters`.
    pub fn for_counters() -> Self {
        Self {
            kind: DefinitionKind::Counters,
            ..Self::default()
        }
    }

    /// Port of `TimeSeriesIndexDefinition()`: an empty definition of an index over time
    /// series. Its [`source_type`](Self::source_type) is always `TimeSeries`.
    pub fn for_time_series() -> Self {
        Self {
            kind: DefinitionKind::TimeSeries,
            ..Self::default()
        }
    }

    /// Port of `SourceType`: what the index reads. Counters and time-series definitions
    /// say so; otherwise the value the server reported, or the source type detected from
    /// the maps ([`detect_static_index_source_type`](Self::detect_static_index_source_type)).
    pub fn source_type(&self) -> Result<IndexSourceType> {
        match self.kind {
            DefinitionKind::Counters => return Ok(IndexSourceType::Counters),
            DefinitionKind::TimeSeries => return Ok(IndexSourceType::TimeSeries),
            DefinitionKind::Index => {}
        }
        match &self.source_type {
            Some(source_type) if *source_type != IndexSourceType::None => Ok(source_type.clone()),
            _ => self.detect_static_index_source_type(),
        }
    }

    /// Port of `Type`: the value the server reported, or the type detected from the first
    /// map and the reduce ([`detect_static_index_type`](Self::detect_static_index_type)).
    pub fn index_type(&self) -> Result<IndexType> {
        match &self.index_type {
            Some(index_type) if *index_type != IndexType::None => Ok(index_type.clone()),
            _ => self.detect_static_index_type(),
        }
    }

    /// Port of `DetectStaticIndexSourceType`: the source type of the maps, which must all
    /// agree.
    pub fn detect_static_index_source_type(&self) -> Result<IndexSourceType> {
        if self.maps.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'Index definition contains no Maps')",
            ));
        }
        let mut source_type = IndexSourceType::None;
        for map in &self.maps {
            let map_source_type = detect_static_index_source_type(map)?;
            if source_type == IndexSourceType::None {
                source_type = map_source_type;
                continue;
            }
            if source_type != map_source_type {
                return Err(Error::invalid_operation(
                    "Index definition cannot contain Maps with different source types.",
                ));
            }
        }
        Ok(source_type)
    }

    /// Port of `DetectStaticIndexType`: the type of the first map and the reduce.
    pub fn detect_static_index_type(&self) -> Result<IndexType> {
        let Some(first_map) = self.maps.first() else {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'Index definitions contains no Maps')",
            ));
        };
        detect_static_index_type(first_map, self.reduce.as_deref())
    }

    /// Port of `RemoveDefaultValues`: drops field options that only repeat the server's
    /// defaults, and fields left with nothing set. Nothing is removed when there are
    /// options for [`ALL_FIELDS`](crate::constants::documents::indexing::fields::ALL_FIELDS).
    pub fn remove_default_values(&mut self) {
        // do not remove default values if we have default field options specified
        if self
            .fields
            .contains_key(constants::documents::indexing::fields::ALL_FIELDS)
        {
            return;
        }
        self.fields.retain(|_, field| {
            let mut all_default = true;
            if let Some(storage) = &field.storage {
                if *storage == FieldStorage::No {
                    field.storage = None;
                } else {
                    all_default = false;
                }
            }
            if let Some(indexing) = &field.indexing {
                if *indexing == FieldIndexing::Default {
                    field.indexing = None;
                } else {
                    all_default = false;
                }
            }
            if field
                .analyzer
                .as_deref()
                .is_none_or(|a| a.trim().is_empty())
            {
                field.analyzer = None;
            } else {
                all_default = false;
            }
            if let Some(term_vector) = &field.term_vector {
                if *term_vector == FieldTermVector::No {
                    field.term_vector = None;
                } else {
                    all_default = false;
                }
            }
            if let Some(suggestions) = field.suggestions {
                if suggestions {
                    all_default = false;
                } else {
                    field.suggestions = None;
                }
            }
            all_default = all_default && field.spatial.is_none() && field.vector.is_none();
            !all_default
        });
    }

    /// Port of `Compare`: what differs between this definition and `other`.
    ///
    /// Maps, reduces and additional sources compare with line endings normalized; the
    /// output-collection settings case-insensitively; an unset lock mode, priority or state
    /// matches `Unlock`, `Normal` and `Normal`; an unset deployment mode on `other` matches
    /// any.
    pub fn compare(&self, other: &IndexDefinition) -> IndexDefinitionCompareDifferences {
        type D = IndexDefinitionCompareDifferences;
        let mut result = D::NONE;
        if std::ptr::eq(self, other) {
            return result;
        }

        if !set_equals(&self.maps, &other.maps) {
            let maps: IndexSet<String> = self.maps.iter().map(|m| normalize(m)).collect();
            let other_maps: IndexSet<String> = other.maps.iter().map(|m| normalize(m)).collect();
            if !set_equals(&maps, &other_maps) {
                result |= D::MAPS;
            }
        }

        if self.reduce != other.reduce
            && self.reduce.as_deref().map(normalize) != other.reduce.as_deref().map(normalize)
        {
            result |= D::REDUCE;
        }

        if other.fields != self.fields {
            result |= D::FIELDS;
        }

        if self.configuration != other.configuration {
            result |= D::CONFIGURATION;
        }

        // C#'s DictionaryExtensions.ContentEquals: unset differs from empty.
        if self.schema_definitions != other.schema_definitions {
            result |= D::SCHEMA_VALIDATION_CONFIGURATION;
        }

        if !eq_ignore_case_opt(
            &self.output_reduce_to_collection,
            &other.output_reduce_to_collection,
        ) || !eq_ignore_case_opt(
            &self.pattern_for_output_reduce_to_collection_references,
            &other.pattern_for_output_reduce_to_collection_references,
        ) || !eq_ignore_case_opt(
            &self.pattern_references_collection_name,
            &other.pattern_references_collection_name,
        ) {
            result |= D::REDUCE;
        }

        if !same_or_default(&self.lock_mode, &other.lock_mode, &IndexLockMode::Unlock) {
            result |= D::LOCK_MODE;
        }

        if self.archived_data_processing_behavior != other.archived_data_processing_behavior {
            result |= D::ARCHIVED_DATA_PROCESSING_BEHAVIOR;
        }

        if !same_or_default(&self.priority, &other.priority, &IndexPriority::Normal) {
            result |= D::PRIORITY;
        }

        if !same_or_default(&self.state, &other.state, &IndexState::Normal) {
            result |= D::STATE;
        }

        if self.deployment_mode != other.deployment_mode && other.deployment_mode.is_some() {
            result |= D::DEPLOYMENT_MODE;
        }

        if self.compound_fields.len() != other.compound_fields.len()
            || self
                .compound_fields
                .iter()
                .any(|compound_field| !other.compound_fields.contains(compound_field))
        {
            result |= D::COMPOUND_FIELDS;
        }

        if self.additional_sources != other.additional_sources {
            let sources: IndexMap<&String, String> = self
                .additional_sources
                .iter()
                .map(|(k, v)| (k, normalize(v)))
                .collect();
            let other_sources: IndexMap<&String, String> = other
                .additional_sources
                .iter()
                .map(|(k, v)| (k, normalize(v)))
                .collect();
            if sources != other_sources {
                result |= D::ADDITIONAL_SOURCES;
            }
        }

        // C#: HashSet.SetEquals with AdditionalAssembly.Equals.
        let assemblies_equal = self
            .additional_assemblies
            .iter()
            .all(|a| other.additional_assemblies.iter().any(|b| a == b))
            && other
                .additional_assemblies
                .iter()
                .all(|b| self.additional_assemblies.iter().any(|a| a == b));
        if !assemblies_equal {
            result |= D::ADDITIONAL_ASSEMBLIES;
        }

        result
    }

    /// Port of the internal `ReIndexRequiredMask`: differences that make the server rebuild
    /// the index.
    pub(crate) const RE_INDEX_REQUIRED_MASK: IndexDefinitionCompareDifferences =
        IndexDefinitionCompareDifferences(
            IndexDefinitionCompareDifferences::MAPS.0
                | IndexDefinitionCompareDifferences::REDUCE.0
                | IndexDefinitionCompareDifferences::FIELDS.0
                | IndexDefinitionCompareDifferences::CONFIGURATION.0
                | IndexDefinitionCompareDifferences::ADDITIONAL_SOURCES.0
                | IndexDefinitionCompareDifferences::ADDITIONAL_ASSEMBLIES.0,
        );

    /// Whether this definition and `other` differ in a way that makes the server rebuild
    /// the index (C#'s `ReIndexRequiredMask`).
    pub fn requires_reindex(&self, other: &IndexDefinition) -> bool {
        self.compare(other).intersects(Self::RE_INDEX_REQUIRED_MASK)
    }
}

/// C#'s `Equals(IndexDefinition)`: maps, reduce (including the output-collection settings),
/// fields and configuration.
impl PartialEq for IndexDefinition {
    fn eq(&self, other: &Self) -> bool {
        let result = self.compare(other);
        !result.intersects(
            IndexDefinitionCompareDifferences::MAPS
                | IndexDefinitionCompareDifferences::REDUCE
                | IndexDefinitionCompareDifferences::CONFIGURATION
                | IndexDefinitionCompareDifferences::FIELDS,
        )
    }
}

/// C#'s `ToString`: the name.
impl fmt::Display for IndexDefinition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

fn set_equals(a: &IndexSet<String>, b: &IndexSet<String>) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.contains(x))
}

/// C#'s `Normalize`: line endings unified (C# uses `Environment.NewLine`; any fixed target
/// compares the same).
fn normalize(value: &str) -> String {
    value.replace("\r\n", "\n")
}

fn eq_ignore_case_opt(a: &Option<String>, b: &Option<String>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => eq_ignore_case(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn same_or_default<T: PartialEq>(a: &Option<T>, b: &Option<T>, default: &T) -> bool {
    a == b
        || (a.is_none() && b.as_ref() == Some(default))
        || (a.as_ref() == Some(default) && b.is_none())
}

/// Written in C#'s property order, nulls included. Fails when the type or source type
/// can't be detected (no maps, or maps with different source types), as C# does.
impl Serialize for IndexDefinition {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let source_type = self.source_type().map_err(S::Error::custom)?;
        let index_type = self.index_type().map_err(S::Error::custom)?;
        let forced_source_type = self.kind != DefinitionKind::Index;

        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("ClusterState", &self.cluster_state)?;
        if forced_source_type {
            // CountersIndexDefinition and TimeSeriesIndexDefinition override SourceType, so
            // C# writes it first.
            map.serialize_entry("SourceType", &source_type)?;
        }
        map.serialize_entry("LockMode", &self.lock_mode)?;
        map.serialize_entry("AdditionalSources", &self.additional_sources)?;
        map.serialize_entry("CompoundFields", &self.compound_fields)?;
        map.serialize_entry("AdditionalAssemblies", &self.additional_assemblies)?;
        map.serialize_entry("Maps", &self.maps)?;
        map.serialize_entry("Reduce", &self.reduce)?;
        map.serialize_entry("Fields", &self.fields)?;
        map.serialize_entry("Configuration", &self.configuration)?;
        map.serialize_entry("SchemaDefinitions", &self.schema_definitions)?;
        if !forced_source_type {
            map.serialize_entry("SourceType", &source_type)?;
        }
        map.serialize_entry(
            "ArchivedDataProcessingBehavior",
            &self.archived_data_processing_behavior,
        )?;
        map.serialize_entry("Type", &index_type)?;
        map.serialize_entry(
            "OutputReduceToCollection",
            &self.output_reduce_to_collection,
        )?;
        map.serialize_entry("ReduceOutputIndex", &self.reduce_output_index)?;
        map.serialize_entry(
            "PatternForOutputReduceToCollectionReferences",
            &self.pattern_for_output_reduce_to_collection_references,
        )?;
        map.serialize_entry(
            "PatternReferencesCollectionName",
            &self.pattern_references_collection_name,
        )?;
        map.serialize_entry("DeploymentMode", &self.deployment_mode)?;
        map.serialize_entry("Name", &(!self.name.is_empty()).then_some(&self.name))?;
        map.serialize_entry("Priority", &self.priority)?;
        map.serialize_entry("State", &self.state)?;
        map.end()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct IndexDefinitionDto {
    #[serde(default, deserialize_with = "null_as_default")]
    cluster_state: IndexDefinitionClusterState,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    priority: Option<IndexPriority>,
    #[serde(default)]
    state: Option<IndexState>,
    #[serde(default)]
    lock_mode: Option<IndexLockMode>,
    #[serde(default, deserialize_with = "null_as_default")]
    additional_sources: IndexMap<String, String>,
    #[serde(default, deserialize_with = "null_as_default")]
    compound_fields: Vec<Vec<String>>,
    #[serde(default, deserialize_with = "null_as_default")]
    additional_assemblies: Vec<AdditionalAssembly>,
    #[serde(default, deserialize_with = "null_as_default")]
    maps: IndexSet<String>,
    #[serde(default)]
    reduce: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    fields: IndexMap<String, Option<IndexFieldOptions>>,
    #[serde(default)]
    configuration: IndexConfiguration,
    #[serde(default)]
    schema_definitions: Option<IndexSchemaDefinitions>,
    #[serde(default)]
    source_type: Option<IndexSourceType>,
    #[serde(default)]
    archived_data_processing_behavior: Option<ArchivedDataProcessingBehavior>,
    #[serde(default, rename = "Type")]
    index_type: Option<IndexType>,
    #[serde(default)]
    output_reduce_to_collection: Option<String>,
    #[serde(default)]
    reduce_output_index: Option<i64>,
    #[serde(default)]
    pattern_for_output_reduce_to_collection_references: Option<String>,
    #[serde(default)]
    pattern_references_collection_name: Option<String>,
    #[serde(default)]
    deployment_mode: Option<IndexDeploymentMode>,
}

impl<'de> Deserialize<'de> for IndexDefinition {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let dto = IndexDefinitionDto::deserialize(deserializer)?;
        Ok(IndexDefinition {
            name: dto.name.unwrap_or_default(),
            priority: dto.priority,
            state: dto.state,
            lock_mode: dto.lock_mode,
            additional_sources: dto.additional_sources,
            compound_fields: dto.compound_fields,
            additional_assemblies: dto.additional_assemblies,
            maps: dto.maps,
            reduce: dto.reduce,
            fields: dto
                .fields
                .into_iter()
                .map(|(name, options)| (name, options.unwrap_or_default()))
                .collect(),
            configuration: dto.configuration,
            schema_definitions: dto.schema_definitions,
            archived_data_processing_behavior: dto.archived_data_processing_behavior,
            output_reduce_to_collection: dto.output_reduce_to_collection,
            reduce_output_index: dto.reduce_output_index,
            pattern_for_output_reduce_to_collection_references: dto
                .pattern_for_output_reduce_to_collection_references,
            pattern_references_collection_name: dto.pattern_references_collection_name,
            deployment_mode: dto.deployment_mode,
            source_type: dto.source_type,
            index_type: dto.index_type,
            kind: DefinitionKind::Index,
            cluster_state: dto.cluster_state,
        })
    }
}

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    crate::http::server_node::null_as_default(deserializer)
}

/// Port of `IndexDefinitionCompareDifferences`, a C# `[Flags]` enum: what
/// [`IndexDefinition::compare`] found different.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct IndexDefinitionCompareDifferences(u32);

impl IndexDefinitionCompareDifferences {
    /// `None`.
    pub const NONE: Self = Self(0);
    /// `Maps`.
    pub const MAPS: Self = Self(1 << 1);
    /// `Reduce`.
    pub const REDUCE: Self = Self(1 << 3);
    /// `Fields`.
    pub const FIELDS: Self = Self(1 << 5);
    /// `Configuration`.
    pub const CONFIGURATION: Self = Self(1 << 6);
    /// `LockMode`.
    pub const LOCK_MODE: Self = Self(1 << 7);
    /// `Priority`.
    pub const PRIORITY: Self = Self(1 << 8);
    /// `State`.
    pub const STATE: Self = Self(1 << 9);
    /// `AdditionalSources`.
    pub const ADDITIONAL_SOURCES: Self = Self(1 << 10);
    /// `AdditionalAssemblies`.
    pub const ADDITIONAL_ASSEMBLIES: Self = Self(1 << 11);
    /// `DeploymentMode`.
    pub const DEPLOYMENT_MODE: Self = Self(1 << 12);
    /// `CompoundFields`.
    pub const COMPOUND_FIELDS: Self = Self(1 << 13);
    /// `ArchivedDataProcessingBehavior`.
    pub const ARCHIVED_DATA_PROCESSING_BEHAVIOR: Self = Self(1 << 14);
    /// `SchemaValidationConfiguration` (7.2): the
    /// [schema definitions](IndexDefinition::schema_definitions) differ.
    pub const SCHEMA_VALIDATION_CONFIGURATION: Self = Self(1 << 15);
    /// `All`.
    pub const ALL: Self = Self(
        Self::MAPS.0
            | Self::REDUCE.0
            | Self::FIELDS.0
            | Self::CONFIGURATION.0
            | Self::LOCK_MODE.0
            | Self::PRIORITY.0
            | Self::STATE.0
            | Self::ADDITIONAL_SOURCES.0
            | Self::ADDITIONAL_ASSEMBLIES.0
            | Self::DEPLOYMENT_MODE.0
            | Self::COMPOUND_FIELDS.0
            | Self::ARCHIVED_DATA_PROCESSING_BEHAVIOR.0
            | Self::SCHEMA_VALIDATION_CONFIGURATION.0,
    );

    /// The C# numeric value.
    pub fn bits(self) -> u32 {
        self.0
    }

    /// Whether every flag of `other` is set (C#'s `HasFlag`).
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether any flag of `other` is set.
    pub fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Whether no flag is set.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl BitOr for IndexDefinitionCompareDifferences {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for IndexDefinitionCompareDifferences {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::indexes::spatial::{SpatialBounds, SpatialOptionsFactory, SpatialUnits};
    use serde_json::Value;

    pub(crate) fn fixture(name: &str) -> String {
        let definitions: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/indexes/definitions.json"
        ))
        .unwrap();
        definitions[name]
            .as_str()
            .unwrap_or_else(|| panic!("no definition fixture named {name}"))
            .to_owned()
    }

    fn simple(name: &str, map: &str) -> IndexDefinition {
        let mut definition = IndexDefinition::new();
        definition.name = name.into();
        definition.maps.insert(map.into());
        definition
    }

    #[test]
    fn writes_definitions_like_csharp() {
        let definition = simple("Users/ByName", "from u in docs.Users select new { u.Name }");
        assert_eq!(
            serde_json::to_string(&definition).unwrap(),
            fixture("default")
        );

        let mut empty = IndexDefinition::new();
        empty
            .maps
            .insert("docs.Users.Select(u => new { u.Name })".into());
        assert_eq!(serde_json::to_string(&empty).unwrap(), fixture("empty"));

        let mut js = simple(
            "Users/ByNameJs",
            "map('Users', function (u) { return { Name: u.Name }; })",
        );
        js.reduce = Some(
            "groupBy(x => x.Name).aggregate(g => ({ Name: g.key, Count: g.values.length }))".into(),
        );
        assert_eq!(serde_json::to_string(&js).unwrap(), fixture("javascript"));
    }

    #[test]
    fn writes_a_full_definition_like_csharp() {
        let mut definition = simple(
            "Orders/Totals",
            "from o in docs.Orders select new { o.Company, Count = 1 }",
        );
        definition
            .maps
            .insert("from o in docs.OldOrders select new { o.Company, Count = 1 }".into());
        definition.reduce = Some("from r in results group r by r.Company into g select new { Company = g.Key, Count = g.Sum(x => x.Count) }".into());
        definition.fields.insert(
            "Company".into(),
            IndexFieldOptions::new()
                .storage(FieldStorage::Yes)
                .indexing(FieldIndexing::Exact)
                .term_vector(FieldTermVector::WithPositions)
                .analyzer("KeywordAnalyzer")
                .suggestions(true),
        );
        let factory = SpatialOptionsFactory::new();
        definition.fields.insert(
            "Location".into(),
            IndexFieldOptions::new()
                .spatial(factory.geography().default_index(SpatialUnits::Miles)),
        );
        definition.fields.insert(
            "Shape".into(),
            IndexFieldOptions::new().spatial(
                factory
                    .cartesian()
                    .quad_prefix_tree_index(6, SpatialBounds::new(-10.5, -20.0, 30.0, 40.25))
                    .unwrap(),
            ),
        );
        definition.fields.insert(
            "Box".into(),
            IndexFieldOptions::new().spatial(
                factory
                    .geography()
                    .bounding_box_index(SpatialUnits::Kilometers),
            ),
        );
        definition
            .fields
            .insert("Count".into(), IndexFieldOptions::new());
        definition.configuration = IndexConfiguration::from([
            ("Indexing.MapBatchSize", "128"),
            ("Indexing.Static.SearchEngineType", "Lucene"),
        ]);
        definition
            .additional_sources
            .insert("Helper".into(), "public static class Helper { }".into());
        definition.additional_assemblies = vec![
            AdditionalAssembly::from_nuget(
                "Bogus",
                "34.0.2",
                Some("https://api.nuget.org/v3/index.json"),
            )
            .unwrap()
            .with_usings(["Bogus", "Bogus.DataSets"]),
            AdditionalAssembly::from_runtime("System.Net.Http").unwrap(),
            AdditionalAssembly::only_usings(["System.Text"]).unwrap(),
            AdditionalAssembly::from_path("/tmp/x.dll").unwrap(),
        ];
        definition.lock_mode = Some(IndexLockMode::LockedError);
        definition.priority = Some(IndexPriority::High);
        definition.state = Some(IndexState::Disabled);
        definition.output_reduce_to_collection = Some("OrderTotals".into());
        definition.reduce_output_index = Some(5);
        definition.pattern_for_output_reduce_to_collection_references =
            Some("reports/{Company}".into());
        definition.pattern_references_collection_name = Some("OrderTotalsReferences".into());
        definition.deployment_mode = Some(IndexDeploymentMode::Rolling);
        definition.compound_fields = vec![vec!["Company".into(), "Count".into()]];
        definition.archived_data_processing_behavior =
            Some(ArchivedDataProcessingBehavior::ArchivedOnly);

        let json = serde_json::to_string(&definition).unwrap();
        assert_eq!(json, fixture("full"));

        // And it reads back to the same definition.
        let read: IndexDefinition = serde_json::from_str(&json).unwrap();
        // As in C#, assemblies without usings never compare equal.
        assert_eq!(
            read.compare(&definition),
            IndexDefinitionCompareDifferences::ADDITIONAL_ASSEMBLIES
        );
        assert_eq!(read, definition);
        assert_eq!(serde_json::to_string(&read).unwrap(), json);
    }

    #[test]
    fn writes_counters_and_time_series_definitions_like_csharp() {
        let mut counters = IndexDefinition::for_counters();
        counters.name = "Companies/ByHeartRate".into();
        counters.maps.insert("from c in counters.Companies.HeartRate select new { HeartBeat = c.Value, c.Name, User = c.DocumentId }".into());
        assert_eq!(
            serde_json::to_string(&counters).unwrap(),
            fixture("counters")
        );

        let mut counters_js = IndexDefinition::for_counters();
        counters_js.name = "Companies/ByHeartRateJs".into();
        counters_js.maps.insert("counters.map('Companies', 'HeartRate', function (counter) { return { HeartBeat: counter.Value, Name: counter.Name, User: counter.DocumentId }; })".into());
        assert_eq!(
            serde_json::to_string(&counters_js).unwrap(),
            fixture("counters_javascript")
        );

        let mut time_series = IndexDefinition::for_time_series();
        time_series.name = "Companies/ByHeartRateTs".into();
        time_series.maps.insert("from ts in timeSeries.Companies.HeartRate from entry in ts.Entries select new { HeartBeat = entry.Values[0], entry.Timestamp.Date, User = ts.DocumentId }".into());
        assert_eq!(
            serde_json::to_string(&time_series).unwrap(),
            fixture("time_series")
        );

        let mut time_series_js = IndexDefinition::for_time_series();
        time_series_js.name = "Companies/ByHeartRateTsJs".into();
        time_series_js.maps.insert("timeSeries.map('Companies', 'HeartRate', function (ts) { return ts.Entries.map(entry => ({ HeartBeat: entry.Values[0], Date: new Date(entry.Timestamp.getFullYear(), entry.Timestamp.getMonth(), entry.Timestamp.getDate()), User: ts.documentId })); })".into());
        assert_eq!(
            serde_json::to_string(&time_series_js).unwrap(),
            fixture("time_series_javascript")
        );
    }

    #[test]
    fn removes_default_values_like_csharp() {
        let mut definition = simple("Users/ByName", "from u in docs.Users select new { u.Name }");
        definition.fields.insert(
            "Name".into(),
            IndexFieldOptions::new()
                .storage(FieldStorage::No)
                .indexing(FieldIndexing::Default)
                .term_vector(FieldTermVector::No)
                .suggestions(false)
                .analyzer(" "),
        );
        definition.fields.insert(
            "Age".into(),
            IndexFieldOptions::new()
                .storage(FieldStorage::Yes)
                .indexing(FieldIndexing::Default),
        );
        definition
            .fields
            .insert("Other".into(), IndexFieldOptions::new());
        definition.remove_default_values();
        assert_eq!(
            serde_json::to_string(&definition).unwrap(),
            fixture("removed_defaults")
        );

        let mut all = simple("x", "from u in docs.Users select u");
        all.fields.insert(
            constants::documents::indexing::fields::ALL_FIELDS.into(),
            IndexFieldOptions::new().storage(FieldStorage::No),
        );
        all.remove_default_values();
        assert_eq!(all.fields.len(), 1);
    }

    #[test]
    fn fails_to_write_without_maps_like_csharp() {
        let error = serde_json::to_string(&IndexDefinition::new()).unwrap_err();
        assert!(error.to_string().contains("contains no Maps"), "{error}");

        let mut mixed = simple("x", "from u in docs.Users select u");
        mixed
            .maps
            .insert("counters.Users.Likes.Select(c => c)".into());
        assert!(matches!(
            mixed.source_type(),
            Err(Error::InvalidOperation { .. })
        ));
    }

    #[test]
    fn reads_definitions_from_the_server() {
        let response: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/indexes/responses/get_index.json"
        ))
        .unwrap();
        let definition: IndexDefinition =
            serde_json::from_value(response["Results"][0].clone()).unwrap();
        assert_eq!(definition.name, "Users/ByName");
        assert_eq!(definition.lock_mode, Some(IndexLockMode::Unlock));
        assert_eq!(definition.index_type().unwrap(), IndexType::Map);
        assert_eq!(
            definition.source_type().unwrap(),
            IndexSourceType::Documents
        );
        assert_eq!(
            definition.configuration.value("Indexing.MapBatchSize"),
            Some("128")
        );
        assert_eq!(
            definition.fields["Name"].indexing,
            Some(FieldIndexing::Search)
        );
        assert_eq!(definition.maps.len(), 1);
        assert!(definition.compound_fields.is_empty());

        // The server's reported type wins over detection.
        let mut reported: IndexDefinition = serde_json::from_str(
            r#"{"Name":"x","Maps":["from u in docs.Users select u"],"Type":"Faulty","SourceType":"Counters"}"#,
        )
        .unwrap();
        assert_eq!(reported.index_type().unwrap(), IndexType::Faulty);
        assert_eq!(reported.source_type().unwrap(), IndexSourceType::Counters);
        reported.index_type = Some(IndexType::None);
        assert_eq!(reported.index_type().unwrap(), IndexType::Map);
    }

    #[test]
    fn compares_like_csharp() {
        type D = IndexDefinitionCompareDifferences;
        let a = simple("a", "from u in docs.Users\r\nselect u");
        let mut b = simple("b", "from u in docs.Users\nselect u");
        assert_eq!(a.compare(&b), D::NONE);
        assert_eq!(a, b);

        b.priority = Some(IndexPriority::Normal);
        b.lock_mode = Some(IndexLockMode::Unlock);
        b.state = Some(IndexState::Normal);
        assert_eq!(a.compare(&b), D::NONE);

        b.priority = Some(IndexPriority::High);
        b.deployment_mode = Some(IndexDeploymentMode::Rolling);
        b.output_reduce_to_collection = Some("X".into());
        let differences = a.compare(&b);
        assert!(differences.contains(D::PRIORITY | D::DEPLOYMENT_MODE | D::REDUCE));
        assert!(!differences.contains(D::MAPS));
        assert_ne!(a, b);
        assert!(a.requires_reindex(&b));

        // An unset deployment mode on the other side matches any.
        let mut c = a.clone();
        c.deployment_mode = Some(IndexDeploymentMode::Parallel);
        assert_eq!(c.compare(&a), D::NONE);
        assert_eq!(a.compare(&c), D::DEPLOYMENT_MODE);
        assert!(!a.requires_reindex(&c));

        let mut d = a.clone();
        d.fields.insert("Name".into(), IndexFieldOptions::new());
        d.compound_fields.push(vec!["A".into(), "B".into()]);
        d.additional_sources.insert("X".into(), "class X {}".into());
        d.additional_assemblies
            .push(AdditionalAssembly::from_runtime("System").unwrap());
        assert_eq!(
            a.compare(&d),
            D::FIELDS | D::COMPOUND_FIELDS | D::ADDITIONAL_SOURCES | D::ADDITIONAL_ASSEMBLIES
        );
        assert_eq!(D::ALL.bits(), 0b1111_1111_1110_1010);
    }

    #[test]
    fn writes_vector_fields_and_schema_definitions_like_csharp() {
        use crate::documents::indexes::vector::{VectorEmbeddingType, VectorOptions};
        let mut definition = simple(
            "Dtos/ByVector",
            "from d in docs.Dtos select new { Embedding = CreateVector(d.Embedding), Text = CreateVector(d.Name), Quantized = CreateVector(d.Quantized), Default = CreateVector(d.Embedding) }",
        );
        definition.fields.insert(
            "Embedding".into(),
            IndexFieldOptions::new().vector(
                VectorOptions::new()
                    .dimensions(Some(256))
                    .source_embedding_type(VectorEmbeddingType::Single)
                    .destination_embedding_type(VectorEmbeddingType::Int8)
                    .number_of_candidates_for_indexing(Some(32))
                    .number_of_edges(Some(16)),
            ),
        );
        definition.fields.insert(
            "Text".into(),
            IndexFieldOptions::new().vector(
                VectorOptions::new()
                    .source_embedding_type(VectorEmbeddingType::Text)
                    .destination_embedding_type(VectorEmbeddingType::Binary),
            ),
        );
        definition.fields.insert(
            "Quantized".into(),
            IndexFieldOptions::new().storage(FieldStorage::Yes).vector(
                VectorOptions::new()
                    .source_embedding_type(VectorEmbeddingType::Int8)
                    .destination_embedding_type(VectorEmbeddingType::Int8),
            ),
        );
        definition.fields.insert(
            "Default".into(),
            IndexFieldOptions::new().vector(VectorOptions::new()),
        );
        definition.configuration =
            IndexConfiguration::from([("Indexing.Static.SearchEngineType", "Corax")]);
        let json = serde_json::to_string(&definition).unwrap();
        assert_eq!(json, fixture("vector"));
        let read: IndexDefinition = serde_json::from_str(&json).unwrap();
        assert_eq!(
            read.compare(&definition),
            IndexDefinitionCompareDifferences::NONE
        );

        let mut schemas = simple(
            "Users/SchemaErrors",
            "from u in docs.Users select new { Errors = Schema.GetErrorsFor(u) }",
        );
        schemas.schema_definitions = Some(IndexSchemaDefinitions::from([
            ("Users", r#"{"properties":{"Name":{"maxLength":10}}}"#),
            ("Companies", r#"{"required":["Name"]}"#),
        ]));
        let json = serde_json::to_string(&schemas).unwrap();
        assert_eq!(json, fixture("schema_definitions"));
        let read: IndexDefinition = serde_json::from_str(&json).unwrap();
        assert_eq!(read.schema_definitions, schemas.schema_definitions);
    }

    #[test]
    fn keeps_vector_fields_when_removing_default_values_like_csharp() {
        use crate::documents::indexes::vector::VectorOptions;
        let mut definition = simple(
            "Dtos/ByVector",
            "from d in docs.Dtos select new { Embedding = CreateVector(d.Embedding) }",
        );
        definition.fields.insert(
            "Embedding".into(),
            IndexFieldOptions::new()
                .storage(FieldStorage::No)
                .indexing(FieldIndexing::Default)
                .vector(VectorOptions::new()),
        );
        definition.fields.insert(
            "Plain".into(),
            IndexFieldOptions::new().storage(FieldStorage::No),
        );
        definition.remove_default_values();
        assert_eq!(
            serde_json::to_string(&definition).unwrap(),
            fixture("removed_defaults_vector")
        );
    }

    #[test]
    fn compares_schema_definitions_like_csharp() {
        let helpers: Value =
            serde_json::from_str(include_str!("../../../tests/fixtures/indexes/helpers.json"))
                .unwrap();
        assert_eq!(
            u64::from(IndexDefinitionCompareDifferences::ALL.bits()),
            helpers["compare_all"].as_u64().unwrap()
        );
        for case in helpers["schema_compare"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let read = |v: &Value| -> Option<IndexSchemaDefinitions> {
                serde_json::from_value(v.clone()).unwrap()
            };
            let mut a = simple("a", "from u in docs.Users select u");
            a.schema_definitions = read(&case["a"]);
            let mut b = simple("b", "from u in docs.Users select u");
            b.schema_definitions = read(&case["b"]);
            assert_eq!(
                u64::from(a.compare(&b).bits()),
                case["bits"].as_u64().unwrap(),
                "{name}"
            );
            assert_eq!(a == b, case["equals"].as_bool().unwrap(), "{name}");
            assert!(!a.requires_reindex(&b), "{name}");
        }
    }

    #[test]
    fn displays_the_name() {
        assert_eq!(simple("Users/ByName", "docs").to_string(), "Users/ByName");
    }
}
