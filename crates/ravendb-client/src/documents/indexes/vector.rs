//! Port of `Raven.Client.Documents.Indexes.Vector` (7.2): `VectorEmbeddingType.cs`,
//! `VectorOptions.cs`, `AutoVectorOptions.cs` and `VectorOptionsFactory.cs`, the options of
//! vector fields in index definitions.
//!
//! A static index makes a vector field with `CreateVector(...)` in its map (or
//! `LoadVector(...)` for embeddings an embeddings-generation task produced), and describes it
//! with [`VectorOptions`] in the field's [`IndexFieldOptions`](super::IndexFieldOptions):
//!
//! ```
//! use ravendb_client::documents::indexes::IndexDefinitionBuilder;
//! use ravendb_client::documents::indexes::vector::{VectorEmbeddingType, VectorOptionsFactory};
//!
//! let definition = IndexDefinitionBuilder::new("Products/ByEmbedding")
//!     .map("from p in docs.Products select new { Embedding = CreateVector(p.Embedding) }")
//!     .vector(
//!         "Embedding",
//!         VectorOptionsFactory::new()
//!             .source_embedding(VectorEmbeddingType::Single)
//!             .destination_embedding(VectorEmbeddingType::Int8)?
//!             .dimensions(Some(384)),
//!     )
//!     .build()?;
//! let vector = definition.fields["Embedding"].vector.as_ref().unwrap();
//! assert_eq!(vector.destination_embedding_type, VectorEmbeddingType::Int8);
//! # Ok::<(), ravendb_client::Error>(())
//! ```
//!
//! Not ported: the internal `VectorOptions.Default` and `DefaultText` instances and
//! `VectorOptionsFactory.Default`, which the client never uses.

use crate::exceptions::{Error, Result};
use crate::util::macros::server_enum;
use serde::{Deserialize, Deserializer, Serialize};

server_enum! {
    /// Port of `VectorEmbeddingType`: how the values of an embedding are stored.
    pub enum VectorEmbeddingType {
        /// `Single`: 32-bit floating-point numbers.
        Single,
        /// `Int8`: 8-bit signed integers (quantized).
        Int8,
        /// `Binary`: one bit per dimension (quantized).
        Binary,
        /// `Text`: text the server turns into embeddings with an embeddings-generation task.
        Text,
    }
}

/// Port of `VectorOptions`: how a vector field of a static index is indexed.
///
/// The default is C#'s `new VectorOptions()`: `Single` embeddings stored as `Single`, with the
/// dimensions taken from the first indexed value and the server's graph settings.
///
/// The numbers are also read from strings: a 7.2 server writes `NumberOfEdges` and
/// `NumberOfCandidatesForIndexing` as strings in the index definitions it returns, which C#'s
/// deserializer converts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct VectorOptions {
    /// Port of `Dimensions`: the size of the embeddings. When `None`, the size of the first
    /// indexed embedding fixes it.
    #[serde(default, deserialize_with = "int_or_string")]
    pub dimensions: Option<i32>,
    /// Port of `SourceEmbeddingType`: what the indexed values are.
    #[serde(default)]
    pub source_embedding_type: VectorEmbeddingType,
    /// Port of `DestinationEmbeddingType`: how they are stored (their quantization).
    #[serde(default)]
    pub destination_embedding_type: VectorEmbeddingType,
    /// Port of `NumberOfCandidatesForIndexing`: the candidates considered when the graph is
    /// built.
    #[serde(default, deserialize_with = "int_or_string")]
    pub number_of_candidates_for_indexing: Option<i32>,
    /// Port of `NumberOfEdges`: the edges of each node of the graph.
    #[serde(default, deserialize_with = "int_or_string")]
    pub number_of_edges: Option<i32>,
}

impl VectorOptions {
    /// Port of `VectorOptions()`: the defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`dimensions`](Self::dimensions).
    pub fn dimensions(mut self, dimensions: Option<i32>) -> Self {
        self.dimensions = dimensions;
        self
    }

    /// Sets [`source_embedding_type`](Self::source_embedding_type).
    pub fn source_embedding_type(mut self, embedding_type: VectorEmbeddingType) -> Self {
        self.source_embedding_type = embedding_type;
        self
    }

    /// Sets [`destination_embedding_type`](Self::destination_embedding_type).
    pub fn destination_embedding_type(mut self, embedding_type: VectorEmbeddingType) -> Self {
        self.destination_embedding_type = embedding_type;
        self
    }

