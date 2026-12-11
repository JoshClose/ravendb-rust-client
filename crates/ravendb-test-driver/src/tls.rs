//! [`TlsOptions`]: the client certificate for secured (https) test servers.

use crate::error::{Error, Result};
use std::fmt;

/// A PEM file holding the client certificate and its private key, for an https server.
pub const CLIENT_CERT_ENV: &str = "RAVENDB_TEST_CLIENT_CERT";
/// A PEM file with the CA certificate that signed the server's certificate.
pub const CA_CERT_ENV: &str = "RAVENDB_TEST_CA_CERT";

/// The client certificate (and optionally the CA to trust) for a secured server.
///
/// `cargo xtask test-server up --secure` generates both and prints the `RAVENDB_TEST_CLIENT_CERT`
/// and `RAVENDB_TEST_CA_CERT` lines to export; [`TestServer::shared`](crate::TestServer::shared)
/// and [`TestServer::connect`](crate::TestServer::connect) pick them up for `https` URLs.
#[derive(Clone)]
pub struct TlsOptions {
    client_pem: Vec<u8>,
    ca_pem: Option<Vec<u8>>,
}

impl fmt::Debug for TlsOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TlsOptions")
            .field("client_pem", &"<redacted>")
            .field("ca_pem", &self.ca_pem.as_ref().map(|_| "<set>"))
            .finish()
    }
}

impl TlsOptions {
    /// Uses a client certificate given as PEM text holding the certificate and its private key.
    pub fn new(client_cert_and_key_pem: impl Into<Vec<u8>>) -> Self {
        Self {
            client_pem: client_cert_and_key_pem.into(),
            ca_pem: None,
        }
    }

    /// Trusts only this CA certificate (PEM) for the server's certificate, instead of the
    /// platform's roots. Use it for test servers with generated certificates.
    pub fn trust_ca(mut self, ca_pem: impl Into<Vec<u8>>) -> Self {
        self.ca_pem = Some(ca_pem.into());
        self
    }

    /// Reads the files named by `RAVENDB_TEST_CLIENT_CERT` and `RAVENDB_TEST_CA_CERT`.
    /// `Ok(None)` if `RAVENDB_TEST_CLIENT_CERT` is not set.
    pub fn from_env() -> Result<Option<Self>> {
        let Some(client_path) = std::env::var_os(CLIENT_CERT_ENV).filter(|v| !v.is_empty()) else {
            return Ok(None);
        };
        let read = |path: &std::ffi::OsStr, var: &str| {
            std::fs::read(path).map_err(|e| {
                Error::Config(format!(
                    "{var}={}: could not read the file: {e}",
                    path.to_string_lossy()
                ))
            })
        };
        let mut tls = Self::new(read(&client_path, CLIENT_CERT_ENV)?);
        if let Some(ca_path) = std::env::var_os(CA_CERT_ENV).filter(|v| !v.is_empty()) {
            tls = tls.trust_ca(read(&ca_path, CA_CERT_ENV)?);
        }
        Ok(Some(tls))
    }

    /// The client certificate and private key, as PEM.
    pub fn client_pem(&self) -> &[u8] {
        &self.client_pem
    }

    /// The CA certificate to trust, as PEM, if one was given.
    pub fn ca_pem(&self) -> Option<&[u8]> {
        self.ca_pem.as_deref()
    }

    /// The client certificate for `ravendb_client`, trusting the CA certificate if one was
    /// given.
    pub fn certificate(&self) -> Result<ravendb_client::Certificate> {
        let mut certificate = ravendb_client::Certificate::from_pem(&self.client_pem)?;
        if let Some(ca) = &self.ca_pem {
            certificate = certificate.with_trusted_ca(ca)?;
        }
        Ok(certificate)
    }

    /// Applies the settings to an HTTP client builder.
    pub(crate) fn apply(&self, builder: reqwest::ClientBuilder) -> Result<reqwest::ClientBuilder> {
        let identity = reqwest::Identity::from_pem(&self.client_pem).map_err(|e| {
            Error::Config(format!(
                "the client certificate is not a PEM certificate plus private key: {e}"
            ))
        })?;
        let mut builder = builder.identity(identity);
        if let Some(ca) = &self.ca_pem {
            let certs = reqwest::Certificate::from_pem_bundle(ca)
                .map_err(|e| Error::Config(format!("the CA certificate is not valid PEM: {e}")))?;
            builder = builder.tls_certs_only(certs);
        }
        Ok(builder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_the_key() {
        let tls = TlsOptions::new("-----BEGIN PRIVATE KEY-----secret").trust_ca("ca");
        let text = format!("{tls:?}");
        assert!(!text.contains("secret"), "{text}");
    }

    #[test]
    fn rejects_invalid_pem() {
        let tls = TlsOptions::new("not pem");
        assert!(matches!(
            tls.apply(reqwest::Client::builder()),
            Err(Error::Config(_))
        ));
    }
}
