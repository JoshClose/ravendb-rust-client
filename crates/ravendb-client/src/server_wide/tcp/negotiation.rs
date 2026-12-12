//! Port of `Raven.Client/ServerWide/Tcp/TcpNegotiation.cs` (`NegotiateProtocolVersionAsync`,
//! `SendTcpVersionInfoAsync`, `AsyncTcpNegotiateParameters`).
//!
//! The negotiation is generic over [`NegotiationTransport`], which writes JSON messages and
//! reads the server's answers: C#'s `ReadResponseAndGetVersionCallbackAsync` delegate is the
//! transport's [`read_response_and_get_version`](NegotiationTransport::read_response_and_get_version).

use super::{
    AuthorizationInfo, DROP_BASE_LINE, LicensedFeatures, NegotiationResponse, OperationTypes,
    SupportedFeatures, SupportedStatus, TcpConnectionHeaderMessage, operation_version_supported,
    supported_features_for,
};
use crate::exceptions::{Error, Result};
use std::future::Future;

/// Port of `TcpNegotiation.OutOfRangeStatus`.
pub(crate) const OUT_OF_RANGE_STATUS: i32 = -1;
/// Port of `TcpNegotiation.DropStatus`.
pub(crate) const DROP_STATUS: i32 = -2;

/// Port of `AbstractTcpNegotiateParameters` and `AsyncTcpNegotiateParameters`.
#[derive(Debug, Clone)]
pub(crate) struct TcpNegotiateParameters {
    pub(crate) operation: OperationTypes,
    pub(crate) authorize_info: Option<AuthorizationInfo>,
    pub(crate) version: i32,
    pub(crate) database: Option<String>,
    pub(crate) source_node_tag: Option<String>,
    pub(crate) destination_node_tag: Option<String>,
    pub(crate) destination_url: String,
    pub(crate) destination_server_id: Option<String>,
    pub(crate) licensed_features: Option<LicensedFeatures>,
}

/// The connection a negotiation runs on.
pub(crate) trait NegotiationTransport: Send {
    /// Writes a header and flushes it.
    fn send_header(
        &mut self,
        header: &TcpConnectionHeaderMessage,
    ) -> impl Future<Output = Result<()>> + Send;

    /// Port of `ReadResponseAndGetVersionCallbackAsync`: reads the server's
    /// `TcpConnectionHeaderResponse` and returns the version it holds. Fails for `Drop`,
    /// `None`, refused authorization and an invalid topology; returns the version for a
    /// `TcpVersionMismatch`.
    fn read_response_and_get_version(
        &mut self,
        destination_url: &str,
    ) -> impl Future<Output = Result<NegotiationResponse>> + Send;
}

/// Port of `NegotiateProtocolVersionAsync`: offers versions until the server accepts one,
/// and returns what that version supports. Data compression stays on only if the server's
/// license allows it.
pub(crate) async fn negotiate_protocol_version<T: NegotiationTransport>(
    transport: &mut T,
    parameters: &TcpNegotiateParameters,
) -> Result<SupportedFeatures> {
    tracing::debug!(
        operation = %parameters.operation,
        destination = parameters
            .destination_node_tag
            .as_deref()
            .unwrap_or(&parameters.destination_url),
        "start TCP negotiation"
    );
    let mut current = parameters.version;
    let data_compression = loop {
        send_tcp_version_info(transport, parameters, current).await?;
        let response = transport
            .read_response_and_get_version(&parameters.destination_url)
            .await?;
        let version = response.version;
        let data_compression = response
            .licensed_features
            .is_some_and(|features| features.data_compression);
        tracing::debug!(
            operation = %parameters.operation,
            version,
            "read the TCP negotiation response"
        );
        if version == current {
            break data_compression;
        }
        // In this case we usually throw internally but for completeness we better handle it.
        if version == DROP_STATUS {
            return supported_features_for(&OperationTypes::Drop, DROP_BASE_LINE);
        }
        let (status, next) = operation_version_supported(&parameters.operation, version)?;
        current = next;
        if status == SupportedStatus::OutOfRange {
            send_tcp_version_info(transport, parameters, OUT_OF_RANGE_STATUS).await?;
            return Err(Error::invalid_argument(format!(
                "The {} version {} is out of range, our lowest version is {current}",
                parameters.operation, parameters.version
            )));
        }
        tracing::debug!(
            operation = %parameters.operation,
            version,
            next = current,
            "the server proposed another TCP version"
        );
    };
    let mut features = supported_features_for(&parameters.operation, current)?;
    features.data_compression &= data_compression;
    Ok(features)
}

