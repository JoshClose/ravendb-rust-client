//! Port of the internal message classes of
//! `Raven.Client/Documents/Subscriptions/SubscriptionWorkerOptions.cs`:
//! `SubscriptionConnectionClientMessage` and `SubscriptionConnectionServerMessage`.

use crate::documents::indexes::server_enum;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;

server_enum! {
    /// Port of `SubscriptionConnectionClientMessage.MessageType`.
    pub enum ClientMessageType {
        /// `None`.
        None,
        /// `Acknowledge`: the batch was processed.
        Acknowledge,
        /// `DisposedNotification`.
        DisposedNotification,
    }
}

/// Port of `SubscriptionConnectionClientMessage`, written as C# writes it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct ClientMessage {
    #[serde(rename = "Type")]
    pub(crate) message_type: ClientMessageType,
    pub(crate) change_vector: Option<String>,
}

server_enum! {
    /// Port of `SubscriptionConnectionServerMessage.MessageType`.
    pub enum ServerMessageType {
        /// `None`.
        None,
        /// `ConnectionStatus`.
        ConnectionStatus,
        /// `EndOfBatch`.
        EndOfBatch,
        /// `Data`: one document.
        Data,
        /// `Includes`: included documents.
        Includes,
        /// `CounterIncludes`.
        CounterIncludes,
        /// `TimeSeriesIncludes`.
        TimeSeriesIncludes,
        /// `Confirm`: the acknowledgment was applied.
        Confirm,
        /// `Error`.
        Error,
    }
}

server_enum! {
    /// Port of `SubscriptionConnectionServerMessage.ConnectionStatus`.
    pub enum ConnectionStatus {
        /// `None`.
        None,
        /// `Accepted`.
        Accepted,
        /// `InUse`.
        InUse,
        /// `Closed`.
        Closed,
        /// `NotFound`.
        NotFound,
        /// `Redirect`.
        Redirect,
        /// `ForbiddenReadOnly`.
        ForbiddenReadOnly,
        /// `Forbidden`.
        Forbidden,
        /// `Invalid`.
        Invalid,
        /// `ConcurrencyReconnect`.
        ConcurrencyReconnect,
    }
}

/// Port of `SubscriptionConnectionServerMessage`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct ServerMessage {
    #[serde(rename = "Type", default)]
    pub(crate) message_type: ServerMessageType,
    #[serde(default)]
    pub(crate) status: ConnectionStatus,
    #[serde(default)]
    pub(crate) data: Option<Value>,
    #[serde(default)]
    pub(crate) includes: Option<Map<String, Value>>,
    #[serde(default)]
    pub(crate) counter_includes: Option<Map<String, Value>>,
    #[serde(default)]
    pub(crate) included_counter_names: Option<HashMap<String, Vec<String>>>,
    #[serde(default)]
    pub(crate) time_series_includes: Option<Map<String, Value>>,
    #[serde(default)]
    pub(crate) exception: Option<String>,
    #[serde(default)]
    pub(crate) message: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledgments_are_written_like_csharp() {
        let ack = ClientMessage {
            message_type: ClientMessageType::Acknowledge,
            change_vector: Some("A:1-x".into()),
        };
        assert_eq!(
            serde_json::to_string(&ack).unwrap(),
            r#"{"Type":"Acknowledge","ChangeVector":"A:1-x"}"#
        );
    }

    #[test]
    fn reads_server_messages() {
        let message: ServerMessage = serde_json::from_str(
            r#"{"Type":"ConnectionStatus","Status":"Redirect","Data":{"RedirectedTag":"B"},"Exception":null,"Message":"m"}"#,
        )
        .unwrap();
        assert_eq!(message.message_type, ServerMessageType::ConnectionStatus);
        assert_eq!(message.status, ConnectionStatus::Redirect);
        assert_eq!(message.data.unwrap()["RedirectedTag"], "B");

        let data: ServerMessage =
            serde_json::from_str(r#"{"Type":"Data","Data":{"@metadata":{"@id":"a"}}}"#).unwrap();
        assert_eq!(data.message_type, ServerMessageType::Data);
        assert_eq!(data.status, ConnectionStatus::None);

        let newer: ServerMessage = serde_json::from_str(r#"{"Type":"Heartbeat2"}"#).unwrap();
        assert_eq!(
            newer.message_type,
            ServerMessageType::Unknown("Heartbeat2".into())
        );
    }
}
