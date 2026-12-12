//! A field of a document or index entry, as query methods take it (ADR-0002).

use std::fmt;

/// The path of a field in a query: `"Name"`, `"Address.City"`, `"Lines[].Product"`.
///
/// Every query method takes `impl Into<FieldPath>`, so plain strings work everywhere. The
/// type exists so that typed field paths (generated for a document type) can be added
/// without changing any method signature.
///
/// ```
/// use ravendb_client::documents::queries::FieldPath;
///
/// let path = FieldPath::from("Address.City");
/// assert_eq!(path.as_str(), "Address.City");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FieldPath(String);

impl FieldPath {
    /// A path from its text.
    pub fn new(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    /// The path text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The path text, owned.
    pub fn into_string(self) -> String {
        self.0
    }
}

impl From<&str> for FieldPath {
    fn from(path: &str) -> Self {
        Self(path.to_owned())
    }
}

impl From<String> for FieldPath {
    fn from(path: String) -> Self {
        Self(path)
    }
}

impl From<&String> for FieldPath {
    fn from(path: &String) -> Self {
        Self(path.clone())
    }
}

impl From<&FieldPath> for FieldPath {
    fn from(path: &FieldPath) -> Self {
        path.clone()
    }
}

impl fmt::Display for FieldPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for FieldPath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}