/// Port of `SendTcpVersionInfoAsync`.
async fn send_tcp_version_info<T: NegotiationTransport>(
    transport: &mut T,
    parameters: &TcpNegotiateParameters,
    current_version: i32,
) -> Result<()> {
    let header = TcpConnectionHeaderMessage {
        database_name: parameters.database.clone(),
        operation: parameters.operation.clone(),
        source_node_tag: parameters.source_node_tag.clone(),
        operation_version: current_version,
        authorize_info: parameters.authorize_info.clone(),
        server_id: parameters.destination_server_id.clone(),
        licensed_features: parameters.licensed_features,
        info: None,
    };
    transport.send_header(&header).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Answers with scripted versions and records the offered ones.
    struct Scripted {
        answers: VecDeque<NegotiationResponse>,
        offered: Vec<i32>,
    }

    impl NegotiationTransport for Scripted {
        async fn send_header(&mut self, header: &TcpConnectionHeaderMessage) -> Result<()> {
            self.offered.push(header.operation_version);
            Ok(())
        }

        async fn read_response_and_get_version(&mut self, _: &str) -> Result<NegotiationResponse> {
            Ok(self.answers.pop_front().expect("an answer"))
        }
    }

    fn parameters(compression: bool) -> TcpNegotiateParameters {
        TcpNegotiateParameters {
            operation: OperationTypes::Subscription,
            authorize_info: None,
            version: 53_000,
            database: Some("db".into()),
            source_node_tag: None,
            destination_node_tag: None,
            destination_url: "tcp://a:1".into(),
            destination_server_id: None,
            licensed_features: Some(LicensedFeatures::new(compression)),
        }
    }

    fn answer(version: i32, compression: bool) -> NegotiationResponse {
        NegotiationResponse::new(version, Some(LicensedFeatures::new(compression)))
    }

    #[tokio::test]
    async fn accepts_the_first_version() {
        let mut transport = Scripted {
            answers: [answer(53_000, true)].into(),
            offered: Vec::new(),
        };
        let features = negotiate_protocol_version(&mut transport, &parameters(true))
            .await
            .unwrap();
        assert_eq!(transport.offered, [53_000]);
        assert_eq!(features.protocol_version, 53_000);
        assert!(features.data_compression);
    }

    #[tokio::test]
    async fn compression_needs_the_server_license() {
        let mut transport = Scripted {
            answers: [answer(53_000, false)].into(),
            offered: Vec::new(),
        };
        let features = negotiate_protocol_version(&mut transport, &parameters(true))
            .await
            .unwrap();
        assert!(!features.data_compression);
    }

    #[tokio::test]
    async fn walks_down_to_an_older_server() {
        // An older server proposes 45000: we offer the next lower version we know (41400),
        // which it accepts.
        let mut transport = Scripted {
            answers: [answer(45_000, false), answer(41_400, false)].into(),
            offered: Vec::new(),
        };
        let features = negotiate_protocol_version(&mut transport, &parameters(false))
            .await
            .unwrap();
        assert_eq!(transport.offered, [53_000, 41_400]);
        assert_eq!(features.protocol_version, 41_400);
        let subscription = features.subscription.unwrap();
        assert!(subscription.includes && !subscription.counter_includes);
    }

    #[tokio::test]
    async fn out_of_range_sends_the_status_and_fails() {
        let mut transport = Scripted {
            answers: [answer(10, false)].into(),
            offered: Vec::new(),
        };
        let error = negotiate_protocol_version(&mut transport, &parameters(false))
            .await
            .unwrap_err();
        assert_eq!(transport.offered, [53_000, OUT_OF_RANGE_STATUS]);
        assert_eq!(
            error.to_string(),
            "The Subscription version 53000 is out of range, our lowest version is 40"
        );
    }

    #[tokio::test]
    async fn a_drop_answer_returns_the_drop_features() {
        let mut transport = Scripted {
            answers: [answer(DROP_STATUS, false)].into(),
            offered: Vec::new(),
        };
        let features = negotiate_protocol_version(&mut transport, &parameters(false))
            .await
            .unwrap();
        assert_eq!(features.protocol_version, DROP_BASE_LINE);
        assert!(features.drop.is_some());
    }
}