    /// Sets [`number_of_candidates_for_indexing`](Self::number_of_candidates_for_indexing).
    pub fn number_of_candidates_for_indexing(mut self, candidates: Option<i32>) -> Self {
        self.number_of_candidates_for_indexing = candidates;
        self
    }

    /// Sets [`number_of_edges`](Self::number_of_edges).
    pub fn number_of_edges(mut self, edges: Option<i32>) -> Self {
        self.number_of_edges = edges;
        self
    }

    /// Port of the internal `Validate`: the checks C# runs when an index definition builder
    /// creates the definition, in C#'s order, with its messages.
    pub(crate) fn validate(&self) -> Result<()> {
        use VectorEmbeddingType::{Binary, Int8, Text};
        let fail = |message: &str| Err(Error::invalid_operation(message));
        if self.destination_embedding_type == Text {
            return fail("Destination embedding type cannot be Text.");
        }
        if self.dimensions.is_some_and(|d| d <= 0) {
            return fail("Number of vector dimensions has to be positive.");
        }
        if self.source_embedding_type == Text && self.dimensions.is_some() {
            return fail("Dimensions are set internally by the embedder.");
        }
        if (self.source_embedding_type == Int8 && self.destination_embedding_type != Int8)
            || (self.source_embedding_type == Binary && self.destination_embedding_type != Binary)
        {
            return fail("Quantization cannot be performed on already quantized vector.");
        }
        if self.number_of_edges.is_some_and(|e| e <= 0) {
            return fail("Number of edges has to be positive.");
        }
        if self
            .number_of_candidates_for_indexing
            .is_some_and(|c| c <= 0)
        {
            return fail("Number of candidate nodes has to be positive.");
        }
        Ok(())
    }
}

/// An `int?` written as a number or, as the server does for some vector options, a string.
fn int_or_string<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<i32>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum IntOrString {
        Int(i32),
        String(String),
    }
    match Option::<IntOrString>::deserialize(deserializer)? {
        None => Ok(None),
        Some(IntOrString::Int(value)) => Ok(Some(value)),
        Some(IntOrString::String(value)) => value
            .trim()
            .parse()
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

/// Port of `AutoVectorOptions`: the vector options of an auto index field, which the server
/// creates for a dynamic vector search. Found in
/// [`AutoIndexFieldOptions::vector`](super::AutoIndexFieldOptions::vector).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AutoVectorOptions {
    /// Port of `SourceFieldName`: the document field the embeddings come from.
    #[serde(default)]
    pub source_field_name: Option<String>,
    /// Port of `EmbeddingsGenerationTaskIdentifier`: the task that turns text into
    /// embeddings.
    #[serde(default)]
    pub embeddings_generation_task_identifier: Option<String>,
    /// The options inherited from `VectorOptions`.
    #[serde(flatten)]
    pub options: VectorOptions,
}

impl AutoVectorOptions {
    /// Port of `AutoVectorOptions()`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of the internal `Validate`: [`VectorOptions`]' checks, then a source field and a
    /// task are required.
    #[cfg_attr(not(test), allow(dead_code))] // C# calls it only from server-side code.
    pub(crate) fn validate(&self) -> Result<()> {
        self.options.validate()?;
        if self.source_field_name.is_none() {
            return Err(Error::invalid_operation(
                "Source field name cannot be null.",
            ));
        }
        if self.embeddings_generation_task_identifier.is_none() {
            return Err(Error::invalid_operation(
                "EmbeddingsGenerationTaskIdentifier cannot be null.",
            ));
        }
        Ok(())
    }
}

/// Port of `VectorOptionsFactory`: builds [`VectorOptions`] step by step, as C#'s
/// `Vector(field, f => f.SourceEmbedding(...)...)` does. It converts into [`VectorOptions`],
/// so it can be passed to
/// [`IndexDefinitionBuilder::vector`](super::IndexDefinitionBuilder::vector) directly.
///
/// ```
/// use ravendb_client::documents::indexes::vector::{
///     VectorEmbeddingType, VectorOptions, VectorOptionsFactory,
/// };
///
/// // Quantized sources keep their quantization.
/// let options: VectorOptions = VectorOptionsFactory::new()
///     .source_embedding(VectorEmbeddingType::Int8)
///     .into();
/// assert_eq!(options.destination_embedding_type, VectorEmbeddingType::Int8);
/// assert!(
///     VectorOptionsFactory::new()
///         .source_embedding(VectorEmbeddingType::Binary)
///         .destination_embedding(VectorEmbeddingType::Single)
///         .is_err()
/// );
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[must_use]
pub struct VectorOptionsFactory {
    options: VectorOptions,
}

