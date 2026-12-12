//! Port of `Raven.Client/ServerWide/Operations/Configuration/ServerWideStudioConfiguration.cs`.

use crate::documents::operations::configuration::StudioConfiguration;
use serde::{Deserialize, Serialize};
use std::ops::{Deref, DerefMut};

/// The Studio settings of the whole server (C#'s `ServerWideStudioConfiguration`, a
/// [`StudioConfiguration`] with a default replication factor). Derefs to the Studio
/// configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ServerWideStudioConfiguration {
    /// The Studio configuration.
    #[serde(flatten)]
    pub studio: StudioConfiguration,
    /// Port of `ReplicationFactor`: the replication factor the Studio offers for new
    /// databases.
    #[serde(default)]
    pub replication_factor: Option<i32>,
}

impl Deref for ServerWideStudioConfiguration {
    type Target = StudioConfiguration;

    fn deref(&self) -> &StudioConfiguration {
        &self.studio
    }
}

impl DerefMut for ServerWideStudioConfiguration {
    fn deref_mut(&mut self) -> &mut StudioConfiguration {
        &mut self.studio
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let json = r#"{"Disabled":false,"DisableAutoIndexCreation":true,"Environment":"Testing","ReplicationFactor":2}"#;
        let configuration: ServerWideStudioConfiguration = serde_json::from_str(json).unwrap();
        assert!(configuration.disable_auto_index_creation);
        assert_eq!(configuration.replication_factor, Some(2));
        assert_eq!(serde_json::to_string(&configuration).unwrap(), json);
    }
}
