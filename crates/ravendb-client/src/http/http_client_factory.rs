//! Port of `Raven.Client/Http/DefaultRavenHttpClientFactory.cs`, `IRavenHttpClientFactory.cs`
//! and `HttpClientCacheKey.cs`: request executors with the same certificate and HTTP
//! settings share one HTTP client (and its connection pool).
//!
//! Differences from C#:
//!
//! - The key also holds the tokio runtime. A client's pooled connections are driven by tasks
//!   on the runtime that opened them, so a client is never shared across runtimes (each
//!   `#[tokio::test]` has its own).
//! - The cache holds weak references: a client is dropped with the last executor using it.
//! - `IRavenHttpClientFactory` is not public (`Conventions.HttpClientFactory` is not ported;
//!   `ConfigureHttpMessageHandler` neither).
//! - `HttpPooledConnectionLifetime` is part of the key, but reqwest has no such setting.
//!
//! Also here: recognizing the transport errors C# treats specially (`ShouldRemoveHttpClient`,
//! `CertificateNameMismatchException`).

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::Certificate;
use crate::http::response::transport;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

/// Port of `HttpClientCacheKey`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct HttpClientCacheKey {
    /// C#: the certificate thumbprint. Here: the certificate and the trusted CAs.
    certificate: Option<u64>,
    use_http_decompression: bool,
    pooled_connection_lifetime: Option<Duration>,
    pooled_connection_idle_timeout: Option<Duration>,
    runtime: Option<tokio::runtime::Id>,
}

impl HttpClientCacheKey {
    /// The key for an executor's settings, without a runtime.
    pub(crate) fn new(
        conventions: &DocumentConventions,
        certificate: Option<&Certificate>,
    ) -> Self {
        Self {
            certificate: certificate.map(Certificate::cache_key),
            use_http_decompression: conventions.use_http_decompression(),
            pooled_connection_lifetime: conventions.http_pooled_connection_lifetime(),
            pooled_connection_idle_timeout: conventions.http_pooled_connection_idle_timeout(),
            runtime: None,
        }
    }

    /// The same key on the current tokio runtime (if any).
    pub(crate) fn on_current_runtime(&self) -> Self {
        Self {
            runtime: tokio::runtime::Handle::try_current().ok().map(|h| h.id()),
            ..self.clone()
        }
    }
}

struct CacheItem {
    client: Weak<reqwest::Client>,
    created_at: Instant,
}

static CACHE: LazyLock<Mutex<HashMap<HttpClientCacheKey, CacheItem>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// C# keeps a client for at least this long before `TryRemoveHttpClient` (without `force`)
/// replaces it.
const MIN_CLIENT_LIFETIME: Duration = Duration::from_secs(5);

fn cache() -> std::sync::MutexGuard<'static, HashMap<HttpClientCacheKey, CacheItem>> {
    CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Port of `DefaultRavenHttpClientFactory.GetHttpClient`: the shared client for `key`,
/// created if needed.
pub(crate) fn get_http_client(
    key: &HttpClientCacheKey,
    conventions: &DocumentConventions,
    certificate: Option<&Certificate>,
) -> Result<Arc<reqwest::Client>> {
    let mut cache = cache();
    if let Some(client) = cache.get(key).and_then(|item| item.client.upgrade()) {
        return Ok(client);
    }
    // Drop entries whose clients are gone, so the cache doesn't grow with every runtime.
    cache.retain(|_, item| item.client.strong_count() > 0);
    let client = Arc::new(create_http_client(conventions, certificate)?);
    cache.insert(
        key.clone(),
        CacheItem {
            client: Arc::downgrade(&client),
            created_at: Instant::now(),
        },
    );
    Ok(client)
}

