//! Port of `AbstractDocumentQuery.Suggestions.cs`, and of `SuggestionQueryBase` (in
//! `SuggestionQuery.cs`): adding suggestions and running a suggestion query.

use super::AbstractDocumentQuery;
use crate::documents::queries::QueryResult;
use crate::documents::queries::parameters::{ParameterValue, to_parameter};
use crate::documents::queries::suggestions::{SuggestionBase, SuggestionOptions, SuggestionResult};
use crate::documents::session::tokens::{QueryToken, SuggestToken};
use crate::exceptions::{Error, Result};
use std::collections::HashMap;

impl AbstractDocumentQuery<'_> {
    /// Port of `SuggestUsing(SuggestionBase)`.
    pub(crate) fn suggest_using(&mut self, suggestion: &SuggestionBase) -> Result<()> {
        self.assert_can_suggest(suggestion)?;
        let term = match suggestion {
            SuggestionBase::Term(term) => ParameterValue::String(term.term.clone()),
            SuggestionBase::Terms(terms) => ParameterValue::Seq(
                terms
                    .terms
                    .iter()
                    .cloned()
                    .map(ParameterValue::String)
                    .collect(),
            ),
        };
        let term_parameter_name = self.add_query_parameter(term);
        let options_parameter_name = self.suggestion_options_parameter(suggestion.options())?;
        self.select_tokens
            .push(QueryToken::Suggest(SuggestToken::create(
                suggestion.field().to_owned(),
                suggestion.display_field(),
                term_parameter_name,
                options_parameter_name,
            )));
        Ok(())
    }

    /// Port of `GetOptionsParameterName(SuggestionOptions)`: C# sends any options object but
    /// its internal default instance.
    fn suggestion_options_parameter(
        &mut self,
        options: Option<&SuggestionOptions>,
    ) -> Result<Option<String>> {
        match options {
            Some(options) => Ok(Some(self.add_query_parameter(to_parameter(options)?))),
            None => Ok(None),
        }
    }

    /// Port of `AssertCanSuggest`.
    fn assert_can_suggest(&self, suggestion: &SuggestionBase) -> Result<()> {
        if !self.where_tokens.is_empty() {
            return Err(Error::invalid_operation(
                "Cannot add suggest when WHERE statements are present.",
            ));
        }
        match self.select_tokens.last() {
            Some(QueryToken::Suggest(token)) if token.field_name == suggestion.field() => {
                return Err(Error::invalid_operation(
                    "Cannot add suggest for the same field again.",
                ));
            }
            Some(QueryToken::Suggest(_)) | None => {}
            Some(_) => {
                return Err(Error::invalid_operation(
                    "Cannot add suggest when SELECT statements are present.",
                ));
            }
        }
        if !self.order_by_tokens.is_empty() {
            return Err(Error::invalid_operation(
                "Cannot add suggest when ORDER BY statements are present.",
            ));
        }
        Ok(())
    }

    /// Port of `SuggestionQueryBase.ExecuteAsync` and `ProcessResults`: the suggestion
    /// results by name.
    pub(crate) async fn execute_suggestions(self) -> Result<HashMap<String, SuggestionResult>> {
        let executed = self.execute_index_query().await?;
        let results = suggestion_results(&executed.result)?;
        executed.ensure_is_acceptable()?;
        Ok(results)
    }
}

/// The conversion in `SuggestionQueryBase.ProcessResults`: the suggestion results by name.
pub(crate) fn suggestion_results(
    result: &QueryResult,
) -> Result<HashMap<String, SuggestionResult>> {
    let mut results = HashMap::with_capacity(result.results.len());
    for value in &result.results {
        let suggestion: SuggestionResult = serde_json::from_value(value.clone())
            .map_err(|error| Error::deserialization("suggestion/result", error))?;
        results.insert(suggestion.name.clone(), suggestion);
    }
    Ok(results)
}
