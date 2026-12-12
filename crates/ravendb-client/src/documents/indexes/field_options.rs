//! Port of `Raven.Client/Documents/Indexes/IndexFieldOptions.cs`, `FieldStorage.cs`,
//! `FieldIndexing.cs` (with `AutoFieldIndexing`) and `FieldTermVector.cs`.

use super::spatial::SpatialOptions;
use super::vector::VectorOptions;
use crate::util::macros::server_enum;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

server_enum! {
    /// Port of `FieldStorage`: whether a field's original value is stored in the index.
    pub enum FieldStorage {
        /// `Yes`: the value is stored and can be projected from the index.
        Yes,
        /// `No`.
        No,
    }
}

server_enum! {
    /// Port of `FieldIndexing`: how a field is indexed.
    pub enum FieldIndexing {
        /// `No`: the field isn't indexed (it can still be stored).
        No,
        /// `Search`: the value is analyzed into terms, for full-text search.
        Search,
        /// `Exact`: the whole value is one term, compared case-sensitively.
        Exact,
        /// `Default`: the value is lowercased and indexed as one term.
        Default,
    }
}

server_enum! {
    /// Port of `FieldTermVector`: whether term vectors are stored for a field.
    pub enum FieldTermVector {
        /// `No`.
        No,
        /// `Yes`: terms only.
        Yes,
        /// `WithPositions`: terms and their positions.
        WithPositions,
        /// `WithOffsets`: terms and their character offsets.
        WithOffsets,
        /// `WithPositionsAndOffsets`: terms, positions and offsets.
        WithPositionsAndOffsets,
    }
}

/// Port of `AutoFieldIndexing`, a C# `[Flags]` enum: how an auto index indexes a field.
///
/// Written as .NET writes flags: the names of the set flags, lowest first, joined with
/// `", "` (`"Search, Exact"`), and `"No"` when none is set. Names this client version
/// doesn't know are kept and written back.
///
/// ```
/// use ravendb_client::documents::indexes::AutoFieldIndexing;
///
/// let indexing = AutoFieldIndexing::SEARCH | AutoFieldIndexing::HIGHLIGHTING;
/// assert!(indexing.contains(AutoFieldIndexing::SEARCH));
/// assert_eq!(indexing.to_string(), "Search, Highlighting");
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct AutoFieldIndexing {
    bits: u32,
    unknown: Vec<String>,
}

impl AutoFieldIndexing {
    /// `No`.
    pub const NO: Self = Self::from_bits(0);
    /// `Search`.
    pub const SEARCH: Self = Self::from_bits(1 << 1);
    /// `Exact`.
    pub const EXACT: Self = Self::from_bits(1 << 2);
    /// `Highlighting`.
    pub const HIGHLIGHTING: Self = Self::from_bits(1 << 3);
    /// `Default`.
    pub const DEFAULT: Self = Self::from_bits(1 << 4);

    const NAMES: [(u32, &'static str); 4] = [
        (1 << 1, "Search"),
        (1 << 2, "Exact"),
        (1 << 3, "Highlighting"),
        (1 << 4, "Default"),
    ];

    const fn from_bits(bits: u32) -> Self {
        Self {
            bits,
            unknown: Vec::new(),
        }
    }

    /// The C# numeric value of the known flags.
    pub fn bits(&self) -> u32 {
        self.bits
    }

    /// Whether every flag of `other` is set.
    pub fn contains(&self, other: Self) -> bool {
        self.bits & other.bits == other.bits
            && other.unknown.iter().all(|name| self.unknown.contains(name))
    }

    /// Port of `Enum.Parse` for this flags enum: `"Search, Exact"`, `"No"`, …
    pub fn parse(value: &str) -> Self {
        let mut result = Self::NO;
        for name in value.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            match Self::NAMES.iter().find(|(_, known)| *known == name) {
                Some((bit, _)) => result.bits |= bit,
                None if name == "No" => {}
                None => result.unknown.push(name.to_owned()),
            }
        }
        result
    }
}

