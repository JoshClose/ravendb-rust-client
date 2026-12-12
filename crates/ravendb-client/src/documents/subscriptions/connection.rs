//! The subscription side of the TCP negotiation: `AbstractSubscriptionWorker`'s
//! `NegotiateProtocolVersionForSubscriptionAsync`, `ReadServerResponseAndGetVersionAsync` and
//! `SendDropMessageAsync`.

use crate::exceptions::{Error, Result};
use crate::server_wide::commands::TcpConnectionInfo;
use crate::server_wide::tcp::negotiation::{
    NegotiationTransport, OUT_OF_RANGE_STATUS, TcpNegotiateParameters, negotiate_protocol_version,
};
use crate::server_wide::tcp::{
    DROP_BASE_LINE, LicensedFeatures, NegotiationResponse, OperationTypes,
    SUBSCRIPTION_TCP_VERSION, SupportedFeatures, TcpConnectionHeaderMessage,
    TcpConnectionHeaderResponse, TcpConnectionStatus,
};
use crate::util::tcp_json_stream::JsonStream;
use crate::util::tcp_utils::Negotiator;
use serde::Serialize;
use std::future::Future;

/// Port of `NegotiateProtocolVersionForSubscriptionAsync`.
pub(crate) struct SubscriptionNegotiator<'a> {
    pub(crate) database: &'a str,
    /// `SubscriptionTcpVersion ?? TcpConnectionHeaderMessage.SubscriptionTcpVersion`.
    pub(crate) version: i32,
    /// `CurrentNodeTag`.
    pub(crate) destination_node_tag: Option<String>,
    /// `ShouldUseCompression()`.
    pub(crate) compression: bool,
}

impl Negotiator for SubscriptionNegotiator<'_> {
    fn negotiate<'a>(
        &'a mut self,
        url: &'a str,
        info: &'a TcpConnectionInfo,
        stream: &'a mut JsonStream,
    ) -> impl Future<Output = Result<SupportedFeatures>> + Send + 'a {
        async move {
            let parameters = TcpNegotiateParameters {
                operation: OperationTypes::Subscription,
                authorize_info: None,
                version: self.version,
                database: Some(self.database.to_owned()),
                source_node_tag: None,
                destination_node_tag: self.destination_node_tag.clone(),
                destination_url: url.to_owned(),
                destination_server_id: info.server_id.clone(),
                licensed_features: Some(LicensedFeatures::new(self.compression)),
            };
            let mut transport = SubscriptionTransport {
                stream,
                database: self.database,
            };
            negotiate_protocol_version(&mut transport, &parameters).await
        }
    }
}

struct SubscriptionTransport<'a> {
    stream: &'a mut JsonStream,
    database: &'a str,
}

/// Port of the message `SendDropMessageAsync` writes (a `DynamicJsonValue`, in this order).
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct DropMessage<'a> {
    database_name: &'a str,
    operation: OperationTypes,
    operation_version: i32,
    info: String,
}

