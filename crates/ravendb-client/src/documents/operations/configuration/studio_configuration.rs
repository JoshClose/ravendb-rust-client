//! Port of `Raven.Client/Documents/Operations/Configuration/StudioConfiguration.cs`.

use serde::{Deserialize, Serialize};
use std::fmt;

/// The RavenDB Studio settings of a database (C#'s `StudioConfiguration`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct StudioConfiguration {
    /// Whether the configuration is disabled.
    #[serde(default)]
    pub disabled: bool,
    /// Whether the Studio refrains from creating auto indexes.
    #[serde(default)]
    pub disable_auto_index_creation: bool,
    /// The environment the Studio shows.
    #[serde(default)]
    pub environment: StudioEnvironment,
}

/// Port of `StudioConfiguration.StudioEnvironment`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum StudioEnvironment {
    /// `None`.
    #[default]
    None,
    /// `Development`.
    Development,
    /// `Testing`.
    Testing,
    /// `Production`.
    Production,
    /// A value this client version doesn't know.
    Unknown(String),
}

impl From<String> for StudioEnvironment {
    fn from(value: String) -> Self {
        match value.as_str() {
            "None" => Self::None,
            "Development" => Self::Development,
            "Testing" => Self::Testing,
            "Production" => Self::Production,
            _ => Self::Unknown(value),
        }
    }
}

impl From<StudioEnvironment> for String {
    fn from(value: StudioEnvironment) -> Self {
        value.to_string()
    }
}

impl fmt::Display for StudioEnvironment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::None => "None",
            Self::Development => "Development",
            Self::Testing => "Testing",
            Self::Production => "Production",
            Self::Unknown(value) => value,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let configuration: StudioConfiguration = serde_json::from_str(
            r#"{"Disabled":false,"DisableAutoIndexCreation":true,"Environment":"Production"}"#,
        )
        .unwrap();
        assert!(configuration.disable_auto_index_creation);
        assert_eq!(configuration.environment, StudioEnvironment::Production);
        assert_eq!(
            serde_json::to_value(&configuration).unwrap()["Environment"],
            "Production"
        );
        let environment: StudioEnvironment = serde_json::from_str("\"Staging\"").unwrap();
        assert_eq!(environment, StudioEnvironment::Unknown("Staging".into()));
    }
}
