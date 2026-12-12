//! Port of `Raven.Client/Util/TcpUtils.cs`: opening a TCP connection to a RavenDB server,
//! with TLS when the server is secured, and running the version negotiation on it.
//!
//! TLS (ADR-0010): reqwest's connections can't carry RavenDB's TCP protocol, so this uses
//! tokio-rustls on the rustls stack reqwest already uses, with the store's client
//! certificate. Like C#, the server certificate isn't checked against a CA: it must be the
//! certificate the server reported in its `TcpConnectionInfo` (C# compares the two with
//! `X509Certificate.Equals`; this compares the DER bytes), and the handshake signatures are
//! verified with it.

use super::tcp_json_stream::{BoxedIo, JsonStream};
use crate::exceptions::{BoxError, Error, Result};
use crate::http::Certificate;
use crate::server_wide::commands::TcpConnectionInfo;
use crate::server_wide::tcp::SupportedFeatures;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpSocket, TcpStream};

/// Runs the version negotiation on a freshly opened connection (C#'s `NegotiationCallback`).
pub(crate) trait Negotiator: Send {
    /// Negotiates on `stream`, connected to `url`.
    fn negotiate<'a>(
        &'a mut self,
        url: &'a str,
        info: &'a TcpConnectionInfo,
        stream: &'a mut JsonStream,
    ) -> impl Future<Output = Result<SupportedFeatures>> + Send + 'a;
}

/// Socket settings for [`connect_secured_tcp_socket`].
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SocketOptions {
    /// Port of the `timeout` parameter: limits connecting and each read and write.
    pub(crate) timeout: Option<Duration>,
    /// `TcpClient.SendBufferSize`.
    pub(crate) send_buffer_size: Option<u32>,
    /// `TcpClient.ReceiveBufferSize`.
    pub(crate) receive_buffer_size: Option<u32>,
}

/// Port of `ConnectSecuredTcpSocketResult`.
pub(crate) struct ConnectedTcpSocket {
    /// The URL that was reached.
    pub(crate) url: String,
    /// The negotiated connection.
    pub(crate) stream: JsonStream,
    /// What the negotiated version supports.
    pub(crate) supported_features: SupportedFeatures,
}

/// Port of `ConnectSecuredTcpSocket`: tries each URL the server reported (its `Urls`, plus
/// `Url` if missing) until one connects and negotiates; fails with all the errors if none
/// does.
pub(crate) async fn connect_secured_tcp_socket<N: Negotiator>(
    info: &TcpConnectionInfo,
    certificate: Option<&Certificate>,
    options: SocketOptions,
    negotiator: &mut N,
) -> Result<ConnectedTcpSocket> {
    let urls = info_urls(info);
    let mut errors = Vec::new();
    for url in &urls {
        let attempt = async {
            let io = connect(url, info, certificate, options).await?;
            let mut stream = JsonStream::new(io, url.clone(), options.timeout);
            let supported_features = negotiator.negotiate(url, info, &mut stream).await?;
            Ok::<_, Error>(ConnectedTcpSocket {
                url: url.clone(),
                stream,
                supported_features,
            })
        };
        match attempt.await {
            Ok(connected) => return Ok(connected),
            Err(error) => {
                tracing::debug!(%url, %error, "failed to connect to a TCP url");
                errors.push(error);
            }
        }
    }
    Err(Error::Aggregate {
        message: aggregate_message(
            &format!("Failed to connect to all urls {}", urls.join(", ")),
            &errors,
        ),
        inner: errors,
    })
}

/// The message of C#'s `AggregateException(message, inner)`: the message, then each inner
/// message in parentheses.
pub(crate) fn aggregate_message(message: &str, inner: &[Error]) -> String {
    let mut text = message.to_owned();
    for error in inner {
        text.push_str(&format!(" ({error})"));
    }
    text
}

fn info_urls(info: &TcpConnectionInfo) -> Vec<String> {
    match (&info.urls, &info.url) {
        (None, Some(url)) => vec![url.clone()],
        (None, None) => Vec::new(),
        (Some(urls), Some(url)) if !urls.contains(url) => {
            let mut urls = urls.clone();
            urls.push(url.clone());
            urls
        }
        (Some(urls), _) => urls.clone(),
    }
}