impl std::ops::BitOr for AutoFieldIndexing {
    type Output = Self;

    fn bitor(mut self, rhs: Self) -> Self {
        self.bits |= rhs.bits;
        for name in rhs.unknown {
            if !self.unknown.contains(&name) {
                self.unknown.push(name);
            }
        }
        self
    }
}

impl fmt::Display for AutoFieldIndexing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = Self::NAMES
            .iter()
            .filter(|(bit, _)| self.bits & bit != 0)
            .map(|(_, name)| *name)
            .chain(self.unknown.iter().map(String::as_str))
            .collect();
        if names.is_empty() {
            f.write_str("No")
        } else {
            f.write_str(&names.join(", "))
        }
    }
}

impl Serialize for AutoFieldIndexing {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for AutoFieldIndexing {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::parse(&String::deserialize(deserializer)?))
    }
}

/// Port of `IndexFieldOptions`: how one field of a static index is stored and indexed.
///
/// Unset options (`None`) take the server's defaults. The setters chain:
///
/// ```
/// use ravendb_client::documents::indexes::{FieldIndexing, FieldStorage, IndexFieldOptions};
///
/// let options = IndexFieldOptions::new()
///     .indexing(FieldIndexing::Search)
///     .storage(FieldStorage::Yes)
///     .analyzer("StandardAnalyzer");
/// assert_eq!(options.analyzer.as_deref(), Some("StandardAnalyzer"));
/// ```
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexFieldOptions {
    /// Port of `Storage`.
    #[serde(default)]
    pub storage: Option<FieldStorage>,
    /// Port of `Indexing`.
    #[serde(default)]
    pub indexing: Option<FieldIndexing>,
    /// Port of `TermVector`.
    #[serde(default)]
    pub term_vector: Option<FieldTermVector>,
    /// Port of `Spatial`: makes the field a spatial field.
    #[serde(default)]
    pub spatial: Option<SpatialOptions>,
    /// Port of `Vector` (7.2): makes the field a vector field.
    #[serde(default)]
    pub vector: Option<VectorOptions>,
    /// Port of `Analyzer`: the analyzer for `Search` fields (`StandardAnalyzer`, a custom
    /// analyzer's name, …).
    #[serde(default)]
    pub analyzer: Option<String>,
    /// Port of `Suggestions`: whether the field supports suggestion queries.
    #[serde(default)]
    pub suggestions: Option<bool>,
}

impl IndexFieldOptions {
    /// Options with nothing set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`storage`](Self::storage).
    pub fn storage(mut self, storage: FieldStorage) -> Self {
        self.storage = Some(storage);
        self
    }

    /// Sets [`indexing`](Self::indexing).
    pub fn indexing(mut self, indexing: FieldIndexing) -> Self {
        self.indexing = Some(indexing);
        self
    }

    /// Sets [`term_vector`](Self::term_vector).
    pub fn term_vector(mut self, term_vector: FieldTermVector) -> Self {
        self.term_vector = Some(term_vector);
        self
    }

    /// Sets [`spatial`](Self::spatial).
    pub fn spatial(mut self, spatial: SpatialOptions) -> Self {
        self.spatial = Some(spatial);
        self
    }

    /// Sets [`vector`](Self::vector).
    pub fn vector(mut self, vector: impl Into<VectorOptions>) -> Self {
        self.vector = Some(vector.into());
        self
    }

    /// Sets [`analyzer`](Self::analyzer).
    pub fn analyzer(mut self, analyzer: impl Into<String>) -> Self {
        self.analyzer = Some(analyzer.into());
        self
    }

    /// Sets [`suggestions`](Self::suggestions).
    pub fn suggestions(mut self, suggestions: bool) -> Self {
        self.suggestions = Some(suggestions);
        self
    }
}

