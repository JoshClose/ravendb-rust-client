//! More-like-this clauses: port of `AbstractDocumentQuery.MoreLikeThis()` and
//! `MoreLikeThisScope`.

use super::AbstractDocumentQuery;
use crate::documents::queries::more_like_this::MoreLikeThisOptions;
use crate::documents::queries::parameters::{ParameterValue, to_parameter};
use crate::exceptions::Result;

impl AbstractDocumentQuery<'_> {
    /// Port of `MoreLikeThisScope.WithOptions`.
    pub(crate) fn more_like_this_options(&mut self, options: &MoreLikeThisOptions) -> Result<()> {
        let name = self.add_query_parameter(to_parameter(options)?);
        if let Some(token) = self.more_like_this_token() {
            token.options_parameter_name = Some(name);
        }
        Ok(())
    }

    /// Port of `MoreLikeThisScope.WithDocument`.
    pub(crate) fn more_like_this_document(&mut self, document_json: &str) -> Result<()> {
        let name = self.add_query_parameter(ParameterValue::String(document_json.to_owned()));
        if let Some(token) = self.more_like_this_token() {
            token.document_parameter_name = Some(name);
        }
        Ok(())
    }
}
