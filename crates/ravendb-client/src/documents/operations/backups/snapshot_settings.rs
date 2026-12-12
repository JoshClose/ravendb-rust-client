//! Port of `Raven.Client/Documents/Operations/Backups/SnapshotSettings.cs`, with the enums it
//! uses: `Sparrow.Backups.SnapshotBackupCompressionAlgorithm` and .NET's
//! `System.IO.Compression.CompressionLevel`.

use crate::util::macros::server_enum;
use serde::{Deserialize, Serialize};

server_enum! {
    /// Port of `Sparrow.Backups.SnapshotBackupCompressionAlgorithm`.
    pub enum SnapshotBackupCompressionAlgorithm {
        /// `Zstd`.
        Zstd,
        /// `Deflate`.
        Deflate,
    }
}

server_enum! {
    /// Port of .NET's `System.IO.Compression.CompressionLevel`.
    pub enum CompressionLevel {
        /// `Optimal`: balance speed and size.
        Optimal,
        /// `Fastest`.
        Fastest,
        /// `NoCompression`.
        NoCompression,
        /// `SmallestSize`.
        SmallestSize,
    }
}

/// Port of `SnapshotSettings`: how a snapshot backup is compressed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SnapshotSettings {
    /// Port of `CompressionAlgorithm` (the server's default when `None`).
    #[serde(default)]
    pub compression_algorithm: Option<SnapshotBackupCompressionAlgorithm>,
    /// Port of `CompressionLevel`.
    #[serde(default)]
    pub compression_level: CompressionLevel,
    /// Port of `ExcludeIndexes`: leave the index files out of the snapshot.
    #[serde(default)]
    pub exclude_indexes: bool,
}
