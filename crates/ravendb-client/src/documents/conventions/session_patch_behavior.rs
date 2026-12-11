//! Port of `Raven.Client/Documents/Conventions/SessionPatchBehavior.cs`.

use std::fmt;

/// Port of `SessionPatchBehavior`: the kind of patch command the session's `patch` methods
/// send (setting a property, adding to or removing from an array or a map).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SessionPatchBehavior {
    /// `JsonPatch`: RFC 6902 JSON Patch commands where one fits, JavaScript patches for the
    /// rest (the default).
    #[default]
    JsonPatch,
    /// `JavaScript`: always JavaScript patches, as clients before JSON Patch support sent.
    JavaScript,
}

impl fmt::Display for SessionPatchBehavior {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SessionPatchBehavior::JsonPatch => "JsonPatch",
            SessionPatchBehavior::JavaScript => "JavaScript",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_json_patch() {
        assert_eq!(
            SessionPatchBehavior::default(),
            SessionPatchBehavior::JsonPatch
        );
        assert_eq!(SessionPatchBehavior::JavaScript.to_string(), "JavaScript");
        assert_eq!(SessionPatchBehavior::JsonPatch.to_string(), "JsonPatch");
    }
}
