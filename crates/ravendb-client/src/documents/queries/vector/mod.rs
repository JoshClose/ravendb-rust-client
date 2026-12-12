//! Port of `Raven.Client.Documents.Queries.Vector` (RavenDB 7.2): `VectorFieldFactory.cs`, the
//! fields and values of a vector search, and `VectorQuantizer.cs`.
//!
//! [`DocumentQuery::vector_search`](crate::documents::session::DocumentQuery::vector_search)
//! takes a field and the value to compare it with. C# builds both with factory lambdas
//! (`f => f.WithText("Name")`, `v => v.ByText("animal")`); here they are values, and the
//! field's type decides which values it accepts, as C#'s factory interfaces do:
//!
//! | C# field factory | Field | Values |
//! |---|---|---|
//! | `WithText(field)` | [`VectorTextField`] | [`VectorTextValue`]: text, texts or a document |
//! | `WithEmbedding(field[, stored])`, `WithBase64(field[, stored])` | [`VectorEmbeddingField`] | [`VectorEmbeddingValue`]: embeddings or Base64 |
//! | `WithField(field)` | [`VectorIndexField`] | [`VectorValue`]: either kind |
//!
//! ```
//! use ravendb_client::documents::indexes::vector::VectorEmbeddingType;
//! use ravendb_client::documents::queries::vector::{
//!     VectorEmbeddingField, VectorEmbeddingValue, VectorSearchOptions, VectorTextField,
//!     VectorTextValue,
//! };
//!
//! // vector.search(embedding.text_i8(Description), $p0)
//! let field = VectorTextField::new("Description").target_quantization(VectorEmbeddingType::Int8);
//! let value = VectorTextValue::text("italian food");
//!
//! // vector.search(Embedding, $p0, 0.75, null), with the floats sent as Base64
//! let field = VectorEmbeddingField::new("Embedding");
//! let value = VectorEmbeddingValue::embedding([0.1f32, -0.25, 3.5]);
//! let options = VectorSearchOptions::new().minimum_similarity(0.75);
//! ```
//!
//! Not ported: `ByEmbedding(RavenVector<T>)`, until `RavenVector` (the stored vector type)
//! is; and the `Expression` overloads of the field factory (pass the field's name). A
//! `Vec<f32>` (or array or slice) is sent as Base64 like C#'s `float[]`; C# sends other
//! `IEnumerable<float>`s as JSON arrays, which the server reads the same way.

pub mod vector_quantizer;

use crate::constants::vector_search::{AI_TASK_METHOD_NAME, configuration_to_method_name};
use crate::documents::RavenVector;
use crate::documents::indexes::vector::VectorEmbeddingType;
use crate::documents::queries::FieldPath;
use crate::documents::queries::parameters::ParameterValue;
use crate::exceptions::{Error, Result};
use crate::server_wide::support::base64_encode;

mod sealed {
    pub trait Sealed {}
}

/// A field that holds text (C#'s `IVectorEmbeddingTextField`, from `WithText`): the server
/// turns the field's text into embeddings, with its built-in model or with an embeddings
/// generation task ([`using_task`](Self::using_task)), and compares them with the queried
/// text's.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorTextField {
    field_name: String,
    destination: VectorEmbeddingType,
    task: Option<String>,
    error: Option<String>,
}

impl VectorTextField {
    /// Port of `WithText(fieldName)`. The name is written as given.
    pub fn new(field: impl Into<FieldPath>) -> Self {
        Self {
            field_name: field.into().into_string(),
            destination: VectorEmbeddingType::Single,
            task: None,
            error: None,
        }
    }

    /// Port of `TargetQuantization`: the form the embeddings are compared in (`Single` by
    /// default, or `Int8` / `Binary`).
    #[must_use]
    pub fn target_quantization(mut self, target: VectorEmbeddingType) -> Self {
        if self.destination == VectorEmbeddingType::Text {
            set_error(&mut self.error, CANNOT_QUANTIZE_TO_TEXT);
        }
        self.destination = target;
        self
    }

    /// Port of `UsingTask`: compares with the embeddings the embeddings generation task
    /// `identifier` made for the field.
    #[must_use]
    pub fn using_task(mut self, identifier: impl Into<String>) -> Self {
        self.task = Some(identifier.into());
        self
    }
}

