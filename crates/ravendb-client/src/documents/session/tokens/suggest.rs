//! Port of `SuggestToken.cs`.

use crate::documents::queries::query_field_util::escape_if_necessary;

/// Port of `SuggestToken`: `suggest(Field, $term[, $options]) as Alias`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SuggestToken {
    /// Port of `FieldName`.
    pub(crate) field_name: String,
    alias: Option<String>,
    term_parameter_name: String,
    options_parameter_name: Option<String>,
}

impl SuggestToken {
    /// Port of `SuggestToken.Create`.
    pub(crate) fn create(
        field_name: String,
        alias: Option<&str>,
        term_parameter_name: String,
        options_parameter_name: Option<String>,
    ) -> Self {
        Self {
            field_name,
            alias: alias.map(|alias| escape_if_necessary(alias, false)),
            term_parameter_name,
            options_parameter_name,
        }
    }

    /// Port of `SuggestToken.WriteTo`.
    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str("suggest(");
        writer.push_str(&self.field_name);
        writer.push_str(", $");
        writer.push_str(&self.term_parameter_name);
        if let Some(options) = &self.options_parameter_name {
            writer.push_str(", $");
            writer.push_str(options);
        }
        writer.push(')');
        let Some(alias) = self.alias.as_deref() else {
            return;
        };
        if alias.trim().is_empty() || alias == self.field_name {
            return;
        }
        writer.push_str(" as ");
        writer.push_str(alias);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(token: &SuggestToken) -> String {
        let mut rql = String::new();
        token.write_to(&mut rql);
        rql
    }

    #[test]
    fn writes_suggestions() {
        assert_eq!(
            write(&SuggestToken::create(
                "Name".into(),
                None,
                "p0".into(),
                None
            )),
            "suggest(Name, $p0)"
        );
        assert_eq!(
            write(&SuggestToken::create(
                "Name".into(),
                Some("Name Suggestions"),
                "p0".into(),
                Some("p1".into())
            )),
            "suggest(Name, $p0, $p1) as 'Name Suggestions'"
        );
        assert_eq!(
            write(&SuggestToken::create(
                "Name".into(),
                Some("Name"),
                "p0".into(),
                None
            )),
            "suggest(Name, $p0)"
        );
    }
}