/// Port of `ConnectAsync` and `WrapStreamWithSslAsync`.
async fn connect(
    url: &str,
    info: &TcpConnectionInfo,
    certificate: Option<&Certificate>,
    options: SocketOptions,
) -> Result<BoxedIo> {
    let (host, port) = host_and_port(url)?;
    let tcp = with_timeout(
        options.timeout,
        url,
        "connect",
        open_socket(&host, port, url, options),
    )
    .await?;
    let Some(server_certificate) = &info.certificate else {
        return Ok(Box::new(tcp));
    };
    let expected = decode_base64(server_certificate).ok_or_else(|| {
        Error::invalid_argument(format!(
            "The certificate the server at {url} reported is not valid base64"
        ))
    })?;
    let config = tls_config(expected, certificate)?;
    // C# authenticates against the host of the server's main URL, not the URL tried.
    let target_host = match info.url.as_deref() {
        Some(main) => host_and_port(main)?.0,
        None => host,
    };
    let server_name = ServerName::try_from(target_host.clone()).map_err(|e| {
        Error::invalid_argument(format!(
            "'{target_host}' is not a valid TLS server name: {e}"
        ))
    })?;
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let tls = with_timeout(options.timeout, url, "authenticate", async {
        connector
            .connect(server_name, tcp)
            .await
            .map_err(|e| transport(url, "establish TLS", e.into()))
    })
    .await?;
    Ok(Box::new(tls))
}

async fn open_socket(
    host: &str,
    port: u16,
    url: &str,
    options: SocketOptions,
) -> Result<TcpStream> {
    let mut addresses: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| transport(url, "resolve", e.into()))?
        .collect();
    // C# starts with IPv4 and falls back to IPv6: dual mode IPv6 has a 1 second timeout,
    // longer than a cluster election.
    addresses.sort_by_key(SocketAddr::is_ipv6);
    let mut last_error = None;
    for address in addresses {
        match connect_to(address, options).await {
            Ok(stream) => return Ok(stream),
            Err(e) => last_error = Some(e),
        }
    }
    Err(transport(
        url,
        "connect",
        last_error
            .map(Into::into)
            .unwrap_or_else(|| format!("no address found for {host}").into()),
    ))
}

async fn connect_to(address: SocketAddr, options: SocketOptions) -> std::io::Result<TcpStream> {
    let socket = if address.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    socket.set_nodelay(true)?;
    if let Some(size) = options.send_buffer_size {
        socket.set_send_buffer_size(size)?;
    }
    if let Some(size) = options.receive_buffer_size {
        socket.set_recv_buffer_size(size)?;
    }
    socket.connect(address).await
}

async fn with_timeout<T>(
    timeout: Option<Duration>,
    url: &str,
    action: &str,
    future: impl Future<Output = Result<T>>,
) -> Result<T> {
    match timeout {
        Some(timeout) => {
            tokio::time::timeout(timeout, future)
                .await
                .map_err(|_| Error::Timeout {
                    message: format!("Could not {action} to {url} within {timeout:?}"),
                })?
        }
        None => future.await,
    }
}

fn transport(url: &str, action: &str, source: BoxError) -> Error {
    Error::Transport {
        url: url.to_owned(),
        message: format!("Failed to {action} to {url}: {source}"),
        source,
    }
}

/// The host and port of a `tcp://host:port` URL.
pub(crate) fn host_and_port(url: &str) -> Result<(String, u16)> {
    let parsed = url::Url::parse(url)
        .map_err(|e| Error::invalid_argument(format!("'{url}' is not a valid URL: {e}")))?;
    let host = match parsed.host() {
        Some(url::Host::Domain(domain)) => domain.to_owned(),
        Some(url::Host::Ipv4(ip)) => ip.to_string(),
        Some(url::Host::Ipv6(ip)) => ip.to_string(),
        None => return Err(Error::invalid_argument(format!("'{url}' has no host"))),
    };
    let port = parsed
        .port()
        .ok_or_else(|| Error::invalid_argument(format!("'{url}' has no port")))?;
    Ok((host, port))
}

fn tls_config(expected: Vec<u8>, certificate: Option<&Certificate>) -> Result<ClientConfig> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        // C#'s SupportedSslProtocols: TLS 1.2 and 1.3.
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|e| Error::invalid_operation(format!("Could not configure TLS: {e}")))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedServerCertificate { expected, provider }));
    match certificate {
        None => Ok(builder.with_no_client_auth()),
        Some(certificate) => {
            let (chain, key) = certificate.client_auth()?;
            builder.with_client_auth_cert(chain, key).map_err(|e| {
                Error::invalid_argument(format!("could not use the client certificate: {e}"))
            })
        }
    }
}