/// A field that holds embeddings (C#'s `IVectorEmbeddingField`, from `WithEmbedding` and
/// `WithBase64`): numbers, or their Base64 form, stored as `Single` floats by default.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorEmbeddingField {
    field_name: String,
    source: VectorEmbeddingType,
    destination: VectorEmbeddingType,
    error: Option<String>,
}

impl VectorEmbeddingField {
    /// Port of `WithEmbedding(fieldName)`: embeddings of `Single` floats.
    pub fn new(field: impl Into<FieldPath>) -> Self {
        Self::quantized(field, VectorEmbeddingType::Single)
    }

    /// Port of `WithEmbedding(fieldName, storedEmbeddingQuantization)`: embeddings stored as
    /// `stored` (`Int8` or `Binary` for embeddings quantized already, with
    /// [`vector_quantizer`]).
    pub fn quantized(field: impl Into<FieldPath>, stored: VectorEmbeddingType) -> Self {
        Self {
            field_name: field.into().into_string(),
            destination: stored.clone(),
            source: stored,
            error: None,
        }
    }

    /// Port of `WithBase64(fieldName)`: the field holds its `Single` embeddings as Base64.
    pub fn base64(field: impl Into<FieldPath>) -> Self {
        Self::new(field)
    }

    /// Port of `WithBase64(fieldName, storedEmbeddingQuantization)`.
    pub fn base64_quantized(field: impl Into<FieldPath>, stored: VectorEmbeddingType) -> Self {
        Self::quantized(field, stored)
    }

    /// Port of `TargetQuantization`: quantizes `Single` embeddings to `Int8` or `Binary` for
    /// the comparison. Embeddings quantized already can't change form, and nothing quantizes
    /// to `Text`; either fails the query.
    #[must_use]
    pub fn target_quantization(mut self, target: VectorEmbeddingType) -> Self {
        self.destination = target;
        if matches!(
            self.source,
            VectorEmbeddingType::Int8 | VectorEmbeddingType::Binary
        ) && self.destination != self.source
        {
            set_error(
                &mut self.error,
                &format!(
                    "Cannot quantize already quantized embeddings. Source VectorEmbeddingType is {}; however the destination is {}.",
                    self.source, self.destination
                ),
            );
        }
        if self.destination == VectorEmbeddingType::Text {
            set_error(&mut self.error, CANNOT_QUANTIZE_TO_TEXT);
        }
        self
    }
}

/// A vector field of a static index (C#'s `IVectorField`, from `WithField`): the index
/// already made and quantized its embeddings, so any value goes.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorIndexField {
    field_name: String,
}

impl VectorIndexField {
    /// Port of `WithField(fieldName)`.
    pub fn new(field: impl Into<FieldPath>) -> Self {
        Self {
            field_name: field.into().into_string(),
        }
    }
}

const CANNOT_QUANTIZE_TO_TEXT: &str = "Cannot quantize the embedding to Text. This option is only available for SourceQuantizationType.";

fn set_error(error: &mut Option<String>, message: &str) {
    if error.is_none() {
        *error = Some(message.to_owned());
    }
}

/// A field [`vector_search`](crate::documents::session::DocumentQuery::vector_search) can
/// search, and the values it can be compared with.
pub trait VectorSearchField: sealed::Sealed {
    /// The values the field accepts.
    type Value: Into<VectorValue>;

    #[doc(hidden)]
    fn into_field(self) -> VectorFieldSpec;
}

/// The field of a vector search, as the query builder uses it (C#'s
/// `IVectorEmbeddingFieldFactoryAccessor`).
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub struct VectorFieldSpec {
    pub(crate) field_name: String,
    pub(crate) source: VectorEmbeddingType,
    pub(crate) destination: VectorEmbeddingType,
    pub(crate) task: Option<String>,
    pub(crate) error: Option<String>,
}

impl sealed::Sealed for VectorTextField {}
impl VectorSearchField for VectorTextField {
    type Value = VectorTextValue;

    fn into_field(self) -> VectorFieldSpec {
        VectorFieldSpec {
            field_name: self.field_name,
            source: VectorEmbeddingType::Text,
            destination: self.destination,
            task: self.task,
            error: self.error,
        }
    }
}

impl sealed::Sealed for VectorEmbeddingField {}
impl VectorSearchField for VectorEmbeddingField {
    type Value = VectorEmbeddingValue;

    fn into_field(self) -> VectorFieldSpec {
        VectorFieldSpec {
            field_name: self.field_name,
            source: self.source,
            destination: self.destination,
            task: None,
            error: self.error,
        }
    }
}

