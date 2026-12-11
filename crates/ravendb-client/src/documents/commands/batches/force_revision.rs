//! Port of `Raven.Client/Documents/Commands/Batches/RevisionsCommandData.cs`
//! (`ForceRevisionCommandData`).

use super::command_data::{CommandData, CommandType, to_raw};
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::Result;
use serde::Serialize;
use serde_json::value::RawValue;

/// `ForceRevisionCreation`: creates a revision of a document now, even if revisions aren't
/// configured for its collection.
#[derive(Debug, Clone)]
pub struct ForceRevisionCommandData {
    id: String,
}

impl ForceRevisionCommandData {
    /// Port of `ForceRevisionCommandData(id)`.
    pub fn new(id: impl Into<String>) -> Self {
        Self { id: id.into() }
    }
}

impl CommandData for ForceRevisionCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.id)
    }

    fn command_type(&self) -> CommandType {
        CommandType::ForceRevisionCreation
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct Json<'a> {
            id: &'a str,
            #[serde(rename = "Type")]
            command_type: &'static str,
        }
        to_raw(&Json {
            id: &self.id,
            command_type: "ForceRevisionCreation",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_json_like_csharp() {
        assert_eq!(
            ForceRevisionCommandData::new("users/1")
                .to_json(&DocumentConventions::default())
                .unwrap()
                .get(),
            r#"{"Id":"users/1","Type":"ForceRevisionCreation"}"#
        );
    }
}