impl NegotiationTransport for SubscriptionTransport<'_> {
    async fn send_header(&mut self, header: &TcpConnectionHeaderMessage) -> Result<()> {
        self.stream.write(header).await
    }

    /// Port of `ReadServerResponseAndGetVersionAsync`.
    async fn read_response_and_get_version(
        &mut self,
        destination_url: &str,
    ) -> Result<NegotiationResponse> {
        let reply: TcpConnectionHeaderResponse = self.stream.read().await?;
        let message = reply.message.clone().unwrap_or_default();
        let database = self.database;
        match reply.status {
            TcpConnectionStatus::AuthorizationFailed => Err(Error::Authorization {
                message: format!("Cannot access database {database} because {message}"),
            }),
            TcpConnectionStatus::TcpVersionMismatch if reply.version == OUT_OF_RANGE_STATUS => {
                // Kindly request the server to drop the connection.
                self.stream
                    .write(&DropMessage {
                        database_name: database,
                        operation: OperationTypes::Drop,
                        operation_version: DROP_BASE_LINE,
                        info: format!(
                            "Couldn't agree on subscription TCP version ours:{SUBSCRIPTION_TCP_VERSION} theirs:{}",
                            reply.version
                        ),
                    })
                    .await?;
                Err(Error::invalid_operation(format!(
                    "Can't connect to database {database} because: {message}"
                )))
            }
            TcpConnectionStatus::InvalidNetworkTopology => Err(Error::InvalidNetworkTopology {
                message: format!("Failed to connect to url {destination_url} because: {message}"),
            }),
            _ => Ok(NegotiationResponse::new(
                reply.version,
                reply.licensed_features,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use tokio::io::duplex;

    fn streams() -> (JsonStream, JsonStream) {
        let (a, b) = duplex(4096);
        (
            JsonStream::new(Box::new(a), "tcp://client", None),
            JsonStream::new(Box::new(b), "tcp://server", None),
        )
    }

    async fn negotiate(
        answers: Vec<Value>,
        compression: bool,
    ) -> (Result<SupportedFeatures>, Vec<Value>) {
        let (mut client, mut server) = streams();
        let server = tokio::spawn(async move {
            let mut received = Vec::new();
            for answer in answers {
                received.push(server.read::<Value>().await.unwrap());
                server.write(&answer).await.unwrap();
            }
            // The drop message, if any.
            if let Ok(Ok(extra)) = tokio::time::timeout(
                std::time::Duration::from_millis(200),
                server.read::<Value>(),
            )
            .await
            {
                received.push(extra);
            }
            received
        });
        let info = TcpConnectionInfo {
            server_id: Some("server-id".into()),
            ..TcpConnectionInfo::default()
        };
        let mut negotiator = SubscriptionNegotiator {
            database: "db",
            version: SUBSCRIPTION_TCP_VERSION,
            destination_node_tag: Some("A".into()),
            compression,
        };
        let result = negotiator
            .negotiate("tcp://server:1", &info, &mut client)
            .await;
        drop(client);
        (result, server.await.unwrap())
    }

    #[tokio::test]
    async fn sends_the_csharp_header_and_reads_the_features() {
        let (result, received) = negotiate(
            vec![json!({"Status": "Ok", "Version": 53000, "LicensedFeatures": {"DataCompression": true}})],
            true,
        )
        .await;
        let features = result.unwrap();
        assert!(features.data_compression);
        assert_eq!(
            received[0],
            json!({"DatabaseName": "db", "Operation": "Subscription", "SourceNodeTag": null,
                   "OperationVersion": 53000, "AuthorizeInfo": null, "ServerId": "server-id",
                   "LicensedFeatures": {"DataCompression": true}})
        );
    }

    #[tokio::test]
    async fn falls_back_to_an_older_version() {
        let (result, received) = negotiate(
            vec![
                json!({"Status": "TcpVersionMismatch", "Version": 51000}),
                json!({"Status": "Ok", "Version": 51000}),
            ],
            true,
        )
        .await;
        let features = result.unwrap();
        assert!(!features.data_compression);
        assert_eq!(received[1]["OperationVersion"], 51000);
    }

    #[tokio::test]
    async fn maps_refusals_to_csharp_errors() {
        let (result, _) = negotiate(
            vec![json!({"Status": "AuthorizationFailed", "Message": "no access"})],
            false,
        )
        .await;
        let error = result.unwrap_err();
        assert!(matches!(error, Error::Authorization { .. }));
        assert_eq!(
            error.to_string(),
            "Cannot access database db because no access"
        );

        let (result, _) = negotiate(
            vec![json!({"Status": "InvalidNetworkTopology", "Message": "bad"})],
            false,
        )
        .await;
        assert_eq!(
            result.unwrap_err().to_string(),
            "Failed to connect to url tcp://server:1 because: bad"
        );

        let (result, received) = negotiate(
            vec![json!({"Status": "TcpVersionMismatch", "Version": -1, "Message": "too old"})],
            false,
        )
        .await;
        assert_eq!(
            result.unwrap_err().to_string(),
            "Can't connect to database db because: too old"
        );
        assert_eq!(
            received[1],
            json!({"DatabaseName": "db", "Operation": "Drop", "OperationVersion": -2,
                   "Info": "Couldn't agree on subscription TCP version ours:53000 theirs:-1"})
        );
    }
}
