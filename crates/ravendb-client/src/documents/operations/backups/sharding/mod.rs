//! Port of `Raven.Client.Documents.Operations.Backups.Sharding`: backup status and restore
//! settings of sharded databases.

mod get_sharded_periodic_backup_status;
mod shard_restore_settings;

pub use get_sharded_periodic_backup_status::{
    GetShardedPeriodicBackupStatusCommand, GetShardedPeriodicBackupStatusOperation,
    GetShardedPeriodicBackupStatusOperationResult,
};
pub use shard_restore_settings::{ShardedRestoreSettings, SingleShardRestoreSetting};