impl VectorOptionsFactory {
    /// A factory starting from the default [`VectorOptions`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `SourceEmbedding`: sets the source type, and resets the destination type to
    /// the source's for quantized sources (`Int8`, `Binary`) and to `Single` otherwise.
    pub fn source_embedding(mut self, source_type: VectorEmbeddingType) -> Self {
        self.options.destination_embedding_type = match source_type {
            VectorEmbeddingType::Int8 => VectorEmbeddingType::Int8,
            VectorEmbeddingType::Binary => VectorEmbeddingType::Binary,
            _ => VectorEmbeddingType::default(),
        };
        self.options.source_embedding_type = source_type;
        self
    }

    /// Port of `DestinationEmbedding`: sets the destination type. Fails for a quantized
    /// source (`Int8`, `Binary`) unless `destination_type` is the source's type.
    pub fn destination_embedding(mut self, destination_type: VectorEmbeddingType) -> Result<Self> {
        let source = &self.options.source_embedding_type;
        if matches!(
            source,
            VectorEmbeddingType::Int8 | VectorEmbeddingType::Binary
        ) && *source != destination_type
        {
            return Err(Error::invalid_operation(
                "Cannot change the quantization of the already quantizied vector.",
            ));
        }
        self.options.destination_embedding_type = destination_type;
        Ok(self)
    }

    /// Port of `Dimensions`.
    pub fn dimensions(mut self, dimensions: Option<i32>) -> Self {
        self.options.dimensions = dimensions;
        self
    }

    /// Port of `NumberOfCandidates`: sets
    /// [`number_of_candidates_for_indexing`](VectorOptions::number_of_candidates_for_indexing).
    pub fn number_of_candidates(mut self, number_of_candidates: i32) -> Self {
        self.options.number_of_candidates_for_indexing = Some(number_of_candidates);
        self
    }

    /// Port of `NumberOfEdges`.
    pub fn number_of_edges(mut self, number_of_edges: i32) -> Self {
        self.options.number_of_edges = Some(number_of_edges);
        self
    }

    /// The options built so far.
    pub fn options(&self) -> &VectorOptions {
        &self.options
    }
}

