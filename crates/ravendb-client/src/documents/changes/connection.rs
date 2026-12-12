//! Port of `AbstractDatabaseChanges.CreateClientWebSocket` and the `ConnectAsync` call in
//! `DoWork`: opens the Changes API's WebSocket (ADR-0008).
//!
//! C# uses a `ClientWebSocket` with the request executor's client certificate and server
//! certificate validation. Here the WebSocket is an HTTP/1.1 upgrade sent through reqwest, so
//! it uses exactly the TLS setup of the request executor's HTTP client (the same client
//! certificate, the same trusted CAs, the same root store), and `tokio-tungstenite` speaks the
//! WebSocket protocol over the upgraded connection.

use crate::exceptions::dispatcher;
use crate::exceptions::{Error, Result};
use crate::http::response::transport;
use crate::http::{Certificate, status_code_name};
use http::StatusCode;
use http::header::{
    CONNECTION, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, UPGRADE,
};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::Role;

/// An open Changes API connection.
pub(super) type WebSocket = WebSocketStream<reqwest::Upgraded>;

/// Port of `CreateClientWebSocket`: an HTTP client for WebSocket upgrades, with the TLS setup
/// of `http_client_factory::create_http_client` (the client certificate and the CAs it
/// trusts), but HTTP/1.1 only: a WebSocket is an HTTP/1.1 upgrade, and with HTTP/2 enabled
/// TLS would negotiate HTTP/2 with the server.
pub(super) fn create_client(certificate: Option<&Certificate>) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder().http1_only();
    if let Some(certificate) = certificate {
        builder = builder.identity(certificate.identity()?);
        let trusted = certificate.trusted_ca_certificates()?;
        if !trusted.is_empty() {
            builder = builder.tls_certs_merge(trusted);
        }
    }
    builder.build().map_err(|e| Error::InvalidOperation {
        message: format!("could not create the Changes API's HTTP client: {e}"),
    })
}

/// The URL `DoWork` connects to: `{node}/databases/{database}/changes?throttleConnection=…`,
/// lowercased as C# lowercases it (C# then swaps `http` for `ws`; reqwest upgrades the HTTP
/// request instead).
pub(super) fn changes_url(node_url: &str, database: &str, throttle_connection: bool) -> String {
    // C# formats the bool as "True"/"False" before lowercasing the whole URL.
    format!(
        "{node_url}/databases/{database}/changes?throttleConnection={}",
        if throttle_connection { "True" } else { "False" }
    )
    .to_lowercase()
}

/// Port of `ClientWebSocket.ConnectAsync`: sends the upgrade request and checks the server's
/// handshake.
pub(super) async fn connect(client: &reqwest::Client, url: &str) -> Result<WebSocket> {
    let key = generate_key();
    let response = client
        .get(url)
        .header(CONNECTION, "Upgrade")
        .header(UPGRADE, "websocket")
        .header(SEC_WEBSOCKET_VERSION, "13")
        .header(SEC_WEBSOCKET_KEY, &key)
        .send()
        .await
        .map_err(|e| transport(url, e))?;
    let status = response.status();
    if status != StatusCode::SWITCHING_PROTOCOLS {
        let body = response.bytes().await.unwrap_or_default();
        return Err(rejected(url, status, &body));
    }
    let accept = response
        .headers()
        .get(SEC_WEBSOCKET_ACCEPT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if accept != derive_accept_key(key.as_bytes()) {
        return Err(failed(
            url,
            "The server's WebSocket handshake has an invalid 'Sec-WebSocket-Accept' header."
                .to_owned(),
        ));
    }
    let upgraded = response.upgrade().await.map_err(|e| transport(url, e))?;
    Ok(WebSocketStream::from_raw_socket(upgraded, Role::Client, None).await)
}

/// The error for a refused upgrade: the server's error when the body is one (a database that
/// doesn't exist, for example), otherwise C#'s `WebSocketException` message.
fn rejected(url: &str, status: StatusCode, body: &[u8]) -> Error {
    let is_server_error = serde_json::from_slice::<serde_json::Value>(body)
        .is_ok_and(|json| json.get("Type").is_some_and(serde_json::Value::is_string));
    if is_server_error {
        return dispatcher::get_from_json(body, status, url);
    }
    failed(
        url,
        format!(
            "The server returned status code '{}' ({}) when status code '101' was expected.",
            status.as_u16(),
            status_code_name(status)
        ),
    )
}

/// A connection failure without an underlying error (C#'s `WebSocketException`).
pub(super) fn failed(url: &str, message: String) -> Error {
    Error::Transport {
        url: url.to_owned(),
        source: Box::new(std::io::Error::other(message.clone())),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_url_like_csharp() {
        assert_eq!(
            changes_url("http://127.0.0.1:8080", "Northwind", false),
            "http://127.0.0.1:8080/databases/northwind/changes?throttleconnection=false"
        );
        assert_eq!(
            changes_url("https://A.Example.com", "DB", true),
            "https://a.example.com/databases/db/changes?throttleconnection=true"
        );
    }

    #[test]
    fn refused_upgrades_report_the_server_error() {
        let body = br#"{"Url":"/databases/nope/changes","Type":"Raven.Client.Exceptions.Database.DatabaseDoesNotExistException","Message":"Database 'nope' does not exist.","Error":"Raven.Client.Exceptions.Database.DatabaseDoesNotExistException: Database 'nope' does not exist."}"#;
        let error = rejected("http://a/x", StatusCode::SERVICE_UNAVAILABLE, body);
        assert!(
            matches!(error, Error::DatabaseDoesNotExist { .. }),
            "{error:?}"
        );

        let error = rejected("http://a/x", StatusCode::NOT_FOUND, b"<html/>");
        assert!(
            matches!(&error, Error::Transport { message, .. } if message.contains("'404' (NotFound)")),
            "{error:?}"
        );
    }

    #[test]
    fn clients_can_be_created_with_and_without_certificates() {
        assert!(create_client(None).is_ok());
        let certificate =
            Certificate::from_pem(crate::http::certificate::tests::CLIENT_PEM).unwrap();
        assert!(create_client(Some(&certificate)).is_ok());
    }
}