/// Port of `DefaultRavenHttpClientFactory.TryRemoveHttpClient`: forgets the client for `key`
/// (so the next request creates a new one) if it is older than five seconds or `force` is
/// set.
pub(crate) fn try_remove_http_client(key: &HttpClientCacheKey, force: bool) -> bool {
    let mut cache = cache();
    let Some(item) = cache.get(key) else {
        return false;
    };
    if force || item.created_at.elapsed() > MIN_CLIENT_LIFETIME {
        cache.remove(key);
        return true;
    }
    false
}

/// Port of `DefaultRavenHttpClientFactory.CreateHttpClient` and `CreateHttpMessageHandler`.
pub(crate) fn create_http_client(
    conventions: &DocumentConventions,
    certificate: Option<&Certificate>,
) -> Result<reqwest::Client> {
    let decompression = conventions.use_http_decompression();
    let mut builder = reqwest::Client::builder()
        .gzip(decompression)
        .deflate(decompression)
        // C# reads zstd responses whatever the decompression setting.
        .zstd(true)
        .pool_idle_timeout(conventions.http_pooled_connection_idle_timeout());
    if let Some(certificate) = certificate {
        builder = builder.identity(certificate.identity()?);
        let trusted = certificate.trusted_ca_certificates()?;
        if !trusted.is_empty() {
            builder = builder.tls_certs_merge(trusted);
        }
    }
    builder.build().map_err(|e| Error::InvalidOperation {
        message: format!("could not create the HTTP client: {e}"),
    })
}

/// A failed request, classified the way C#'s `SendRequestToServer` does.
pub(crate) struct SendError {
    /// Boxed to keep `Result<_, SendError>` small.
    pub(crate) error: Box<Error>,
    /// C#'s `ShouldRemoveHttpClient`: the host refused the connection, is unreachable or
    /// could not be resolved.
    pub(crate) remove_http_client: bool,
}

/// Maps a reqwest error: TLS name mismatches become [`Error::CertificateNameMismatch`] (C#'s
/// `ThrowCertificateNameMismatchException`), everything else [`Error::Transport`].
pub(crate) fn classify(url: &str, error: reqwest::Error) -> SendError {
    if let Some(certificate_error) = find_certificate_error(&error) {
        if let Some(message) = name_mismatch_message(url, certificate_error) {
            return SendError::new(Error::CertificateNameMismatch { message }, false);
        }
        return SendError::new(transport(url, error), false);
    }
    let remove_http_client = error.is_connect() && is_unreachable(&error);
    SendError::new(transport(url, error), remove_http_client)
}

impl SendError {
    pub(crate) fn new(error: Error, remove_http_client: bool) -> Self {
        Self {
            error: Box::new(error),
            remove_http_client,
        }
    }
}

