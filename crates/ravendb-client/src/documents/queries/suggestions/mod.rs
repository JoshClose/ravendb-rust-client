//! Port of `Raven.Client.Documents.Queries.Suggestions`: suggestion queries ("did you
//! mean?").
//!
//! | C# | Rust |
//! |---|---|
//! | `SuggestionBase`, `SuggestionWithTerm`, `SuggestionWithTerms` | [`SuggestionBase`], [`SuggestionWithTerm`], [`SuggestionWithTerms`] |
//! | `SuggestionOptions`, `StringDistanceTypes`, `SuggestionSortMode` | [`SuggestionOptions`], [`StringDistanceTypes`], [`SuggestionSortMode`] |
//! | `SuggestionResult` | [`SuggestionResult`] |
//! | `ISuggestionBuilder<T>`, `ISuggestionOperations<T>`, `SuggestionBuilder<T>` | [`SuggestionBuilder`] |
//! | `IAsyncSuggestionDocumentQuery<T>`, `AsyncSuggestionDocumentQuery<T>`, `ISuggestionQuery<T>` | [`SuggestionDocumentQuery`](crate::documents::session::SuggestionDocumentQuery) |
//!
//! Start a suggestion query with
//! [`DocumentQuery::suggest_using`](crate::documents::session::DocumentQuery::suggest_using).

use crate::documents::indexes::server_enum;
use crate::exceptions::{Error, Result};
use serde::{Deserialize, Deserializer, Serialize};

server_enum! {
    /// Port of `StringDistanceTypes`: how a suggestion's distance from the term is measured.
    pub enum StringDistanceTypes {
        /// Port of `None`.
        None,
        /// Port of `Default` (Levenshtein).
        Default,
        /// Port of `Levenshtein`.
        Levenshtein,
        /// Port of `JaroWinkler`.
        JaroWinkler,
        /// Port of `NGram`.
        NGram,
    }
}

server_enum! {
    /// Port of `SuggestionSortMode`: the order of the suggestions.
    pub enum SuggestionSortMode {
        /// Port of `None`.
        None,
        /// Port of `Popularity`: the most frequent terms first.
        Popularity,
    }
}

/// Port of `Queries.Suggestions.SuggestionOptions`: how many suggestions, how close and in
/// which order.
///
/// Like C#, only the settings that differ from the type defaults (`0`, `None`) are written
/// when the options are sent with a query, and any options given are sent, even the
/// defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct SuggestionOptions {
    /// Port of `PageSize`: the most suggestions (15 by default).
    #[serde(skip_serializing_if = "is_zero")]
    pub page_size: i32,
    /// Port of `Distance` (Levenshtein by default).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<StringDistanceTypes>,
    /// Port of `Accuracy`: how similar a suggestion must be, `0.0` to `1.0` (0.5 by default).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accuracy: Option<f32>,
    /// Port of `SortMode` (popularity by default).
    #[serde(skip_serializing_if = "is_no_sort")]
    pub sort_mode: SuggestionSortMode,
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

fn is_no_sort(mode: &SuggestionSortMode) -> bool {
    *mode == SuggestionSortMode::None
}

impl SuggestionOptions {
    /// Port of `DefaultAccuracy`.
    pub const DEFAULT_ACCURACY: f32 = 0.5;
    /// Port of `DefaultPageSize`.
    pub const DEFAULT_PAGE_SIZE: i32 = 15;
    /// Port of `DefaultDistance`.
    pub const DEFAULT_DISTANCE: StringDistanceTypes = StringDistanceTypes::Levenshtein;
    /// Port of `DefaultSortMode`.
    pub const DEFAULT_SORT_MODE: SuggestionSortMode = SuggestionSortMode::Popularity;

    /// The defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`page_size`](Self::page_size).
    pub fn with_page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }

    /// Sets [`distance`](Self::distance).
    pub fn with_distance(mut self, distance: Option<StringDistanceTypes>) -> Self {
        self.distance = distance;
        self
    }

    /// Sets [`accuracy`](Self::accuracy).
    pub fn with_accuracy(mut self, accuracy: Option<f32>) -> Self {
        self.accuracy = accuracy;
        self
    }

    /// Sets [`sort_mode`](Self::sort_mode).
    pub fn with_sort_mode(mut self, sort_mode: SuggestionSortMode) -> Self {
        self.sort_mode = sort_mode;
        self
    }
}

impl Default for SuggestionOptions {
    fn default() -> Self {
        Self {
            page_size: Self::DEFAULT_PAGE_SIZE,
            distance: Some(Self::DEFAULT_DISTANCE),
            accuracy: Some(Self::DEFAULT_ACCURACY),
            sort_mode: Self::DEFAULT_SORT_MODE,
        }
    }
}

