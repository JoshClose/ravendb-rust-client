//! Port of `Raven.Client/Documents/Operations/AI/AiTaskIdentifierHelper.cs` (internal in C#):
//! the identifiers of AI connection strings, tasks and agents.

use icu_normalizer::DecomposingNormalizerBorrowed;

fn nfd(value: &str) -> std::borrow::Cow<'_, str> {
    DecomposingNormalizerBorrowed::new_nfd().normalize(value)
}

/// Port of `ValidateIdentifier`: what is wrong with `identifier` (an empty list when it is
/// valid).
pub(crate) fn validate(identifier: Option<&str>) -> Vec<String> {
    let Some(identifier) = identifier.filter(|i| !i.trim().is_empty()) else {
        return vec!["Identifier cannot be empty or contain only whitespace;".to_owned()];
    };
    let mut errors = Vec::new();
    if nfd(identifier) != identifier {
        errors.push("Identifier contains diacritical marks or non-ASCII characters;".to_owned());
    }
    if identifier.chars().any(char::is_uppercase) {
        errors.push("Identifier contains uppercase letters;".to_owned());
    }
    let mut invalid = Vec::new();
    for c in identifier.chars() {
        if !matches!(c, 'a'..='z' | '0'..='9' | '-') && !invalid.contains(&c) {
            invalid.push(c);
        }
    }
    if !invalid.is_empty() {
        let list: Vec<String> = invalid.iter().map(|c| format!("'{c}'")).collect();
        errors.push(format!(
            "Identifier contains invalid characters: {}. Only lowercase letters (a-z), numbers \
             (0-9) and hyphens (-) are allowed.",
            list.join(", ")
        ));
    }
    if identifier.contains("--") {
        errors.push("Identifier contains consecutive hyphens;".to_owned());
    }
    if identifier.ends_with('-') {
        errors.push("Identifier ends with a hyphen;".to_owned());
    }
    errors
}

/// Port of `TryGenerateIdentifier`: the lowercase ASCII letters and digits of `input` in
/// Unicode normalization form D, with one hyphen for each run of anything else (accents
/// included, as in C#). `None` when nothing is left.
pub(crate) fn generate(input: &str) -> Option<String> {
    if input.trim().is_empty() {
        return None;
    }
    let mut result = String::new();
    let mut last_was_hyphen = false;
    for c in nfd(input).chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            result.push(c);
            last_was_hyphen = false;
        } else if c.is_ascii_uppercase() {
            result.push(c.to_ascii_lowercase());
            last_was_hyphen = false;
        } else if !last_was_hyphen && !result.is_empty() {
            result.push('-');
            last_was_hyphen = true;
        }
    }
    let result = result.trim_end_matches('-');
    (!result.is_empty()).then(|| result.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_identifiers() {
        assert!(validate(Some("my-task-2")).is_empty());
        assert_eq!(
            validate(Some(" ")),
            ["Identifier cannot be empty or contain only whitespace;"]
        );
        assert_eq!(
            validate(Some("My--task-")),
            [
                "Identifier contains uppercase letters;",
                "Identifier contains invalid characters: 'M'. Only lowercase letters (a-z), numbers (0-9) and hyphens (-) are allowed.",
                "Identifier contains consecutive hyphens;",
                "Identifier ends with a hyphen;",
            ]
        );
        assert_eq!(
            validate(Some("caf\u{e9}"))[0],
            "Identifier contains diacritical marks or non-ASCII characters;"
        );
    }

    #[test]
    fn generates_identifiers() {
        assert_eq!(
            generate("Products embeddings").as_deref(),
            Some("products-embeddings")
        );
        // Like C#: NFD splits off the accents, and a mark after a letter becomes a hyphen.
        assert_eq!(
            generate("  Café -- Ünïcode!! ").as_deref(),
            Some("cafe-u-ni-code")
        );
        assert_eq!(generate("Cafe Unicode").as_deref(), Some("cafe-unicode"));
        assert_eq!(generate("日本"), None);
        assert_eq!(generate(" "), None);
    }
}