impl sealed::Sealed for VectorIndexField {}
impl VectorSearchField for VectorIndexField {
    type Value = VectorValue;

    fn into_field(self) -> VectorFieldSpec {
        VectorFieldSpec {
            field_name: self.field_name,
            source: VectorEmbeddingType::Single,
            destination: VectorEmbeddingType::Single,
            task: None,
            error: None,
        }
    }
}

/// What a [`VectorTextField`] is compared with (C#'s `IVectorEmbeddingTextFieldValueFactory`):
/// text or texts, which the server turns into embeddings, or the embeddings of a document.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorTextValue {
    kind: TextValue,
    task: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum TextValue {
    Text(String),
    Texts(Vec<String>),
    Document(String),
}

impl VectorTextValue {
    /// Port of `ByText(text)`.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            kind: TextValue::Text(text.into()),
            task: None,
        }
    }

    /// Port of `ByText(text, embeddingsGenerationTaskIdentifier)`: the text's embedding comes
    /// from the embeddings generation task `identifier` (`embedding.text($p, ai.task(…))`).
    /// It can't be combined with [`VectorTextField::using_task`].
    pub fn text_using_task(text: impl Into<String>, identifier: impl Into<String>) -> Self {
        Self {
            kind: TextValue::Text(text.into()),
            task: Some(identifier.into()),
        }
    }

    /// Port of `ByTexts(texts)`: matches documents close to any of them.
    pub fn texts<I, S>(texts: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            kind: TextValue::Texts(texts.into_iter().map(Into::into).collect()),
            task: None,
        }
    }

    /// Port of `ByTexts(texts, embeddingsGenerationTaskIdentifier)`.
    pub fn texts_using_task<I, S>(texts: I, identifier: impl Into<String>) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            task: Some(identifier.into()),
            ..Self::texts(texts)
        }
    }

    /// Port of `ForDocument(documentId)`: compares with the embedding the field has for the
    /// document (`embedding.forDoc($p)`), to find similar documents.
    pub fn for_document(document_id: impl Into<String>) -> Self {
        Self {
            kind: TextValue::Document(document_id.into()),
            task: None,
        }
    }
}

impl From<&str> for VectorTextValue {
    fn from(text: &str) -> Self {
        Self::text(text)
    }
}

impl From<String> for VectorTextValue {
    fn from(text: String) -> Self {
        Self::text(text)
    }
}

/// What a [`VectorEmbeddingField`] is compared with (C#'s
/// `IVectorEmbeddingFieldValueFactory`): one or more embeddings, as numbers or as Base64.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorEmbeddingValue(ParameterValue);

impl VectorEmbeddingValue {
    /// Port of `ByEmbedding(T[] embedding)`. `f32`, `u8` and `i8` embeddings are sent as
    /// Base64 (of the floats' little-endian bytes for `f32`), other numbers as a JSON array.
    pub fn embedding<T, I>(embedding: I) -> Self
    where
        T: EmbeddingComponent,
        I: IntoIterator<Item = T>,
    {
        let values: Vec<T> = embedding.into_iter().collect();
        Self(T::embedding(&values).0)
    }

    /// Port of `ByEmbeddings(T[][] embeddings)`: matches documents close to any of them. Sent
    /// as a JSON array of arrays (of Base64 strings for `u8`), as C# sends them.
    pub fn embeddings<T, E, I>(embeddings: I) -> Self
    where
        T: EmbeddingComponent,
        E: IntoIterator<Item = T>,
        I: IntoIterator<Item = E>,
    {
        Self(ParameterValue::Seq(
            embeddings
                .into_iter()
                .map(|embedding| {
                    let values: Vec<T> = embedding.into_iter().collect();
                    T::nested(&values).0
                })
                .collect(),
        ))
    }

    /// Port of `ByBase64(base64Embedding)`.
    pub fn base64(embedding: impl Into<String>) -> Self {
        Self(ParameterValue::String(embedding.into()))
    }

    /// Port of `ByBase64(IEnumerable<string> base64Embeddings)`.
    pub fn base64_many<I, S>(embeddings: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self(ParameterValue::Seq(
            embeddings
                .into_iter()
                .map(|embedding| ParameterValue::String(embedding.into()))
                .collect(),
        ))
    }
}