/// C#'s `Equals`: analyzers compare case-insensitively.
impl PartialEq for IndexFieldOptions {
    fn eq(&self, other: &Self) -> bool {
        self.storage == other.storage
            && self.indexing == other.indexing
            && self.term_vector == other.term_vector
            && self.spatial == other.spatial
            && match (&self.analyzer, &other.analyzer) {
                (Some(a), Some(b)) => eq_ignore_case(a, b),
                (None, None) => true,
                _ => false,
            }
            && self.suggestions == other.suggestions
            && self.vector == other.vector
    }
}

/// C#'s `StringComparison.OrdinalIgnoreCase`.
pub(crate) fn eq_ignore_case(a: &str, b: &str) -> bool {
    a == b || a.to_uppercase() == b.to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_field_indexing_reads_and_writes_flags_like_dotnet() {
        let value: AutoFieldIndexing =
            serde_json::from_str(r#""Search, Exact, Highlighting""#).unwrap();
        assert!(value.contains(AutoFieldIndexing::SEARCH | AutoFieldIndexing::EXACT));
        assert!(!value.contains(AutoFieldIndexing::DEFAULT));
        assert_eq!(value.bits(), 14);
        assert_eq!(
            serde_json::to_string(&value).unwrap(),
            r#""Search, Exact, Highlighting""#
        );
        assert_eq!(AutoFieldIndexing::NO.to_string(), "No");
        assert_eq!(AutoFieldIndexing::parse("No"), AutoFieldIndexing::NO);
        let unknown = AutoFieldIndexing::parse("Default, Fuzzy");
        assert_eq!(unknown.to_string(), "Default, Fuzzy");
        assert!(unknown.contains(AutoFieldIndexing::DEFAULT));
    }

    #[test]
    fn field_options_compare_analyzers_case_insensitively() {
        let a = IndexFieldOptions::new().analyzer("StandardAnalyzer");
        let b = IndexFieldOptions::new().analyzer("standardanalyzer");
        assert_eq!(a, b);
        assert_ne!(a, IndexFieldOptions::new());
        assert_ne!(a, b.clone().storage(FieldStorage::Yes));
        assert_ne!(a, b.vector(VectorOptions::new()));
    }

    #[test]
    fn vector_options_compare_like_csharp() {
        // helpers.json "vector_compare": C#'s IndexFieldOptions.Equals over Vector.
        let helpers: serde_json::Value =
            serde_json::from_str(include_str!("../../../tests/fixtures/indexes/helpers.json"))
                .unwrap();
        let with = |v: Option<VectorOptions>| IndexFieldOptions {
            vector: v,
            ..IndexFieldOptions::new()
        };
        let options = |dimensions, edges, candidates| {
            Some(
                VectorOptions::new()
                    .dimensions(dimensions)
                    .number_of_edges(edges)
                    .number_of_candidates_for_indexing(candidates),
            )
        };
        let cases =
            [
                ("both_null", None, None),
                ("null_and_default", None, Some(VectorOptions::new())),
                (
                    "same",
                    options(Some(3), None, None),
                    options(Some(3), None, None),
                ),
                (
                    "other_dimensions",
                    options(Some(3), None, None),
                    options(Some(4), None, None),
                ),
                (
                    "other_edges",
                    options(None, Some(3), None),
                    options(None, None, None),
                ),
                (
                    "other_candidates",
                    options(None, None, Some(3)),
                    options(None, None, None),
                ),
                (
                    "other_destination",
                    Some(VectorOptions::new()),
                    Some(VectorOptions::new().destination_embedding_type(
                        super::super::vector::VectorEmbeddingType::Int8,
                    )),
                ),
            ];
        for (name, a, b) in cases {
            let expected = helpers["vector_compare"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["name"] == name)
                .unwrap()["field_options_equal"]
                .as_bool()
                .unwrap();
            assert_eq!(with(a) == with(b), expected, "{name}");
        }
    }
}