/// Port of `SuggestionWithTerm`: suggestions for one term.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SuggestionWithTerm {
    /// Port of `Field`.
    pub field: String,
    /// Port of `Term`.
    pub term: String,
    /// Port of `DisplayField`: the name of the result.
    pub display_field: Option<String>,
    /// Port of `Options`.
    pub options: Option<SuggestionOptions>,
}

impl SuggestionWithTerm {
    /// Suggestions for `term` in `field`.
    pub fn new(field: impl Into<String>, term: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            term: term.into(),
            display_field: None,
            options: None,
        }
    }

    /// Sets [`display_field`](Self::display_field).
    pub fn with_display_field(mut self, display_field: impl Into<String>) -> Self {
        self.display_field = Some(display_field.into());
        self
    }

    /// Sets [`options`](Self::options).
    pub fn with_options(mut self, options: SuggestionOptions) -> Self {
        self.options = Some(options);
        self
    }
}

/// Port of `SuggestionWithTerms`: suggestions for several terms.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SuggestionWithTerms {
    /// Port of `Field`.
    pub field: String,
    /// Port of `Terms`.
    pub terms: Vec<String>,
    /// Port of `DisplayField`: the name of the result.
    pub display_field: Option<String>,
    /// Port of `Options`.
    pub options: Option<SuggestionOptions>,
}

impl SuggestionWithTerms {
    /// Suggestions for `terms` in `field`.
    pub fn new(
        field: impl Into<String>,
        terms: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            field: field.into(),
            terms: terms.into_iter().map(Into::into).collect(),
            display_field: None,
            options: None,
        }
    }

    /// Sets [`display_field`](Self::display_field).
    pub fn with_display_field(mut self, display_field: impl Into<String>) -> Self {
        self.display_field = Some(display_field.into());
        self
    }

    /// Sets [`options`](Self::options).
    pub fn with_options(mut self, options: SuggestionOptions) -> Self {
        self.options = Some(options);
        self
    }
}

/// Port of `SuggestionBase`: a suggestion for one term or several, for
/// [`DocumentQuery::suggest_using_suggestion`](crate::documents::session::DocumentQuery::suggest_using_suggestion).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SuggestionBase {
    /// One term.
    Term(SuggestionWithTerm),
    /// Several terms.
    Terms(SuggestionWithTerms),
}

impl SuggestionBase {
    /// Port of `Field`.
    pub fn field(&self) -> &str {
        match self {
            SuggestionBase::Term(s) => &s.field,
            SuggestionBase::Terms(s) => &s.field,
        }
    }

    /// Port of `DisplayField`.
    pub fn display_field(&self) -> Option<&str> {
        match self {
            SuggestionBase::Term(s) => s.display_field.as_deref(),
            SuggestionBase::Terms(s) => s.display_field.as_deref(),
        }
    }

    /// Port of `Options`.
    pub fn options(&self) -> Option<&SuggestionOptions> {
        match self {
            SuggestionBase::Term(s) => s.options.as_ref(),
            SuggestionBase::Terms(s) => s.options.as_ref(),
        }
    }
}

impl From<SuggestionWithTerm> for SuggestionBase {
    fn from(suggestion: SuggestionWithTerm) -> Self {
        SuggestionBase::Term(suggestion)
    }
}

impl From<SuggestionWithTerms> for SuggestionBase {
    fn from(suggestion: SuggestionWithTerms) -> Self {
        SuggestionBase::Terms(suggestion)
    }
}

fn null_as_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Port of `SuggestionResult`: the suggestions for one field.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct SuggestionResult {
    /// Port of `Name`: the display name, else the field.
    pub name: String,
    /// Port of `Suggestions`.
    #[serde(deserialize_with = "null_as_default")]
    pub suggestions: Vec<String>,
}

/// Port of `ISuggestionBuilder<T>` and `ISuggestionOperations<T>`: the suggestion of
/// [`DocumentQuery::suggest_using`](crate::documents::session::DocumentQuery::suggest_using).
///
/// ```no_run
/// # use ravendb_client::prelude::*;
/// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
/// let suggestions = session
///     .query_index::<serde_json::Value>("Users/ByName")
///     .suggest_using(|b| b.by_field("Name", "jhon").with_display_name("Names"))
///     .await?;
/// let names = &suggestions["Names"].suggestions;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Default)]
#[must_use]
pub struct SuggestionBuilder {
    term: Option<SuggestionWithTerm>,
    terms: Option<SuggestionWithTerms>,
    error: Option<Error>,
}

