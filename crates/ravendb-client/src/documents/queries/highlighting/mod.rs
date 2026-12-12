//! Port of `Raven.Client.Documents.Queries.Highlighting`: fragments of the matching text with
//! the search terms marked.

use serde::Serialize;
use std::collections::HashMap;

/// Port of `HighlightingOptions`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct HighlightingOptions {
    /// Port of `GroupKey`: for map-reduce queries, the field that identifies a result.
    pub group_key: Option<String>,
    /// Port of `PreTags`: what goes before each match (`<b style="background:yellow">` by
    /// default, a color per term).
    pub pre_tags: Option<Vec<String>>,
    /// Port of `PostTags`: what goes after each match.
    pub post_tags: Option<Vec<String>>,
}

impl HighlightingOptions {
    /// No options.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `GroupKey`.
    #[must_use]
    pub fn group_key(mut self, group_key: impl Into<String>) -> Self {
        self.group_key = Some(group_key.into());
        self
    }

    /// Port of `PreTags`.
    #[must_use]
    pub fn pre_tags<I: IntoIterator<Item = S>, S: Into<String>>(mut self, tags: I) -> Self {
        self.pre_tags = Some(tags.into_iter().map(Into::into).collect());
        self
    }

    /// Port of `PostTags`.
    #[must_use]
    pub fn post_tags<I: IntoIterator<Item = S>, S: Into<String>>(mut self, tags: I) -> Self {
        self.post_tags = Some(tags.into_iter().map(Into::into).collect());
        self
    }
}

/// Port of `Highlightings`: the highlighted fragments of one field, by result, filled in
/// when the query runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Highlightings {
    field_name: String,
    // Keys are compared without case, as C#'s `OrdinalIgnoreCase` dictionary does.
    highlightings: HashMap<String, (String, Vec<String>)>,
}

impl Highlightings {
    /// An empty set, to pass to
    /// [`DocumentQuery::highlight`](crate::documents::session::DocumentQuery::highlight).
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `FieldName`: the highlighted field.
    pub fn field_name(&self) -> &str {
        &self.field_name
    }

    /// Port of `ResultIndents`: the keys (document ids, or group keys) that have fragments.
    pub fn result_indents(&self) -> impl Iterator<Item = &str> {
        self.highlightings.values().map(|(key, _)| key.as_str())
    }

    /// Port of `GetFragments`: the fragments for the result `key`, empty when it has none.
    /// Keys are compared without case.
    pub fn fragments(&self, key: &str) -> &[String] {
        self.highlightings
            .get(&key.to_lowercase())
            .map(|(_, fragments)| fragments.as_slice())
            .unwrap_or(&[])
    }

    pub(crate) fn set_field_name(&mut self, field_name: &str) {
        field_name.clone_into(&mut self.field_name);
    }

    /// Port of `Update`.
    pub(crate) fn update(
        &mut self,
        highlightings: Option<&HashMap<String, HashMap<String, Vec<String>>>>,
    ) {
        self.highlightings.clear();
        let Some(result) = highlightings.and_then(|h| h.get(&self.field_name)) else {
            return;
        };
        for (key, fragments) in result {
            self.highlightings
                .insert(key.to_lowercase(), (key.clone(), fragments.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragments_ignore_key_case() {
        let mut highlightings = Highlightings::new();
        highlightings.set_field_name("Name");
        let mut by_field = HashMap::new();
        by_field.insert(
            "Name".to_owned(),
            HashMap::from([("Users/1".to_owned(), vec!["<b>a</b>".to_owned()])]),
        );
        highlightings.update(Some(&by_field));
        assert_eq!(highlightings.fragments("users/1"), ["<b>a</b>".to_owned()]);
        assert!(highlightings.fragments("users/2").is_empty());
        assert_eq!(
            highlightings.result_indents().collect::<Vec<_>>(),
            ["Users/1"]
        );
    }
}
