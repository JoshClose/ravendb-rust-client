//! Port of `Raven.Client/Http/HttpCompressionAlgorithm.cs`.
//!
//! The C# client is built with `FEATURE_ZSTD_SUPPORT` and without `FEATURE_BROTLI_SUPPORT`,
//! so the algorithms are gzip and zstd.

/// The algorithm used to compress request bodies (and requested for responses) when
/// `use_http_compression` is on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HttpCompressionAlgorithm {
    /// gzip (the default).
    #[default]
    Gzip,
    /// Zstandard.
    Zstd,
}
