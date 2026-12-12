//! Port of `Raven.Client.Documents.Session.Tokens`: the pieces a document query is built
//! from, each writing its part of the RQL text exactly as C# does.
//!
//! Only [`DeclareToken`] and [`LoadToken`] are public (they are part of
//! [`QueryData`](crate::documents::queries::QueryData)); the others are internal to the
//! query builder.

mod declare;
mod facet;
mod fields_to_fetch;
mod from;
mod group_by;
pub(crate) mod includes;
mod order_by;
mod suggest;
mod vector_search;
mod where_token;

pub use declare::DeclareToken;
pub use declare::LoadToken;
pub(crate) use facet::FacetToken;
pub(crate) use fields_to_fetch::FieldsToFetchToken;
pub(crate) use from::FromToken;
pub(crate) use group_by::{GroupByCountToken, GroupByKeyToken, GroupBySumToken, GroupByToken};
pub(crate) use includes::{
    CompareExchangeValueIncludesToken, CounterIncludesToken, HighlightingToken,
    RevisionIncludesToken, TimeSeriesIncludesToken,
};
pub(crate) use order_by::OrderByToken;
pub(crate) use suggest::SuggestToken;
pub(crate) use vector_search::create as vector_search_token;
pub(crate) use where_token::{MethodsType, ShapeToken, WhereOperator, WhereOptions, WhereToken};

use crate::documents::queries::QueryOperator;

/// Port of `QueryToken.RqlKeywords`.
const RQL_KEYWORDS: [&str; 8] = [
    "as", "select", "where", "load", "group", "order", "include", "filter",
];

/// Port of `QueryToken.IsKeyword` (case-insensitive).
pub(crate) fn is_keyword(field: &str) -> bool {
    RQL_KEYWORDS
        .iter()
        .any(|keyword| keyword.eq_ignore_ascii_case(field))
}

/// Port of `QueryToken.WriteField`: quotes a field named like an RQL keyword.
pub(crate) fn write_field(writer: &mut String, field: &str) {
    let keyword = is_keyword(field);
    if keyword {
        writer.push('\'');
    }
    writer.push_str(field);
    if keyword {
        writer.push('\'');
    }
}

/// A token of the `where`, `filter` or `select` part of a query: port of the `QueryToken`
/// subclasses those lists hold.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum QueryToken {
    /// `WhereToken`.
    Where(WhereToken),
    /// `OpenSubclauseToken`, with its boost parameter.
    OpenSubclause {
        /// Port of `BoostParameterName`.
        boost_parameter_name: Option<String>,
    },
    /// `CloseSubclauseToken`, with its boost parameter.
    CloseSubclause {
        /// Port of `BoostParameterName`.
        boost_parameter_name: Option<String>,
    },
    /// `QueryOperatorToken`.
    Operator(QueryOperator),
    /// `NegateToken`: `not`.
    Negate,
    /// `TrueToken`: `true`.
    True,
    /// `IntersectMarkerToken`: `,`.
    IntersectMarker,
    /// `DistinctToken`: `distinct`.
    Distinct,
    /// `FieldsToFetchToken`.
    FieldsToFetch(FieldsToFetchToken),
    /// `GroupByKeyToken`.
    GroupByKey(GroupByKeyToken),
    /// `GroupBySumToken`.
    GroupBySum(GroupBySumToken),
    /// `GroupByCountToken`.
    GroupByCount(GroupByCountToken),
    /// `MoreLikeThisToken`.
    MoreLikeThis(MoreLikeThisToken),
    /// `FacetToken`.
    Facet(FacetToken),
    /// `SuggestToken`.
    Suggest(SuggestToken),
}

impl QueryToken {
    /// Port of `QueryToken.WriteTo`.
    pub(crate) fn write_to(&self, writer: &mut String) {
        match self {
            QueryToken::Where(token) => token.write_to(writer),
            QueryToken::OpenSubclause {
                boost_parameter_name,
            } => {
                if boost_parameter_name.is_some() {
                    writer.push_str("boost");
                }
                writer.push('(');
            }
            QueryToken::CloseSubclause {
                boost_parameter_name,
            } => {
                if let Some(name) = boost_parameter_name {
                    writer.push_str(", $");
                    writer.push_str(name);
                }
                writer.push(')');
            }
            QueryToken::Operator(QueryOperator::And) => writer.push_str("and"),
            QueryToken::Operator(QueryOperator::Or) => writer.push_str("or"),
            QueryToken::Negate => writer.push_str("not"),
            QueryToken::True => writer.push_str("true"),
            QueryToken::IntersectMarker => writer.push(','),
            QueryToken::Distinct => writer.push_str("distinct"),
            QueryToken::FieldsToFetch(token) => token.write_to(writer),
            QueryToken::GroupByKey(token) => token.write_to(writer),
            QueryToken::GroupBySum(token) => token.write_to(writer),
            QueryToken::GroupByCount(token) => token.write_to(writer),
            QueryToken::MoreLikeThis(token) => token.write_to(writer),
            QueryToken::Facet(token) => token.write_to(writer),
            QueryToken::Suggest(token) => token.write_to(writer),
        }
    }

    pub(crate) fn is_open_subclause(&self) -> bool {
        matches!(self, QueryToken::OpenSubclause { .. })
    }

    pub(crate) fn is_close_subclause(&self) -> bool {
        matches!(self, QueryToken::CloseSubclause { .. })
    }
}

/// Port of `MoreLikeThisToken`: `moreLikeThis(<where tokens> | $document[, $options])`.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct MoreLikeThisToken {
    /// Port of `DocumentParameterName`.
    pub(crate) document_parameter_name: Option<String>,
    /// Port of `OptionsParameterName`.
    pub(crate) options_parameter_name: Option<String>,
    /// Port of `WhereTokens`.
    pub(crate) where_tokens: Vec<QueryToken>,
}

impl MoreLikeThisToken {
    /// Port of `MoreLikeThisToken.WriteTo`.
    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str("moreLikeThis(");
        match &self.document_parameter_name {
            None if self.where_tokens.is_empty() => writer.push_str("true"),
            None => {
                let mut previous: Option<&QueryToken> = None;
                for token in &self.where_tokens {
                    add_space_if_needed(previous, Some(token), writer);
                    token.write_to(writer);
                    previous = Some(token);
                }
            }
            Some(name) => {
                writer.push('$');
                writer.push_str(name);
            }
        }
        if let Some(options) = &self.options_parameter_name {
            writer.push_str(", $");
            writer.push_str(options);
        }
        writer.push(')');
    }
}

/// Port of `DocumentQueryHelper.AddSpaceIfNeeded`.
pub(crate) fn add_space_if_needed(
    previous: Option<&QueryToken>,
    current: Option<&QueryToken>,
    writer: &mut String,
) {
    let Some(previous) = previous else {
        return;
    };
    if previous.is_open_subclause()
        || current.is_some_and(|c| c.is_close_subclause())
        || matches!(current, Some(QueryToken::IntersectMarker))
    {
        return;
    }
    writer.push(' ');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_are_quoted() {
        let mut out = String::new();
        write_field(&mut out, "Order");
        out.push(' ');
        write_field(&mut out, "Name");
        assert_eq!(out, "'Order' Name");
    }
}