/// Accepts exactly the certificate the server reported (C#'s validation callback
/// `expectedCert.Equals(actualCert)`), and checks the handshake signatures with it.
#[derive(Debug)]
struct PinnedServerCertificate {
    expected: Vec<u8>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedServerCertificate {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        if end_entity.as_ref() == self.expected.as_slice() {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Decodes standard base64 (with or without padding), as C#'s `Convert.FromBase64String`
/// reads the certificate.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u32> {
        Some(match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    }
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let digits = digits
        .strip_suffix(b"==")
        .or_else(|| digits.strip_suffix(b"="))
        .unwrap_or(&digits);
    if digits.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(digits.len() * 3 / 4);
    for chunk in digits.chunks(4) {
        let mut accumulator = 0u32;
        for (i, &byte) in chunk.iter().enumerate() {
            accumulator |= value(byte)? << (18 - 6 * i);
        }
        let bytes = accumulator.to_be_bytes();
        out.extend_from_slice(&bytes[1..chunk.len()]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64() {
        assert_eq!(decode_base64("").unwrap(), b"");
        assert_eq!(decode_base64("Zg==").unwrap(), b"f");
        assert_eq!(decode_base64("Zm8=").unwrap(), b"fo");
        assert_eq!(decode_base64("Zm9v").unwrap(), b"foo");
        assert_eq!(decode_base64("Zm9vYmFy").unwrap(), b"foobar");
        assert_eq!(decode_base64("Zm9v\r\nYmE=").unwrap(), b"fooba");
        assert_eq!(decode_base64("+/+/").unwrap(), [0xFB, 0xFF, 0xBF]);
        assert!(decode_base64("Z").is_none());
        assert!(decode_base64("Zm9*").is_none());
    }

    #[test]
    fn lists_the_urls_like_csharp() {
        let mut info = TcpConnectionInfo {
            url: Some("tcp://a:1".into()),
            ..TcpConnectionInfo::default()
        };
        assert_eq!(info_urls(&info), ["tcp://a:1"]);
        info.urls = Some(vec!["tcp://b:1".into()]);
        assert_eq!(info_urls(&info), ["tcp://b:1", "tcp://a:1"]);
        info.urls = Some(vec!["tcp://a:1".into(), "tcp://b:1".into()]);
        assert_eq!(info_urls(&info), ["tcp://a:1", "tcp://b:1"]);
    }

    #[test]
    fn parses_tcp_urls() {
        assert_eq!(
            host_and_port("tcp://127.0.0.1:38888").unwrap(),
            ("127.0.0.1".to_owned(), 38888)
        );
        assert_eq!(
            host_and_port("tcp://a.example.com:443").unwrap(),
            ("a.example.com".to_owned(), 443)
        );
        assert_eq!(
            host_and_port("tcp://[::1]:5").unwrap(),
            ("::1".to_owned(), 5)
        );
        assert!(host_and_port("tcp://a").is_err());
        assert!(host_and_port("not a url").is_err());
    }

    #[test]
    fn aggregate_messages_follow_dotnet() {
        let inner = [Error::invalid_operation("a"), Error::invalid_operation("b")];
        assert_eq!(aggregate_message("Failed", &inner), "Failed (a) (b)");
    }

    #[tokio::test]
    async fn fails_with_every_url_error() {
        // Nothing listens on these ports.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let info = TcpConnectionInfo {
            url: Some(format!("tcp://127.0.0.1:{port}")),
            urls: Some(vec![format!("tcp://127.0.0.1:{port}")]),
            ..TcpConnectionInfo::default()
        };
        struct Never;
        impl Negotiator for Never {
            async fn negotiate<'a>(
                &'a mut self,
                _: &'a str,
                _: &'a TcpConnectionInfo,
                _: &'a mut JsonStream,
            ) -> Result<SupportedFeatures> {
                unreachable!("nothing connects")
            }
        }
        let error =
            match connect_secured_tcp_socket(&info, None, SocketOptions::default(), &mut Never)
                .await
            {
                Err(error) => error,
                Ok(_) => panic!("connected to a closed port"),
            };
        let Error::Aggregate { message, inner } = &error else {
            panic!("{error:?}");
        };
        assert!(message.starts_with(&format!(
            "Failed to connect to all urls tcp://127.0.0.1:{port} ("
        )));
        assert!(matches!(inner[..], [Error::Transport { .. }]));
    }
}
