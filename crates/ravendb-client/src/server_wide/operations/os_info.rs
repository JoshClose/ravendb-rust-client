//! Port of `Raven.Client/ServerWide/Operations/OsInfo.cs` (with `OSType`).

use crate::util::macros::server_enum;
use serde::{Deserialize, Serialize};

server_enum! {
    /// Port of `OSType`.
    pub enum OsType {
        /// `Windows`.
        Windows,
        /// `Linux`.
        Linux,
        /// `MacOS`.
        MacOS,
    }
}

/// Port of `OsInfo`: the operating system of a server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OsInfo {
    /// Port of `Type`.
    #[serde(default)]
    pub r#type: OsType,
    /// Port of `FullName`.
    #[serde(default)]
    pub full_name: Option<String>,
    /// Port of `Version`.
    #[serde(default)]
    pub version: Option<String>,
    /// Port of `BuildVersion`.
    #[serde(default)]
    pub build_version: Option<String>,
    /// Port of `Is64Bit`.
    #[serde(default)]
    pub is_64_bit: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let json = r#"{"Type":"Linux","FullName":"Ubuntu 22.04","Version":"22.04","BuildVersion":"5.15","Is64Bit":true}"#;
        let info: OsInfo = serde_json::from_str(json).unwrap();
        assert_eq!(info.r#type, OsType::Linux);
        assert!(info.is_64_bit);
        assert_eq!(serde_json::to_string(&info).unwrap(), json);
    }
}
