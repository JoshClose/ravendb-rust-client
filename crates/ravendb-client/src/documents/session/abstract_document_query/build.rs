//! Writing the RQL text: port of `AbstractDocumentQuery.ToString` and its `Build…`
//! methods.

use super::{AbstractDocumentQuery, add_parameter_to};
use crate::documents::queries::parameters::ParameterValue;
use crate::documents::session::includes_util::requires_quotes;
use crate::documents::session::tokens::includes::{write_explanation_token, write_timings_token};
use crate::documents::session::tokens::{QueryToken, add_space_if_needed, write_field};
use crate::exceptions::{Error, Result};

impl AbstractDocumentQuery<'_> {
    /// Port of `ToString(compatibilityMode)`, failing as C# does when a clause isn't
    /// closed. Pagination parameters are added to `parameters`.
    pub(crate) fn build_query(
        &self,
        parameters: &mut Vec<(String, ParameterValue)>,
        compatibility_mode: bool,
    ) -> Result<String> {
        if self.query_raw.is_none() && self.current_clause_depth != 0 {
            return Err(Error::invalid_operation(format!(
                "A clause was not closed correctly within this query, current clause depth = {}",
                self.current_clause_depth
            )));
        }
        Ok(self.build_query_text(parameters, compatibility_mode))
    }

    /// The RQL text, without the clause-depth check.
    pub(crate) fn build_query_text(
        &self,
        parameters: &mut Vec<(String, ParameterValue)>,
        compatibility_mode: bool,
    ) -> String {
        let mut query_text = String::new();
        if let Some(raw) = &self.query_raw {
            query_text.push_str(raw);
            if !compatibility_mode {
                self.build_pagination(&mut query_text, parameters);
            }
            return query_text;
        }
        self.build_declare(&mut query_text);
        self.from_token.write_to(&mut query_text);
        self.build_group_by(&mut query_text);
        self.build_where(&mut query_text);
        self.build_order_by(&mut query_text);
        self.build_load(&mut query_text);
        self.build_filter(&mut query_text);
        self.build_select(&mut query_text);
        self.build_include(&mut query_text);
        if !compatibility_mode {
            self.build_pagination(&mut query_text, parameters);
        }
        query_text
    }

    /// Port of `BuildPagination`.
    fn build_pagination(
        &self,
        query_text: &mut String,
        parameters: &mut Vec<(String, ParameterValue)>,
    ) {
        if self.start > 0 || self.page_size.is_some() {
            query_text.push_str(" limit $");
            query_text.push_str(&add_parameter_to(
                parameters,
                ParameterValue::I64(self.start),
            ));
            query_text.push_str(", $");
            let page_size = self
                .page_size
                .map_or(ParameterValue::Null, ParameterValue::I64);
            query_text.push_str(&add_parameter_to(parameters, page_size));
        }
        if !self.filter_tokens.is_empty()
            && let Some(filter_limit) = self.filter_limit
        {
            query_text.push_str(" filter_limit $");
            query_text.push_str(&add_parameter_to(
                parameters,
                ParameterValue::I64(filter_limit),
            ));
        }
    }

    /// Port of `BuildInclude`.
    fn build_include(&self, query_text: &mut String) {
        if self.document_includes.is_empty()
            && self.highlighting_tokens.is_empty()
            && self.explanation_token.is_none()
            && !self.timings_requested
            && self.counter_includes_tokens.is_none()
            && self.revisions_includes_tokens.is_none()
            && self.time_series_includes_tokens.is_none()
            && self.compare_exchange_value_includes_tokens.is_none()
        {
            return;
        }
        query_text.push_str(" include ");
        let mut first = true;
        let mut separator = |query_text: &mut String| {
            if !first {
                query_text.push(',');
            }
            first = false;
        };
        for include in &self.document_includes {
            separator(query_text);
            match requires_quotes(include) {
                Some(escaped) => {
                    query_text.push('\'');
                    query_text.push_str(&escaped);
                    query_text.push('\'');
                }
                None => write_field(query_text, include),
            }
        }
        for token in self.counter_includes_tokens.iter().flatten() {
            separator(query_text);
            token.write_to(query_text);
        }
        for token in self.time_series_includes_tokens.iter().flatten() {
            separator(query_text);
            token.write_to(query_text);
        }
        for token in self.revisions_includes_tokens.iter().flatten() {
            separator(query_text);
            token.write_to(query_text);
        }
        for token in self.compare_exchange_value_includes_tokens.iter().flatten() {
            separator(query_text);
            token.write_to(query_text);
        }
        for token in &self.highlighting_tokens {
            separator(query_text);
            token.write_to(query_text);
        }
        if let Some(options) = &self.explanation_token {
            separator(query_text);
            write_explanation_token(options.as_deref(), query_text);
        }
        if self.timings_requested {
            separator(query_text);
            write_timings_token(query_text);
        }
    }

    /// Port of `BuildSelect`.
    fn build_select(&self, writer: &mut String) {
        if self.select_tokens.is_empty() {
            return;
        }
        writer.push_str(" select ");
        if self.select_tokens.len() == 1 && matches!(self.select_tokens[0], QueryToken::Distinct) {
            self.select_tokens[0].write_to(writer);
            writer.push_str(" *");
            return;
        }
        let mut previous: Option<&QueryToken> = None;
        for token in &self.select_tokens {
            if previous.is_some_and(|p| !matches!(p, QueryToken::Distinct)) {
                writer.push(',');
            }
            add_space_if_needed(previous, Some(token), writer);
            token.write_to(writer);
            previous = Some(token);
        }
    }

    /// Port of `BuildDeclare`.
    fn build_declare(&self, writer: &mut String) {
        for token in self.declare_tokens.iter().flatten() {
            token.write_to(writer);
        }
    }

    /// Port of `BuildLoad`.
    fn build_load(&self, writer: &mut String) {
        let Some(load_tokens) = self.load_tokens.as_ref().filter(|t| !t.is_empty()) else {
            return;
        };
        writer.push_str(" load ");
        for (i, token) in load_tokens.iter().enumerate() {
            if i != 0 {
                writer.push_str(", ");
            }
            token.write_to(writer);
        }
    }

    /// Port of `BuildWhere`.
    fn build_where(&self, writer: &mut String) {
        if self.where_tokens.is_empty() {
            return;
        }
        writer.push_str(" where ");
        if self.is_intersect {
            writer.push_str("intersect(");
        }
        write_where_tokens(&self.where_tokens, writer);
        if self.is_intersect {
            writer.push_str(") ");
        }
    }

    /// Port of `BuildGroupBy`.
    fn build_group_by(&self, writer: &mut String) {
        if self.group_by_tokens.is_empty() {
            return;
        }
        writer.push_str(" group by ");
        for (i, token) in self.group_by_tokens.iter().enumerate() {
            if i > 0 {
                writer.push_str(", ");
            }
            token.write_to(writer);
        }
    }

    /// Port of `BuildFilter`.
    fn build_filter(&self, writer: &mut String) {
        if self.filter_tokens.is_empty() {
            return;
        }
        writer.push_str(" filter ");
        write_where_tokens(&self.filter_tokens, writer);
    }

    /// Port of `BuildOrderBy`.
    fn build_order_by(&self, writer: &mut String) {
        if self.order_by_tokens.is_empty() {
            return;
        }
        writer.push_str(" order by ");
        for (i, token) in self.order_by_tokens.iter().enumerate() {
            if i > 0 {
                writer.push_str(", ");
            }
            token.write_to(writer);
        }
    }
}

/// The loop of `BuildWhere` and `BuildFilter`.
fn write_where_tokens(tokens: &[QueryToken], writer: &mut String) {
    let mut previous: Option<&QueryToken> = None;
    for token in tokens {
        add_space_if_needed(previous, Some(token), writer);
        token.write_to(writer);
        previous = Some(token);
    }
}
