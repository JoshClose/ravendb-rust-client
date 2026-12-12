//! Port of `Raven.Client/Documents/Identity/HiLoResult.cs`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// The range [`NextHiLoCommand`](crate::documents::commands::NextHiLoCommand) reserved
/// (C#'s `HiLoResult`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct HiLoResult {
    /// The id prefix, such as `users/`.
    pub prefix: Option<String>,
    /// The first number of the range.
    pub low: i64,
    /// The last number of the range.
    pub high: i64,
    /// The size of the range.
    pub last_size: i64,
    /// The tag of the node that reserved the range; ids end with it (`users/1-A`).
    pub server_tag: Option<String>,
    /// When the range was reserved.
    #[serde(with = "crate::serde::date_time")]
    pub last_range_at: DateTime<Utc>,
}

/// The `Raven/Hilo/{tag}` document in which the server keeps the highest reserved number of
/// a tag (C#'s `HiloDocument`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct HiloDocument {
    /// The highest number reserved so far.
    pub max: i64,
}

impl HiloDocument {
    /// A document with this maximum.
    pub fn new(max: i64) -> Self {
        Self { max }
    }
}
