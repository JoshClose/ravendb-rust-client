//! The client certificate for secured servers (C#'s `X509Certificate2` on `DocumentStore`
//! and `RequestExecutor`).
//!
//! Phase 1 loads a PEM file with the certificate and its private key. Trusting a private CA,
//! PFX files and certificate details in error messages (thumbprints) belong to the
//! request-executor work (agent a).

use crate::exceptions::{Error, Result};
use std::fmt;
use std::sync::Arc;

/// A client certificate with its private key, used for TLS client authentication.
#[derive(Clone)]
pub struct Certificate {
    pem: Arc<[u8]>,
}

impl Certificate {
    /// Loads a certificate and its private key from PEM (both in the same buffer, as RavenDB
    /// generates them).
    pub fn from_pem(pem: impl AsRef<[u8]>) -> Result<Self> {
        let pem = pem.as_ref();
        reqwest::Identity::from_pem(pem).map_err(|e| Error::InvalidArgument {
            message: format!("could not read the client certificate: {e}"),
        })?;
        Ok(Self { pem: pem.into() })
    }

    pub(crate) fn identity(&self) -> Result<reqwest::Identity> {
        reqwest::Identity::from_pem(&self.pem).map_err(|e| Error::InvalidArgument {
            message: format!("could not read the client certificate: {e}"),
        })
    }
}

impl fmt::Debug for Certificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Certificate { .. }")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_text_that_is_not_a_certificate() {
        assert!(matches!(
            Certificate::from_pem("not a certificate"),
            Err(Error::InvalidArgument { .. })
        ));
    }
}
