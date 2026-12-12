//! Port of `Raven.Client/Documents/Queries/QueryData.cs`.

use super::ProjectionBehavior;
use crate::documents::session::tokens::{DeclareToken, LoadToken};

/// Port of `QueryData`: a projection given as fields and their names in the result, with
/// optional JavaScript functions (`declare function`) and loaded documents.
///
/// ```
/// use ravendb_client::documents::queries::QueryData;
///
/// // select Name, Address.City as City
/// let data = QueryData::new(["Name", "Address.City"], ["Name", "City"]);
/// // select output(u) — a function declared with a DeclareToken
/// let custom = QueryData::custom_function("u", "output(u)");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct QueryData {
    /// Port of `Fields`: what to select (field paths or expressions).
    pub fields: Vec<String>,
    /// Port of `Projections`: the names the fields get in the result.
    pub projections: Vec<String>,
    /// Port of `FromAlias`: the alias of the queried collection (`from Users as u`).
    pub from_alias: Option<String>,
    /// Port of `DeclareTokens`.
    pub declare_tokens: Option<Vec<DeclareToken>>,
    /// Port of `LoadTokens`.
    pub load_tokens: Option<Vec<LoadToken>>,
    /// Port of `IsCustomFunction`: `fields` holds one JavaScript expression.
    pub is_custom_function: bool,
    /// Port of `HadAnyInclude`.
    pub had_any_include: bool,
    /// Port of `IsMapReduce`.
    pub is_map_reduce: bool,
    /// Port of `ProjectionBehavior`.
    pub projection_behavior: Option<ProjectionBehavior>,
    pub(crate) is_project_into: bool,
}

impl QueryData {
    /// Port of `QueryData(fields, projections)`.
    pub fn new<F, P>(fields: F, projections: P) -> Self
    where
        F: IntoIterator,
        F::Item: Into<String>,
        P: IntoIterator,
        P::Item: Into<String>,
    {
        Self {
            fields: fields.into_iter().map(Into::into).collect(),
            projections: projections.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// Port of `QueryData.CustomFunction(alias, func)`.
    pub fn custom_function(alias: impl Into<String>, func: impl Into<String>) -> Self {
        Self {
            fields: vec![func.into()],
            from_alias: Some(alias.into()),
            is_custom_function: true,
            ..Self::default()
        }
    }

    /// Port of `FromAlias`.
    #[must_use]
    pub fn from_alias(mut self, alias: impl Into<String>) -> Self {
        self.from_alias = Some(alias.into());
        self
    }

    /// Port of `DeclareTokens`.
    #[must_use]
    pub fn declare_tokens(mut self, tokens: Vec<DeclareToken>) -> Self {
        self.declare_tokens = Some(tokens);
        self
    }

    /// Port of `LoadTokens`.
    #[must_use]
    pub fn load_tokens(mut self, tokens: Vec<LoadToken>) -> Self {
        self.load_tokens = Some(tokens);
        self
    }

    /// Port of `ProjectionBehavior`.
    #[must_use]
    pub fn projection_behavior(mut self, behavior: ProjectionBehavior) -> Self {
        self.projection_behavior = Some(behavior);
        self
    }
}
