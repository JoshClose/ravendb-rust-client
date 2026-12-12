//! Port of `Raven.Client.Documents.DataArchival`. The archiving itself is configured with
//! [`ConfigureDataArchivalOperation`](crate::documents::operations::data_archival::ConfigureDataArchivalOperation).

use serde::{Deserialize, Serialize};
use std::fmt;

/// Port of `ArchivedDataProcessingBehavior`: whether indexes, queries and subscriptions
/// process archived documents.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum ArchivedDataProcessingBehavior {
    /// `ExcludeArchived`: skip archived documents.
    ExcludeArchived,
    /// `IncludeArchived`: process archived and other documents.
    IncludeArchived,
    /// `ArchivedOnly`: process archived documents only.
    ArchivedOnly,
    /// A value this client version doesn't know.
    Unknown(String),
}

impl ArchivedDataProcessingBehavior {
    /// The wire name.
    pub fn as_str(&self) -> &str {
        match self {
            ArchivedDataProcessingBehavior::ExcludeArchived => "ExcludeArchived",
            ArchivedDataProcessingBehavior::IncludeArchived => "IncludeArchived",
            ArchivedDataProcessingBehavior::ArchivedOnly => "ArchivedOnly",
            ArchivedDataProcessingBehavior::Unknown(value) => value,
        }
    }
}

impl From<String> for ArchivedDataProcessingBehavior {
    fn from(value: String) -> Self {
        match value.as_str() {
            "ExcludeArchived" => ArchivedDataProcessingBehavior::ExcludeArchived,
            "IncludeArchived" => ArchivedDataProcessingBehavior::IncludeArchived,
            "ArchivedOnly" => ArchivedDataProcessingBehavior::ArchivedOnly,
            _ => ArchivedDataProcessingBehavior::Unknown(value),
        }
    }
}

impl From<ArchivedDataProcessingBehavior> for String {
    fn from(value: ArchivedDataProcessingBehavior) -> Self {
        value.as_str().to_owned()
    }
}

impl fmt::Display for ArchivedDataProcessingBehavior {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_names() {
        for value in [
            ArchivedDataProcessingBehavior::ExcludeArchived,
            ArchivedDataProcessingBehavior::IncludeArchived,
            ArchivedDataProcessingBehavior::ArchivedOnly,
            ArchivedDataProcessingBehavior::Unknown("Later".into()),
        ] {
            let json = serde_json::to_string(&value).unwrap();
            assert_eq!(json, format!("\"{value}\""));
            assert_eq!(
                serde_json::from_str::<ArchivedDataProcessingBehavior>(&json).unwrap(),
                value
            );
        }
    }
}
