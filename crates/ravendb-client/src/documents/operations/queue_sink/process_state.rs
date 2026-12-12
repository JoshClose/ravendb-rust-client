//! Port of `Raven.Client/Documents/Operations/QueueSink/QueueSinkProcessState.cs`.

use serde::{Deserialize, Serialize};

/// Port of `QueueSinkProcessState`: which node runs a script of a queue sink, as the cluster
/// stores it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct QueueSinkProcessState {
    /// Port of `ConfigurationName`: the queue sink task.
    #[serde(default)]
    pub configuration_name: Option<String>,
    /// Port of `ScriptName`.
    #[serde(default)]
    pub script_name: Option<String>,
    /// Port of `NodeTag`.
    #[serde(default)]
    pub node_tag: Option<String>,
}

impl QueueSinkProcessState {
    /// Port of `GenerateItemName`: the cluster key of a script's state.
    pub fn generate_item_name(
        database_name: &str,
        configuration_name: &str,
        transformation_name: &str,
    ) -> String {
        format!(
            "values/{database_name}/queuesink/{}/{}",
            configuration_name.to_lowercase(),
            transformation_name.to_lowercase()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_cluster_item() {
        assert_eq!(
            QueueSinkProcessState::generate_item_name("Db", "Sink", "Users"),
            "values/Db/queuesink/sink/users"
        );
    }
}
