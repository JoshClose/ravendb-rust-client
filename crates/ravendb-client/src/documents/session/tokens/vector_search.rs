//! Port of `VectorSearchToken.cs` (RavenDB 7.2): `vector.search(…)`, a [`WhereToken`] with the
//! `Vector_Search` operator and these options.

use super::where_token::{WhereOperator, WhereOptions, WhereToken};
use crate::constants::vector_search::{
    AI_TASK_METHOD_NAME, EMBEDDING_FOR_DOCUMENT, EMBEDDING_TEXT,
};
use crate::documents::queries::hash_calculator::dotnet_decimal;
use crate::documents::queries::parameters::dotnet_single;
use crate::exceptions::{Error, Result};

/// The parts of `VectorSearchToken` a plain [`WhereToken`] doesn't have.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct VectorSearchOptionsToken {
    /// The field, or the method that converts it (`embedding.text_i8(Name)`).
    field_expression: String,
    similarity_threshold: Option<f32>,
    number_of_candidates: Option<i32>,
    is_document_id: bool,
    task_by_value: Option<String>,
}

/// Port of the `VectorSearchToken` constructor.
#[allow(clippy::too_many_arguments, reason = "the C# constructor's arguments")]
pub(crate) fn create(
    field_name: String,
    field_expression: String,
    parameter_name: String,
    similarity_threshold: Option<f32>,
    number_of_candidates: Option<i32>,
    is_exact: bool,
    is_document_id: bool,
    task_by_field: Option<&str>,
    task_by_value: Option<String>,
) -> Result<WhereToken> {
    if task_by_field.is_some() && task_by_value.is_some() {
        return Err(Error::invalid_operation(
            "Embeddings generation task identifier set in value factory cannot be used with field factory. It solely purpose to use already generated embeddings.",
        ));
    }
    let mut options = WhereOptions::exact(is_exact);
    options.vector = Some(Box::new(VectorSearchOptionsToken {
        field_expression,
        similarity_threshold,
        number_of_candidates,
        is_document_id,
        task_by_value,
    }));
    Ok(WhereToken::create(
        WhereOperator::VectorSearch,
        field_name,
        Some(parameter_name),
        Some(options),
    ))
}

/// Port of `VectorSearchToken.WriteTo`.
pub(crate) fn write_to(token: &WhereToken, vector: &VectorSearchOptionsToken, writer: &mut String) {
    let options = &token.options;
    let parameter = token.parameter_name.as_deref().unwrap_or_default();
    if options.boost.is_some() {
        writer.push_str("boost(");
    }
    if options.exact {
        writer.push_str("exact(");
    }
    writer.push_str("vector.search(");
    writer.push_str(&vector.field_expression);
    writer.push_str(", ");
    if vector.is_document_id {
        writer.push_str(&format!("{EMBEDDING_FOR_DOCUMENT}(${parameter})"));
    } else if let Some(task) = &vector.task_by_value {
        // embedding.text($p, ai.task('task'))
        writer.push_str(&format!(
            "{EMBEDDING_TEXT}(${parameter}, {AI_TASK_METHOD_NAME}('{task}'))"
        ));
    } else {
        writer.push('$');
        writer.push_str(parameter);
    }
    if vector.similarity_threshold.is_some() || vector.number_of_candidates.is_some() {
        writer.push_str(", ");
        writer.push_str(
            &vector
                .similarity_threshold
                .map_or_else(|| "null".to_owned(), dotnet_single),
        );
        writer.push_str(", ");
        writer.push_str(
            &vector
                .number_of_candidates
                .map_or_else(|| "null".to_owned(), |candidates| candidates.to_string()),
        );
    }
    writer.push(')');
    if options.exact {
        writer.push(')');
    }
    if let Some(boost) = options.boost {
        writer.push_str(", ");
        writer.push_str(&dotnet_decimal(boost));
        writer.push(')');
    }
}