impl<T: EmbeddingComponent> From<RavenVector<T>> for VectorEmbeddingValue {
    /// Port of `ByEmbedding(RavenVector<T> embedding)`: sent as `{"@vector": [...]}`, as C#
    /// sends a `RavenVector`.
    fn from(vector: RavenVector<T>) -> Self {
        Self(ParameterValue::Vector(
            vector
                .embedding
                .into_iter()
                .map(|value| value.scalar().0)
                .collect(),
        ))
    }
}

impl From<Vec<f32>> for VectorEmbeddingValue {
    fn from(embedding: Vec<f32>) -> Self {
        Self::embedding(embedding)
    }
}

impl From<&[f32]> for VectorEmbeddingValue {
    fn from(embedding: &[f32]) -> Self {
        Self::embedding(embedding.iter().copied())
    }
}

/// What a [`VectorIndexField`] is compared with (C#'s `IVectorFieldValueFactory`): a
/// [`VectorTextValue`] or a [`VectorEmbeddingValue`].
#[derive(Debug, Clone, PartialEq)]
pub struct VectorValue(Value);

#[derive(Debug, Clone, PartialEq)]
enum Value {
    Text(VectorTextValue),
    Embedding(VectorEmbeddingValue),
}

impl From<VectorTextValue> for VectorValue {
    fn from(value: VectorTextValue) -> Self {
        Self(Value::Text(value))
    }
}

impl From<VectorEmbeddingValue> for VectorValue {
    fn from(value: VectorEmbeddingValue) -> Self {
        Self(Value::Embedding(value))
    }
}

impl From<&str> for VectorValue {
    fn from(text: &str) -> Self {
        VectorTextValue::text(text).into()
    }
}

impl From<String> for VectorValue {
    fn from(text: String) -> Self {
        VectorTextValue::text(text).into()
    }
}

/// The value of a vector search, as the query builder uses it (C#'s
/// `IVectorFieldValueFactoryAccessor`).
pub(crate) struct VectorValueSpec {
    pub(crate) parameter: ParameterValue,
    pub(crate) is_document_id: bool,
    pub(crate) task: Option<String>,
}

impl VectorValue {
    pub(crate) fn into_spec(self) -> Result<VectorValueSpec> {
        Ok(match self.0 {
            Value::Embedding(VectorEmbeddingValue(parameter)) => VectorValueSpec {
                parameter,
                is_document_id: false,
                task: None,
            },
            Value::Text(VectorTextValue { kind, task }) => match kind {
                TextValue::Text(text) => VectorValueSpec {
                    parameter: ParameterValue::String(text),
                    is_document_id: false,
                    task,
                },
                TextValue::Texts(texts) => VectorValueSpec {
                    parameter: ParameterValue::Seq(
                        texts.into_iter().map(ParameterValue::String).collect(),
                    ),
                    is_document_id: false,
                    task,
                },
                TextValue::Document(id) if id.is_empty() => {
                    return Err(Error::invalid_operation(
                        "Cannot use VectorSearch without text(s), document id or embedding(s).",
                    ));
                }
                TextValue::Document(id) => VectorValueSpec {
                    parameter: ParameterValue::String(id),
                    is_document_id: true,
                    task,
                },
            },
        })
    }
}

/// A number type an embedding can be made of (C#'s `unmanaged, INumber<T>` constraint):
/// `f32`, `f64`, `i8`, `u8`, `i32`, `u32`, `i64` or `u64`.
pub trait EmbeddingComponent: sealed::Sealed + Copy {
    #[doc(hidden)]
    fn embedding(values: &[Self]) -> EmbeddingParameter;
    #[doc(hidden)]
    fn nested(values: &[Self]) -> EmbeddingParameter;
    #[doc(hidden)]
    fn scalar(self) -> EmbeddingParameter;
}

/// An embedding as a query parameter.
#[doc(hidden)]
#[derive(Debug)]
pub struct EmbeddingParameter(pub(crate) ParameterValue);

impl sealed::Sealed for f32 {}
impl EmbeddingComponent for f32 {
    /// C#'s `float[]`: the floats' little-endian bytes in Base64.
    fn embedding(values: &[Self]) -> EmbeddingParameter {
        let bytes: Vec<u8> = values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        EmbeddingParameter(ParameterValue::String(base64_encode(&bytes)))
    }

    fn nested(values: &[Self]) -> EmbeddingParameter {
        EmbeddingParameter(ParameterValue::Seq(
            values
                .iter()
                .map(|value| ParameterValue::F32(*value))
                .collect(),
        ))
    }

