//! Port of `Raven.Client/Documents/Operations/ResultsResponse.cs`: the `{"Results":[…]}`
//! responses. The named responses (`GetIndexNamesResponse`, `PutIndexesResponse`,
//! `GetIndexesResponse`, `GetIndexStatisticsResponse`, `GetCertificatesResponse`,
//! `GetCertificatesMetadataResponse`, `GetServerWideBackupConfigurationsResponse`,
//! `GetServerWideExternalReplicationsResponse`) are `ResultsResponse<T>` of their area's
//! type.

use serde::Deserialize;

/// Port of `ResultsResponse<T>`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[allow(dead_code)] // The areas read their responses with their own types; this is the port.
pub(crate) struct ResultsResponse<T> {
    /// Port of `Results`.
    #[serde(default = "Vec::new")]
    pub(crate) results: Vec<T>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_results() {
        let response: ResultsResponse<String> =
            serde_json::from_str(r#"{"Results":["a","b"]}"#).unwrap();
        assert_eq!(response.results, ["a", "b"]);
        let empty: ResultsResponse<String> = serde_json::from_str("{}").unwrap();
        assert!(empty.results.is_empty());
    }
}
