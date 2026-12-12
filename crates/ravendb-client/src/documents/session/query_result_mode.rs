//! What a query returns: tracked entities ([`Tracked`]) or plain values ([`Projected`]).
//!
//! C# decides by the result type: `Query<User>()` tracks `User` entities, and a projection
//! (`SelectFields<NameOnly>()`) returns untracked objects. Rust keeps the decision in the
//! query's type, so a tracked query returns [`Doc<T>`] handles shared with loads (ADR-0001)
//! and a projection returns `T` itself.

use crate::constants::documents::metadata;
use crate::documents::session::document::Document;
use crate::documents::session::entity_to_json::deserialize_entity;
use crate::documents::session::operations::query_operation::{
    deserialize_projection, is_projection, result_metadata,
};
use crate::documents::session::tokens::FieldsToFetchToken;
use crate::documents::session::{AdvancedSessionOperations, Doc};
use crate::exceptions::Result;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// The query returns [`Doc<T>`] handles: documents are tracked by the session (unless
/// tracking is off) and share the identity map with loads. Projected results are
/// deserialized into detached handles.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tracked;

/// The query returns plain `T` values, deserialized from each result and not tracked: the
/// mode of projections ([`select_fields`](super::DocumentQuery::select_fields)) and of
/// [`as_projection`](super::DocumentQuery::as_projection).
#[derive(Debug, Clone, Copy, Default)]
pub struct Projected;

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::Tracked {}
    impl Sealed for super::Projected {}
}

/// What converts a query result into an item; see [`Tracked`] and [`Projected`].
pub trait QueryResultMode<T>: sealed::Sealed + Send + Sync + 'static {
    /// The item a query in this mode returns.
    type Item: Send;

    /// Converts one query result.
    #[doc(hidden)]
    fn convert(context: &mut ConvertContext<'_, '_>, document: Value) -> Result<Self::Item>;
}

/// What converting a query result needs: the session and the projection.
#[doc(hidden)]
pub struct ConvertContext<'a, 'b> {
    pub(crate) session: &'a mut AdvancedSessionOperations,
    pub(crate) fields_to_fetch: Option<&'b FieldsToFetchToken>,
    pub(crate) no_tracking: bool,
    pub(crate) is_project_into: bool,
}

impl std::fmt::Debug for ConvertContext<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConvertContext").finish_non_exhaustive()
    }
}

fn result_id(document: &Value) -> Result<Option<String>> {
    Ok(result_metadata(document)?
        .get(metadata::ID)
        .and_then(Value::as_str)
        .map(str::to_owned))
}

impl<T: Document> QueryResultMode<T> for Tracked {
    type Item = Doc<T>;

    /// Port of `QueryOperation.Deserialize<T>` for entity types.
    fn convert(context: &mut ConvertContext<'_, '_>, document: Value) -> Result<Doc<T>> {
        let id = result_id(&document)?;
        let projection = is_projection(result_metadata(&document)?);
        if !projection {
            return match id {
                Some(_) => context
                    .session
                    .track_entity::<T>(document, context.no_tracking),
                None => Ok(Doc::new(deserialize_entity::<T>(&document, "")?, None)),
            };
        }
        let entity: T = deserialize_projection(
            context.fields_to_fetch,
            context.is_project_into,
            id.as_deref(),
            document,
        )?;
        Ok(Doc::new(entity, id))
    }
}

impl<T: DeserializeOwned + Send + 'static> QueryResultMode<T> for Projected {
    type Item = T;

    /// Port of `QueryOperation.Deserialize<T>` for projection types.
    fn convert(context: &mut ConvertContext<'_, '_>, document: Value) -> Result<T> {
        let id = result_id(&document)?;
        if !is_projection(result_metadata(&document)?) {
            return deserialize_entity(&document, id.as_deref().unwrap_or_default());
        }
        deserialize_projection(
            context.fields_to_fetch,
            context.is_project_into,
            id.as_deref(),
            document,
        )
    }
}
