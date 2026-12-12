//! Port of `Raven.Client/Documents/BulkInsert/BulkInsertOptions.cs`, with .NET's
//! `System.IO.Compression.CompressionLevel` as [`CompressionLevel`].

use std::time::Duration;

/// Port of .NET's `System.IO.Compression.CompressionLevel`: how much a bulk insert compresses
/// its request body.
///
/// The algorithm is the conventions' `http_compression_algorithm` (zstd by default in
/// RavenDB 7.2, or gzip), as in C#.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CompressionLevel {
    /// No compression.
    NoCompression,
    /// A balance between speed and size (zlib level 6, zstd's default level).
    Optimal,
    /// The fastest compression (zlib level 1, zstd level 1): the default since RavenDB 7.2
    /// (C#'s `BulkInsertOptions.DefaultCompressionLevel`).
    #[default]
    Fastest,
    /// The smallest output (zlib level 9, zstd level 22).
    SmallestSize,
}

/// Port of `BulkInsertOptions`: options for
/// [`DocumentStore::bulk_insert_with`](crate::DocumentStore::bulk_insert_with).
///
/// ```
/// use ravendb_client::documents::bulk_insert::{BulkInsertOptions, CompressionLevel};
///
/// let options = BulkInsertOptions::new()
///     .with_compression_level(CompressionLevel::Fastest)
///     .with_skip_overwrite_if_unchanged(true);
/// assert_eq!(options.compression_level, CompressionLevel::Fastest);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct BulkInsertOptions {
    /// Port of `CompressionLevel`: how much the request body is compressed
    /// ([`CompressionLevel::Fastest`] by default).
    pub compression_level: CompressionLevel,
    /// Port of `SkipOverwriteIfUnchanged`: the server doesn't overwrite a document with
    /// exactly the same content and metadata.
    pub skip_overwrite_if_unchanged: bool,
    /// Port of `ForTestingPurposes.OverrideHeartbeatCheckInterval`.
    pub(crate) heartbeat_check_interval: Option<Duration>,
}

impl BulkInsertOptions {
    /// The default options: the fastest compression, documents always overwritten.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`compression_level`](Self::compression_level).
    pub fn with_compression_level(mut self, compression_level: CompressionLevel) -> Self {
        self.compression_level = compression_level;
        self
    }

    /// Sets [`skip_overwrite_if_unchanged`](Self::skip_overwrite_if_unchanged).
    pub fn with_skip_overwrite_if_unchanged(mut self, skip: bool) -> Self {
        self.skip_overwrite_if_unchanged = skip;
        self
    }

    /// Port of `ForTestingPurposes.OverrideHeartbeatCheckInterval`: replaces the server's read
    /// timeout (2 minutes) that the heartbeat is based on. Every quarter of it (30 seconds by
    /// default), a bulk insert that sent nothing for that long sends a heartbeat. For tests
    /// only.
    #[doc(hidden)]
    pub fn with_heartbeat_check_interval_for_tests(mut self, interval: Duration) -> Self {
        self.heartbeat_check_interval = Some(interval);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_csharp() {
        let options = BulkInsertOptions::new();
        assert_eq!(options.compression_level, CompressionLevel::Fastest);
        assert!(!options.skip_overwrite_if_unchanged);
        assert_eq!(options.heartbeat_check_interval, None);
    }

    #[test]
    fn setters_set() {
        let options = BulkInsertOptions::new()
            .with_compression_level(CompressionLevel::SmallestSize)
            .with_skip_overwrite_if_unchanged(true)
            .with_heartbeat_check_interval_for_tests(Duration::from_millis(80));
        assert_eq!(options.compression_level, CompressionLevel::SmallestSize);
        assert!(options.skip_overwrite_if_unchanged);
        assert_eq!(
            options.heartbeat_check_interval,
            Some(Duration::from_millis(80))
        );
    }
}
