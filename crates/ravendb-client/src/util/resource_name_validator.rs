//! Port of `Raven.Client/Util/ResourceNameValidator.cs` (the client-side checks).

use crate::constants;
use crate::exceptions::{Error, Result};

/// Validates database and index names before they are sent to the server, as C# does.
#[derive(Debug, Clone, Copy)]
pub struct ResourceNameValidator;

impl ResourceNameValidator {
    /// Port of `AssertValidDatabaseName`: fails with [`Error::InvalidOperation`] carrying the
    /// same message as C#.
    pub fn assert_valid_database_name(database_name: &str) -> Result<()> {
        match Self::validate_resource_name(database_name) {
            Ok(()) => Ok(()),
            Err(message) => Err(Error::InvalidOperation { message }),
        }
    }

    /// Port of `IsValidResourceName` with no data directory, which is how the client calls it.
    ///
    /// The path-length checks of the C# method can't fail once the name is at most
    /// [`MAX_DATABASE_NAME_LENGTH`](constants::documents::MAX_DATABASE_NAME_LENGTH) characters
    /// long, and the only file-name character the earlier check lets through is `/`, which
    /// every platform forbids, so the result doesn't depend on the operating system.
    pub fn validate_resource_name(name: &str) -> std::result::Result<(), String> {
        if name.trim().is_empty() {
            return Err("Name cannot be null or empty.".to_owned());
        }
        if !is_valid_name(name, &['_', '-', '.', '/']) {
            return Err(format!(
                "The name '{name}' is not permitted. Only letters, digits and characters ('_', '-', '.') are allowed."
            ));
        }
        if name.chars().count() > constants::documents::MAX_DATABASE_NAME_LENGTH {
            return Err(format!(
                "The name '{name}' exceeds '{}' characters!",
                constants::documents::MAX_DATABASE_NAME_LENGTH
            ));
        }
        if name.contains('/') {
            return Err(format!(
                "The name '{name}' contains characters that are forbidden for use!"
            ));
        }
        if constants::platform::windows::RESERVED_FILE_NAMES
            .iter()
            .any(|reserved| reserved.eq_ignore_ascii_case(name))
        {
            return Err(format!("The name '{name}' is forbidden for use!"));
        }
        if name.contains('.') && !Self::is_dot_char_surrounded_by_other_chars(name) {
            return Err(format!(
                "The name '{name}' is not permitted. If a name contains '.' character then it must be surrounded by other allowed characters."
            ));
        }
        Ok(())
    }

    /// Port of `IsValidIndexName`: letters, digits and `_-./`.
    pub fn is_valid_index_name(name: &str) -> bool {
        is_valid_name(name, &['_', '-', '.', '/'])
    }

    /// Port of `IsDotCharSurroundedByOtherChars`: no leading, trailing or doubled `.`.
    pub fn is_dot_char_surrounded_by_other_chars(name: &str) -> bool {
        !(name.starts_with('.') || name.ends_with('.') || name.contains(".."))
    }
}

/// `char.IsLetterOrDigit(c)` or one of `allowed`. Rust's `is_alphanumeric` covers the same
/// Unicode letters and decimal digits as .NET's `IsLetterOrDigit`.
fn is_valid_name(name: &str, allowed: &[char]) -> bool {
    name.chars()
        .all(|c| c.is_alphanumeric() || allowed.contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_ordinary_names() {
        for name in ["Northwind", "test_db-1", "a.b", "données", "db1"] {
            assert!(
                ResourceNameValidator::assert_valid_database_name(name).is_ok(),
                "{name}"
            );
        }
    }

    #[test]
    fn rejects_invalid_names_with_the_csharp_messages() {
        let message = |name: &str| match ResourceNameValidator::assert_valid_database_name(name) {
            Err(Error::InvalidOperation { message, .. }) => message,
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!(message("  "), "Name cannot be null or empty.");
        assert_eq!(
            message("a b"),
            "The name 'a b' is not permitted. Only letters, digits and characters ('_', '-', '.') are allowed."
        );
        assert_eq!(
            message("a/b"),
            "The name 'a/b' contains characters that are forbidden for use!"
        );
        assert_eq!(message("CON"), "The name 'CON' is forbidden for use!");
        assert_eq!(
            message(".db"),
            "The name '.db' is not permitted. If a name contains '.' character then it must be surrounded by other allowed characters."
        );
        assert!(message("a..b").contains("must be surrounded"));
        let long = "a".repeat(129);
        assert_eq!(
            message(&long),
            format!("The name '{long}' exceeds '128' characters!")
        );
    }

    #[test]
    fn index_names_allow_slashes() {
        assert!(ResourceNameValidator::is_valid_index_name(
            "Orders/ByCompany"
        ));
        assert!(!ResourceNameValidator::is_valid_index_name(
            "Orders ByCompany"
        ));
    }
}
