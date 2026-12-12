//! Port of `GroupByDocumentQuery.cs` (`AsyncGroupByDocumentQuery<T>`, `GroupByField`) and
//! `IGroupByDocumentQuery`.

use super::document_query::{DocumentQuery, FilterFactory};
use crate::documents::queries::FieldPath;
use std::fmt;

/// Port of `GroupByField`: a field to aggregate and the name it gets in the result.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct GroupByField {
    /// Port of `FieldName`.
    pub field_name: String,
    /// Port of `ProjectedName`.
    pub projected_name: Option<String>,
}

impl GroupByField {
    /// The field `field_name`, named as itself in the result.
    pub fn new(field_name: impl Into<FieldPath>) -> Self {
        Self {
            field_name: field_name.into().into_string(),
            projected_name: None,
        }
    }

    /// The field `field_name`, named `projected_name` in the result.
    pub fn projected(field_name: impl Into<FieldPath>, projected_name: impl Into<String>) -> Self {
        Self {
            field_name: field_name.into().into_string(),
            projected_name: Some(projected_name.into()),
        }
    }
}

impl<F: Into<FieldPath>> From<F> for GroupByField {
    fn from(field: F) -> Self {
        GroupByField::new(field)
    }
}

/// Port of `IAsyncGroupByDocumentQuery<T>`: a dynamic group-by query, from
/// [`DocumentQuery::group_by`]. Select the keys, then an aggregation
/// ([`select_sum`](Self::select_sum) or [`select_count`](Self::select_count)), which gives
/// the query back.
///
/// ```no_run
/// # use ravendb_client::prelude::*;
/// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
/// #[derive(serde::Deserialize)]
/// struct CountByCity {
///     #[serde(rename = "City")]
///     city: String,
///     #[serde(rename = "Count")]
///     count: i32,
/// }
///
/// let counts: Vec<CountByCity> = session
///     .query_collection::<serde_json::Value>("Users")
///     .group_by(["City"])
///     .select_key("City")
///     .select_count()
///     .as_projection::<CountByCity>()
///     .await?;
/// # Ok(())
/// # }
/// ```
#[must_use = "a query does nothing until it is awaited"]
pub struct GroupByDocumentQuery<'s, T, M> {
    query: DocumentQuery<'s, T, M>,
}

impl<T, M> fmt::Debug for GroupByDocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.query.fmt(f)
    }
}

impl<'s, T, M> GroupByDocumentQuery<'s, T, M> {
    pub(crate) fn new(query: DocumentQuery<'s, T, M>) -> Self {
        Self { query }
    }

    /// Port of `SelectKey(fieldName)`: selects a group-by field, named as itself.
    pub fn select_key(mut self, field: impl Into<FieldPath>) -> Self {
        let field = field.into().into_string();
        self.query
            .inner_mut()
            .apply(|q| q.group_by_key(Some(field), None));
        self
    }

    /// Port of `SelectKey(fieldName, projectedName)`; `None` for the field selects `key()`.
    pub fn select_key_as(mut self, field: Option<&str>, projected_name: impl Into<String>) -> Self {
        let field = field.map(str::to_owned);
        let projected = projected_name.into();
        self.query
            .inner_mut()
            .apply(|q| q.group_by_key(field, Some(projected)));
        self
    }

    /// Port of `SelectKey()`: selects the whole group key (`key()`).
    pub fn select_whole_key(mut self) -> Self {
        self.query.inner_mut().apply(|q| q.group_by_key(None, None));
        self
    }

    /// Port of `SelectSum(field, params fields)`: sums each field over the group.
    pub fn select_sum<I, F>(mut self, fields: I) -> DocumentQuery<'s, T, M>
    where
        I: IntoIterator<Item = F>,
        F: Into<GroupByField>,
    {
        for field in fields {
            let field = field.into();
            self.query
                .inner_mut()
                .apply(|q| q.group_by_sum(&field.field_name, field.projected_name));
        }
        self.query
    }

    /// Port of `SelectCount()`: `count()`.
    pub fn select_count(mut self) -> DocumentQuery<'s, T, M> {
        self.query.inner_mut().apply(|q| q.group_by_count(None));
        self.query
    }

    /// Port of `SelectCount(projectedName)`: `count() as name`.
    pub fn select_count_as(mut self, projected_name: impl Into<String>) -> DocumentQuery<'s, T, M> {
        let projected = projected_name.into();
        self.query
            .inner_mut()
            .apply(|q| q.group_by_count(Some(projected)));
        self.query
    }

    /// Port of `Filter(builder, limit)`.
    pub fn filter(self, builder: impl FnOnce(&mut FilterFactory<'_, 's>)) -> Self {
        Self {
            query: self.query.filter(builder),
        }
    }

    /// Port of `Filter(builder, limit)` with a limit.
    pub fn filter_with_limit(
        self,
        limit: i32,
        builder: impl FnOnce(&mut FilterFactory<'_, 's>),
    ) -> Self {
        Self {
            query: self.query.filter_with_limit(limit, builder),
        }
    }
}