impl From<VectorOptionsFactory> for VectorOptions {
    fn from(factory: VectorOptionsFactory) -> Self {
        factory.options
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn helpers() -> Value {
        serde_json::from_str(include_str!("../../../tests/fixtures/indexes/helpers.json")).unwrap()
    }

    #[test]
    fn validates_like_csharp() {
        for case in helpers()["vector_validation"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let json = &case["options"];
            let result = if case["auto"].as_bool().unwrap() {
                let options: AutoVectorOptions = serde_json::from_value(json.clone()).unwrap();
                assert_eq!(&serde_json::to_value(&options).unwrap(), json, "{name}");
                options.validate()
            } else {
                let options: VectorOptions = serde_json::from_value(json.clone()).unwrap();
                assert_eq!(&serde_json::to_value(&options).unwrap(), json, "{name}");
                options.validate()
            };
            match (result, case["error"].as_str()) {
                (Ok(()), None) => {}
                (Err(Error::InvalidOperation { message }), Some(expected)) => {
                    assert_eq!(message, expected, "{name}")
                }
                (result, expected) => panic!("{name}: {result:?}, expected {expected:?}"),
            }
        }
    }

    #[test]
    fn the_factory_builds_what_csharp_builds() {
        use VectorEmbeddingType::*;
        let cases = helpers();
        let expected = |name: &str| -> (Value, Option<String>) {
            let case = cases["vector_factory"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["name"] == name)
                .unwrap_or_else(|| panic!("no factory case {name}"));
            (
                case["options"].clone(),
                case["error"].as_str().map(str::to_owned),
            )
        };
        let f = VectorOptionsFactory::new;
        let built: [(&str, Result<VectorOptionsFactory>); 12] = [
            ("default", Ok(f())),
            ("int8", Ok(f().source_embedding(Int8))),
            ("binary", Ok(f().source_embedding(Binary))),
            ("text", Ok(f().source_embedding(Text))),
            (
                "text_int8",
                f().source_embedding(Text).destination_embedding(Int8),
            ),
            (
                "single_binary",
                f().source_embedding(Single).destination_embedding(Binary),
            ),
            (
                "int8_to_single",
                f().source_embedding(Int8).destination_embedding(Single),
            ),
            (
                "binary_to_int8",
                f().source_embedding(Binary).destination_embedding(Int8),
            ),
            (
                "int8_to_int8",
                f().source_embedding(Int8).destination_embedding(Int8),
            ),
            (
                "destination_then_source",
                f().destination_embedding(Binary)
                    .map(|f| f.source_embedding(Text)),
            ),
            (
                "all",
                f().source_embedding(Single)
                    .destination_embedding(Int8)
                    .map(|f| {
                        f.dimensions(Some(256))
                            .number_of_candidates(32)
                            .number_of_edges(16)
                    }),
            ),
            (
                "dimensions_reset",
                Ok(f().dimensions(Some(3)).dimensions(None)),
            ),
        ];
        for (name, result) in built {
            let (options, error) = expected(name);
            match (result, error) {
                (Ok(factory), None) => assert_eq!(
                    serde_json::to_value(VectorOptions::from(factory)).unwrap(),
                    options,
                    "{name}"
                ),
                (Err(Error::InvalidOperation { message }), Some(error)) => {
                    assert_eq!(message, error, "{name}")
                }
                (result, error) => panic!("{name}: {result:?}, expected {error:?}"),
            }
        }
    }

    // Port of the Node.js client's test/Documents/Queries/VectorSearchOptionsTest.ts (MIT),
    // with C#'s property names (Node reads `NumberOfCandidates`; C# writes
    // `NumberOfCandidatesForIndexing`).
    #[test]
    fn reads_options_from_json() {
        let options: VectorOptions = serde_json::from_str(
            r#"{"SourceEmbeddingType":"Single","DestinationEmbeddingType":"Int8","Dimensions":128,"NumberOfEdges":16,"NumberOfCandidatesForIndexing":200}"#,
        )
        .unwrap();
        assert_eq!(options.source_embedding_type, VectorEmbeddingType::Single);
        assert_eq!(
            options.destination_embedding_type,
            VectorEmbeddingType::Int8
        );
        assert_eq!(options.dimensions, Some(128));
        assert_eq!(options.number_of_edges, Some(16));
        assert_eq!(options.number_of_candidates_for_indexing, Some(200));

        let mut options = VectorOptions::new();
        options.dimensions = Some(256);
        assert_eq!(options.dimensions, Some(256));

        let auto: AutoVectorOptions = serde_json::from_str(
            r#"{"SourceEmbeddingType":"Single","DestinationEmbeddingType":"Single","Dimensions":64,"NumberOfEdges":8,"NumberOfCandidatesForIndexing":100,"SourceFieldName":"embedding"}"#,
        )
        .unwrap();
        assert_eq!(auto.options.dimensions, Some(64));
        assert_eq!(auto.options.number_of_edges, Some(8));
        assert_eq!(auto.options.number_of_candidates_for_indexing, Some(100));
        assert_eq!(auto.source_field_name.as_deref(), Some("embedding"));
        assert_eq!(auto.embeddings_generation_task_identifier, None);

        // The server writes some numbers as strings.
        let options: VectorOptions = serde_json::from_str(
            r#"{"Dimensions":3,"NumberOfEdges":"10","NumberOfCandidatesForIndexing":"20"}"#,
        )
        .unwrap();
        assert_eq!(options.number_of_edges, Some(10));
        assert_eq!(options.number_of_candidates_for_indexing, Some(20));
        assert!(serde_json::from_str::<VectorOptions>(r#"{"NumberOfEdges":"x"}"#).is_err());

        // A type a newer server knows survives a round trip.
        let unknown: VectorOptions =
            serde_json::from_str(r#"{"SourceEmbeddingType":"Float16"}"#).unwrap();
        assert_eq!(
            unknown.source_embedding_type,
            VectorEmbeddingType::Unknown("Float16".into())
        );
    }

    #[test]
    fn compares_like_csharp() {
        let a = VectorOptions::new().dimensions(Some(3));
        assert_eq!(a, VectorOptions::new().dimensions(Some(3)));
        assert_ne!(a, VectorOptions::new());
        assert_ne!(
            VectorOptions::new(),
            VectorOptions::new().number_of_edges(Some(3))
        );
        assert_ne!(
            VectorOptions::new(),
            VectorOptions::new().destination_embedding_type(VectorEmbeddingType::Int8)
        );
    }
}