    fn scalar(self) -> EmbeddingParameter {
        EmbeddingParameter(ParameterValue::F32(self))
    }
}

impl sealed::Sealed for u8 {}
impl EmbeddingComponent for u8 {
    /// C#'s `byte[]`: Base64.
    fn embedding(values: &[Self]) -> EmbeddingParameter {
        EmbeddingParameter(ParameterValue::String(base64_encode(values)))
    }

    /// A `byte[]` inside an array is serialized as Base64 too, and hashed as its bytes.
    fn nested(values: &[Self]) -> EmbeddingParameter {
        EmbeddingParameter(ParameterValue::Bytes(values.to_vec()))
    }

    fn scalar(self) -> EmbeddingParameter {
        EmbeddingParameter(ParameterValue::U8(self))
    }
}

impl sealed::Sealed for i8 {}
impl EmbeddingComponent for i8 {
    /// C#'s `sbyte[]`: the bytes in Base64.
    fn embedding(values: &[Self]) -> EmbeddingParameter {
        let bytes: Vec<u8> = values.iter().map(|value| value.to_le_bytes()[0]).collect();
        EmbeddingParameter(ParameterValue::String(base64_encode(&bytes)))
    }

    fn nested(values: &[Self]) -> EmbeddingParameter {
        EmbeddingParameter(ParameterValue::Seq(
            values
                .iter()
                .map(|value| ParameterValue::I8(*value))
                .collect(),
        ))
    }

    fn scalar(self) -> EmbeddingParameter {
        EmbeddingParameter(ParameterValue::I8(self))
    }
}

macro_rules! json_array_component {
    ($($type:ty => $variant:ident),* $(,)?) => {$(
        impl sealed::Sealed for $type {}
        impl EmbeddingComponent for $type {
            fn embedding(values: &[Self]) -> EmbeddingParameter {
                Self::nested(values)
            }

            fn nested(values: &[Self]) -> EmbeddingParameter {
                EmbeddingParameter(ParameterValue::Seq(
                    values.iter().map(|value| ParameterValue::$variant(*value)).collect(),
                ))
            }

            fn scalar(self) -> EmbeddingParameter {
                EmbeddingParameter(ParameterValue::$variant(self))
            }
        }
    )*};
}

json_array_component!(f64 => F64, i32 => I32, u32 => U32, i64 => I64, u64 => U64);

/// The optional arguments of C#'s `VectorSearch`: `minimumSimilarity`, `numberOfCandidates`
/// and `isExact`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct VectorSearchOptions {
    /// The lowest similarity a match may have (`null`: the server's default).
    pub minimum_similarity: Option<f32>,
    /// How many candidates the search considers (`null`: the server's default).
    pub number_of_candidates: Option<i32>,
    /// Exact search (`exact(vector.search(…))`) instead of the approximate index search.
    pub is_exact: bool,
}

impl VectorSearchOptions {
    /// The defaults: the server's similarity and candidates, approximate search.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`minimum_similarity`](Self::minimum_similarity).
    #[must_use]
    pub fn minimum_similarity(mut self, similarity: f32) -> Self {
        self.minimum_similarity = Some(similarity);
        self
    }

    /// Sets [`number_of_candidates`](Self::number_of_candidates).
    #[must_use]
    pub fn number_of_candidates(mut self, candidates: i32) -> Self {
        self.number_of_candidates = Some(candidates);
        self
    }

    /// Sets [`is_exact`](Self::is_exact).
    #[must_use]
    pub fn exact(mut self, is_exact: bool) -> Self {
        self.is_exact = is_exact;
        self
    }
}

/// The field part of `vector.search(…)`: the field, or the method that turns its values into
/// the compared form (`embedding.text_i8(Name)`, `embedding.text(Name,ai.task('…'))`).
pub(crate) fn field_expression(field: &VectorFieldSpec) -> Result<String> {
    if field.source == VectorEmbeddingType::Single
        && field.destination == VectorEmbeddingType::Single
    {
        return Ok(field.field_name.clone());
    }
    let method = configuration_to_method_name(&field.source, &field.destination)?;
    Ok(match (&field.source, &field.task) {
        (VectorEmbeddingType::Text, Some(task)) => format!(
            "{method}({},{AI_TASK_METHOD_NAME}('{task}'))",
            field.field_name
        ),
        _ => format!("{method}({})", field.field_name),
    })
}
