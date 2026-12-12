//! Port of `Raven.Client.Documents.Smuggler`: exporting and importing a database's data
//! (`.ravendbdump` files).
//!
//! [`DocumentStore::smuggler`](crate::DocumentStore::smuggler) returns a
//! [`DatabaseSmuggler`]. Exports go to a file, a writer or straight into another database;
//! imports read a file, a reader or a stream. Each returns a [`SmugglerOperation`] whose
//! result is a [`SmugglerResult`].
//!
//! | C# | Rust |
//! |---|---|
//! | `DatabaseSmuggler` | [`DatabaseSmuggler`], with [`SmugglerOperation`] for the `Operation` it returns |
//! | `DatabaseSmugglerOptions`, `DatabaseSmugglerExportOptions`, `DatabaseSmugglerImportOptions`, `ExportCompressionAlgorithm` | [`DatabaseSmugglerOptions`], [`DatabaseSmugglerExportOptions`], [`DatabaseSmugglerImportOptions`], [`ExportCompressionAlgorithm`] |
//! | `DatabaseItemType`, `DatabaseRecordItemType` | [`DatabaseItemType`], [`DatabaseRecordItemType`] |
//! | `SmugglerResult`, `SmugglerResult.SmugglerProgress`, `SmugglerProgressBase` and its `Counts` classes | [`SmugglerResult`], [`SmugglerProgress`], [`Counts`], … |
//! | `ShardedSmugglerResult`, `ShardNodeSmugglerResult`, `ShardedSmugglerProgress` | [`ShardedSmugglerResult`], [`ShardNodeSmugglerResult`], [`ShardedSmugglerProgress`] |
//! | `OfflineMigrationResult`, `OfflineMigrationProgress` | [`OfflineMigrationResult`], [`OfflineMigrationProgress`] |
//! | `BackupUtils`, `PeriodicBackupFileExtensionComparer` | crate-private, behind [`DatabaseSmuggler::import_incremental`] |

mod backup_utils;
mod database_item_type;
mod database_smuggler;
mod options;
mod result;

pub use database_item_type::{DatabaseItemType, DatabaseRecordItemType};
pub use database_smuggler::{DatabaseSmuggler, SmugglerOperation};
pub use options::{
    DEFAULT_OPERATE_ON_DATABASE_RECORD_TYPES, DEFAULT_OPERATE_ON_TYPES,
    DatabaseSmugglerExportOptions, DatabaseSmugglerImportOptions, DatabaseSmugglerOptions,
    ExportCompressionAlgorithm,
};
pub use result::{
    Counts, CountsWithLastEtag, CountsWithLastEtagAndAttachments,
    CountsWithSkippedCountAndLastEtag, CountsWithSkippedCountAndLastEtagAndAttachments,
    DatabaseRecordProgress, FileCounts, OfflineMigrationProgress, OfflineMigrationResult,
    ShardNodeSmugglerResult, ShardedSmugglerProgress, ShardedSmugglerResult, SmugglerProgress,
    SmugglerResult,
};
