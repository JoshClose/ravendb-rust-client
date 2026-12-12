//! Port of `Raven.Client/ServerWide/Tcp/LicensedFeatures.cs`.

use serde::{Deserialize, Serialize};

/// Port of `LicensedFeatures`: the features of a TCP connection that depend on the license.
/// The client sends what it would like to use; the server answers with what its license
/// allows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct LicensedFeatures {
    /// Port of `DataCompression`: zstd compression of the connection.
    #[serde(default)]
    pub data_compression: bool,
}

impl LicensedFeatures {
    /// Licensed features with data compression on or off.
    pub fn new(data_compression: bool) -> Self {
        Self { data_compression }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_matches_csharp() {
        assert_eq!(
            serde_json::to_string(&LicensedFeatures::new(true)).unwrap(),
            r#"{"DataCompression":true}"#
        );
        let parsed: LicensedFeatures = serde_json::from_str(r#"{"Other":1}"#).unwrap();
        assert!(!parsed.data_compression);
    }
}
