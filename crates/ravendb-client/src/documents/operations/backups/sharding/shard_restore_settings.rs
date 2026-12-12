//! Port of `Raven.Client/Documents/Operations/Backups/Sharding/ShardRestoreSettings.cs`
//! (`ShardedRestoreSettings` and `SingleShardRestoreSetting`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Port of `ShardedRestoreSettings`: where the backup of each shard is, to restore a sharded
/// database.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ShardedRestoreSettings {
    /// Port of `Shards`: by shard number (written in ascending order).
    #[serde(default)]
    pub shards: Option<BTreeMap<i32, SingleShardRestoreSetting>>,
}

impl ShardedRestoreSettings {
    /// Settings for the given shards.
    pub fn new(shards: impl IntoIterator<Item = SingleShardRestoreSetting>) -> Self {
        Self {
            shards: Some(
                shards
                    .into_iter()
                    .map(|shard| (shard.shard_number, shard))
                    .collect(),
            ),
        }
    }
}

/// Port of `SingleShardRestoreSetting`: the backup of one shard.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SingleShardRestoreSetting {
    /// Port of `ShardNumber`.
    #[serde(default)]
    pub shard_number: i32,
    /// Port of `NodeTag`: the node to restore the shard on.
    #[serde(default)]
    pub node_tag: Option<String>,
    /// Port of `FolderName`: the shard's backup folder.
    #[serde(default)]
    pub folder_name: Option<String>,
    /// Port of `LastFileNameToRestore`.
    #[serde(default)]
    pub last_file_name_to_restore: Option<String>,
}

impl SingleShardRestoreSetting {
    /// The backup of shard `shard_number` in `folder_name`, restored on `node_tag`.
    pub fn new(
        shard_number: i32,
        node_tag: impl Into<String>,
        folder_name: impl Into<String>,
    ) -> Self {
        Self {
            shard_number,
            node_tag: Some(node_tag.into()),
            folder_name: Some(folder_name.into()),
            last_file_name_to_restore: None,
        }
    }
}
