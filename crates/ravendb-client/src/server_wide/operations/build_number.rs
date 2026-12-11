//! Port of `Raven.Client/ServerWide/Operations/BuildNumber.cs`.

use serde::{Deserialize, Serialize};

/// A server build.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct BuildNumber {
    /// The product version, such as `6.2`.
    #[serde(default)]
    pub product_version: Option<String>,
    /// The build number, such as `62024`.
    #[serde(default)]
    pub build_version: i32,
    /// The source commit.
    #[serde(default)]
    pub commit_hash: Option<String>,
    /// The full version, such as `6.2.24`.
    #[serde(default)]
    pub full_version: Option<String>,
    /// The assembly version.
    #[serde(default)]
    pub assembly_version: Option<String>,
}