/// The errors in a chain, looking inside `io::Error`s (whose `source` skips the error they
/// wrap).
fn chain<'a>(
    error: &'a (dyn std::error::Error + 'static),
) -> Vec<&'a (dyn std::error::Error + 'static)> {
    let mut errors = Vec::new();
    let mut next = Some(error);
    while let Some(current) = next {
        errors.push(current);
        next = match current.downcast_ref::<std::io::Error>() {
            Some(io) => io
                .get_ref()
                .map(|inner| inner as &(dyn std::error::Error + 'static))
                .or_else(|| current.source()),
            None => current.source(),
        };
        if errors.len() > 32 {
            break;
        }
    }
    errors
}

fn find_certificate_error(error: &reqwest::Error) -> Option<&rustls::CertificateError> {
    chain(error)
        .into_iter()
        .find_map(|e| match e.downcast_ref::<rustls::Error>() {
            Some(rustls::Error::InvalidCertificate(certificate_error)) => Some(certificate_error),
            _ => None,
        })
}

fn name_mismatch_message(url: &str, error: &rustls::CertificateError) -> Option<String> {
    let presented = match error {
        rustls::CertificateError::NotValidForName => Vec::new(),
        rustls::CertificateError::NotValidForNameContext { presented, .. } => presented.clone(),
        _ => return None,
    };
    let names = presented.join(", ");
    let hostname = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default();
    Some(if hostname.is_empty() {
        format!(
            "The hostname of the server URL must match one of the CN or SAN properties of the server certificate: {names}"
        )
    } else {
        format!(
            "You are trying to contact host {hostname} but the hostname must match one of the CN or SAN properties of the server certificate: {names}"
        )
    })
}

/// Port of `ShouldRemoveHttpClient`: `HostDown`, `HostNotFound`, `HostUnreachable`,
/// `ConnectionRefused` and `TryAgain` socket errors.
fn is_unreachable(error: &reqwest::Error) -> bool {
    use std::io::ErrorKind;
    chain(error).into_iter().any(|e| {
        if let Some(io) = e.downcast_ref::<std::io::Error>() {
            return matches!(
                io.kind(),
                ErrorKind::ConnectionRefused
                    | ErrorKind::HostUnreachable
                    | ErrorKind::NetworkUnreachable
            );
        }
        // Name resolution failures (`HostNotFound`, `TryAgain`).
        e.to_string().contains("dns error")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn executors_with_the_same_settings_share_a_client() {
        let conventions = DocumentConventions::default();
        let key = HttpClientCacheKey::new(&conventions, None).on_current_runtime();
        assert!(key.runtime.is_some());
        let a = get_http_client(&key, &conventions, None).unwrap();
        let b = get_http_client(&key, &conventions, None).unwrap();
        assert!(Arc::ptr_eq(&a, &b));

        let other = DocumentConventions::builder()
            .use_http_decompression(false)
            .build()
            .unwrap();
        let other_key = HttpClientCacheKey::new(&other, None).on_current_runtime();
        assert_ne!(key, other_key);
        let c = get_http_client(&other_key, &other, None).unwrap();
        assert!(!Arc::ptr_eq(&a, &c));

        // Too young to be replaced, unless forced.
        assert!(!try_remove_http_client(&key, false));
        assert!(try_remove_http_client(&key, true));
        assert!(!try_remove_http_client(&key, true));
        let d = get_http_client(&key, &conventions, None).unwrap();
        assert!(!Arc::ptr_eq(&a, &d));
    }

    #[test]
    fn keys_differ_per_runtime_and_certificate() {
        let conventions = DocumentConventions::default();
        let outside = HttpClientCacheKey::new(&conventions, None).on_current_runtime();
        assert_eq!(outside.runtime, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let inside = runtime.block_on(async { outside.on_current_runtime() });
        assert_ne!(outside, inside);
        let certificate =
            Certificate::from_pem(crate::http::certificate::tests::CLIENT_PEM).unwrap();
        let with_certificate = HttpClientCacheKey::new(&conventions, Some(&certificate));
        assert_ne!(outside, with_certificate);
    }

    #[test]
    fn name_mismatch_messages_follow_csharp() {
        let error = rustls::CertificateError::NotValidForNameContext {
            expected: rustls::pki_types::ServerName::try_from("db.example.com").unwrap(),
            presented: vec!["DnsName(\"localhost\")".to_owned()],
        };
        assert_eq!(
            name_mismatch_message("https://db.example.com:443/databases", &error).unwrap(),
            "You are trying to contact host db.example.com but the hostname must match one of the CN or SAN properties of the server certificate: DnsName(\"localhost\")"
        );
        assert!(name_mismatch_message("x", &rustls::CertificateError::Expired).is_none());
        assert!(
            name_mismatch_message("x", &rustls::CertificateError::NotValidForName)
                .unwrap()
                .starts_with("The hostname of the server URL must match")
        );
    }

    #[tokio::test]
    async fn refused_connections_remove_the_client() {
        // Nothing listens on port 1.
        let client = create_http_client(&DocumentConventions::default(), None).unwrap();
        let error = client.get("http://127.0.0.1:1/").send().await.unwrap_err();
        let classified = classify("http://127.0.0.1:1/", error);
        assert!(classified.remove_http_client);
        assert!(matches!(*classified.error, Error::Transport { .. }));
    }
}