impl SuggestionBuilder {
    /// A builder with no suggestion yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `ByField(fieldName, term)`: suggestions for one term.
    pub fn by_field(mut self, field: impl Into<String>, term: impl Into<String>) -> Self {
        self.term = Some(SuggestionWithTerm::new(field, term));
        self
    }

    /// Port of `ByField(fieldName, terms)`: suggestions for several terms.
    pub fn by_field_terms(
        mut self,
        field: impl Into<String>,
        terms: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let suggestion = SuggestionWithTerms::new(field, terms);
        if suggestion.terms.is_empty() {
            self.fail(Error::invalid_argument(
                "Value cannot be an empty collection. (Parameter 'terms')",
            ));
            return self;
        }
        self.terms = Some(suggestion);
        self
    }

    /// Port of `WithDisplayName`: the name of the result.
    pub fn with_display_name(mut self, display_name: impl Into<String>) -> Self {
        let display_name = display_name.into();
        match self.current() {
            Some(suggestion) => *suggestion.0 = Some(display_name),
            None => self.no_suggestion(),
        }
        self
    }

    /// Port of `WithOptions`.
    pub fn with_options(mut self, options: SuggestionOptions) -> Self {
        match self.current() {
            Some(suggestion) => *suggestion.1 = Some(options),
            None => self.no_suggestion(),
        }
        self
    }

    /// The display field and options of the suggestion C#'s `Suggestion` property returns.
    #[allow(clippy::type_complexity)]
    fn current(&mut self) -> Option<(&mut Option<String>, &mut Option<SuggestionOptions>)> {
        if let Some(term) = &mut self.term {
            return Some((&mut term.display_field, &mut term.options));
        }
        self.terms
            .as_mut()
            .map(|terms| (&mut terms.display_field, &mut terms.options))
    }

    fn fail(&mut self, error: Error) {
        if self.error.is_none() {
            self.error = Some(error);
        }
    }

    fn no_suggestion(&mut self) {
        self.fail(Error::invalid_operation(
            "Choose the suggestion first: call by_field or by_field_terms",
        ));
    }

    /// Port of the `Suggestion` property: the one-term suggestion if set, else the terms.
    pub(crate) fn build(self) -> Result<SuggestionBase> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if let Some(term) = self.term {
            return Ok(SuggestionBase::Term(term));
        }
        self.terms.map(SuggestionBase::Terms).ok_or_else(|| {
            Error::invalid_operation(
                "The suggestion builder has no suggestion: call by_field or by_field_terms",
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn options_write_like_csharp() {
        assert_eq!(
            serde_json::to_value(SuggestionOptions::default()).unwrap(),
            json!({ "PageSize": 15, "Distance": "Levenshtein", "Accuracy": 0.5, "SortMode": "Popularity" })
        );
        assert_eq!(
            serde_json::to_value(
                SuggestionOptions::new()
                    .with_distance(None)
                    .with_accuracy(None)
                    .with_sort_mode(SuggestionSortMode::None)
            )
            .unwrap(),
            json!({ "PageSize": 15 })
        );
        // A float widened to a double, as C# writes it.
        assert_eq!(
            serde_json::to_value(SuggestionOptions::new().with_accuracy(Some(0.4))).unwrap()["Accuracy"],
            json!(0.4000000059604645)
        );
    }

    #[test]
    fn parses_suggestion_results() {
        let result: SuggestionResult = serde_json::from_value(json!({
            "Name": "Name",
            "Suggestions": ["john", "jon"],
            "Other": 1
        }))
        .unwrap();
        assert_eq!(result.name, "Name");
        assert_eq!(result.suggestions, ["john", "jon"]);
        let empty: SuggestionResult =
            serde_json::from_value(json!({ "Name": "x", "Suggestions": null })).unwrap();
        assert!(empty.suggestions.is_empty());
    }

    #[test]
    fn the_builder_picks_the_term_first() {
        let suggestion = SuggestionBuilder::new()
            .by_field_terms("Name", ["a", "b"])
            .by_field("Name", "c")
            .with_display_name("Names")
            .build()
            .unwrap();
        assert_eq!(
            suggestion,
            SuggestionBase::Term(SuggestionWithTerm::new("Name", "c").with_display_field("Names"))
        );
        assert!(SuggestionBuilder::new().build().is_err());
        assert!(
            SuggestionBuilder::new()
                .with_options(SuggestionOptions::new())
                .build()
                .is_err()
        );
        let error = SuggestionBuilder::new()
            .by_field_terms("Name", Vec::<String>::new())
            .build()
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Value cannot be an empty collection.")
        );
    }
}
