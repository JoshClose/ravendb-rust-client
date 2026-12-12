//! Port of `Raven.Client/ServerWide/Tcp/TcpConnectionHeaderResponse.cs`.

use super::LicensedFeatures;
use crate::documents::indexes::server_enum;
use serde::{Deserialize, Serialize};

server_enum! {
    /// Port of `TcpConnectionStatus`: the server's answer to a connection header.
    pub enum TcpConnectionStatus {
        /// `Ok`: the version is accepted.
        Ok,
        /// `AuthorizationFailed`: the client certificate may not access the database.
        AuthorizationFailed,
        /// `TcpVersionMismatch`: the server proposes another version.
        TcpVersionMismatch,
        /// `InvalidNetworkTopology`.
        InvalidNetworkTopology,
    }
}

/// Port of `TcpConnectionHeaderResponse`: what the server answers to a
/// [`TcpConnectionHeaderMessage`](super::TcpConnectionHeaderMessage).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TcpConnectionHeaderResponse {
    /// Port of `Status`.
    #[serde(default)]
    pub status: TcpConnectionStatus,
    /// Port of `Message`: why the connection was refused.
    #[serde(default)]
    pub message: Option<String>,
    /// Port of `Version`: the accepted or proposed version.
    #[serde(default)]
    pub version: i32,
    /// Port of `LicensedFeatures`.
    #[serde(default)]
    pub licensed_features: Option<LicensedFeatures>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_server_responses() {
        let ok: TcpConnectionHeaderResponse = serde_json::from_str(
            r#"{"Status":"Ok","Message":null,"Version":53000,"LicensedFeatures":{"DataCompression":true}}"#,
        )
        .unwrap();
        assert_eq!(ok.status, TcpConnectionStatus::Ok);
        assert_eq!(ok.version, 53_000);
        assert!(ok.licensed_features.unwrap().data_compression);

        let mismatch: TcpConnectionHeaderResponse = serde_json::from_str(
            r#"{"Status":"TcpVersionMismatch","Version":51000,"Message":"x"}"#,
        )
        .unwrap();
        assert_eq!(mismatch.status, TcpConnectionStatus::TcpVersionMismatch);
        assert_eq!(mismatch.licensed_features, None);

        let newer: TcpConnectionHeaderResponse =
            serde_json::from_str(r#"{"Status":"Throttled","Version":1}"#).unwrap();
        assert_eq!(
            newer.status,
            TcpConnectionStatus::Unknown("Throttled".into())
        );
    }
}
