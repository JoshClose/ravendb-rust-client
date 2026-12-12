//! The client certificate for secured servers (C#'s `X509Certificate2` on `DocumentStore`
//! and `RequestExecutor`), with the checks C#'s `DefaultRavenHttpClientFactory` makes
//! (`ValidateClientKeyUsages`) and the CA certificates to trust for the server's
//! certificate.
//!
//! C# loads certificates from the Windows certificate store or PFX files; Rust takes PEM, as
//! RavenDB generates it (the certificate and its private key in one file). PFX files aren't
//! read; the certificates RavenDB generates come with PEM files too (see
//! [`CertificateRawData::certificate_pem`](crate::server_wide::operations::certificates::CertificateRawData::certificate_pem)).

use crate::constants::certificates::CLIENT_AUTHENTICATION_OID;
use crate::exceptions::{Error, Result};
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use std::fmt;
use std::sync::Arc;

/// A client certificate with its private key, used for TLS client authentication, and
/// optionally the CA certificates the server's certificate is checked against.
///
/// ```no_run
/// use ravendb_client::{Certificate, DocumentStore};
///
/// # fn demo() -> ravendb_client::Result<()> {
/// let pem = std::fs::read("admin.client.certificate.pem").expect("the certificate file");
/// let certificate = Certificate::from_pem(&pem)?;
/// let store = DocumentStore::builder()
///     .urls(["https://a.example.ravendb.cloud"])
///     .database("Northwind")
///     .certificate(certificate)
///     .initialize()?;
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct Certificate {
    pem: Arc<[u8]>,
    der: Arc<[u8]>,
    common_name: Option<String>,
    trusted_ca_pem: Option<Arc<[u8]>>,
}

impl Certificate {
    /// Loads a certificate and its private key from PEM (both in the same buffer, as RavenDB
    /// generates them).
    ///
    /// Fails if the PEM holds no certificate and private key, or if the certificate can't be
    /// used to authenticate a client: like C#, it must list Client Authentication
    /// (`1.3.6.1.5.5.7.3.2`) in its Enhanced Key Usage extension.
    pub fn from_pem(pem: impl AsRef<[u8]>) -> Result<Self> {
        let pem = pem.as_ref();
        reqwest::Identity::from_pem(pem).map_err(|e| unreadable(&e))?;
        let der = CertificateDer::from_pem_slice(pem).map_err(|e| unreadable(&e))?;
        let info = x509::parse(&der).ok_or_else(|| Error::InvalidArgument {
            message: "could not read the client certificate: it is not a valid X.509 certificate"
                .to_owned(),
        })?;
        let certificate = Self {
            pem: pem.into(),
            der: der.as_ref().into(),
            common_name: info.common_name,
            trusted_ca_pem: None,
        };
        // Port of DefaultRavenHttpClientFactory.ValidateClientKeyUsages.
        let client_authentication = x509::encode_oid(CLIENT_AUTHENTICATION_OID);
        if !info.extended_key_usages.contains(&client_authentication) {
            return Err(Error::invalid_operation(format!(
                "Client certificate {} must be defined with the following 'Enhanced Key Usage': Client Authentication (Oid {CLIENT_AUTHENTICATION_OID})",
                certificate.friendly_name()
            )));
        }
        Ok(certificate)
    }

    /// Trusts the CA certificates in `ca_pem` (one or more PEM certificates) for the server's
    /// certificate, in addition to the operating system's roots. Use it for servers whose
    /// certificate was issued by a private CA, such as a self-signed setup.
    ///
    /// C# relies on the Windows certificate store for this, or on a
    /// `RemoteCertificateValidationCallback`.
    pub fn with_trusted_ca(mut self, ca_pem: impl AsRef<[u8]>) -> Result<Self> {
        let ca_pem = ca_pem.as_ref();
        let certificates =
            reqwest::Certificate::from_pem_bundle(ca_pem).map_err(|e| Error::InvalidArgument {
                message: format!("could not read the CA certificates: {e}"),
            })?;
        if certificates.is_empty() {
            return Err(Error::InvalidArgument {
                message: "could not read the CA certificates: the PEM holds no certificate"
                    .to_owned(),
            });
        }
        self.trusted_ca_pem = Some(ca_pem.into());
        Ok(self)
    }

    /// Port of `X509Certificate2.Thumbprint`: the SHA-1 hash of the certificate, as
    /// uppercase hexadecimal. RavenDB identifies client certificates by it.
    pub fn thumbprint(&self) -> String {
        sha1(&self.der).iter().map(|b| format!("{b:02X}")).collect()
    }

    /// The common name (`CN`) of the certificate's subject, if it has one.
    pub fn common_name(&self) -> Option<&str> {
        self.common_name.as_deref()
    }

    /// What C# messages show as the certificate's `FriendlyName`. PEM certificates have no
    /// friendly name, so this is the common name.
    pub(crate) fn friendly_name(&self) -> &str {
        self.common_name().unwrap_or_default()
    }

    pub(crate) fn identity(&self) -> Result<reqwest::Identity> {
        reqwest::Identity::from_pem(&self.pem).map_err(|e| unreadable(&e))
    }

    /// The certificate chain and private key for TLS client authentication on connections
    /// reqwest doesn't make (the subscription TCP connection, ADR-0011).
    pub(crate) fn client_auth(
        &self,
    ) -> Result<(
        Vec<CertificateDer<'static>>,
        rustls::pki_types::PrivateKeyDer<'static>,
    )> {
        let chain = CertificateDer::pem_slice_iter(&self.pem)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| unreadable(&e))?;
        let key = rustls::pki_types::PrivateKeyDer::from_pem_slice(&self.pem)
            .map_err(|e| unreadable(&e))?;
        Ok((chain, key))
    }

    /// The CA certificates to trust, if any were given.
    pub(crate) fn trusted_ca_certificates(&self) -> Result<Vec<reqwest::Certificate>> {
        match &self.trusted_ca_pem {
            None => Ok(Vec::new()),
            Some(pem) => {
                reqwest::Certificate::from_pem_bundle(pem).map_err(|e| Error::InvalidArgument {
                    message: format!("could not read the CA certificates: {e}"),
                })
            }
        }
    }

    /// Identifies the certificate and trust settings in the HTTP client cache (C# keys its
    /// cache by thumbprint; the CA certificates matter here too).
    pub(crate) fn cache_key(&self) -> u64 {
        let mut hasher = xxhash_rust::xxh64::Xxh64::new(0);
        hasher.update(&self.pem);
        if let Some(ca) = &self.trusted_ca_pem {
            hasher.update(b"\0ca\0");
            hasher.update(ca);
        }
        hasher.digest()
    }
}

impl fmt::Debug for Certificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Certificate")
            .field("thumbprint", &self.thumbprint())
            .field("common_name", &self.common_name)
            .field("trusted_ca", &self.trusted_ca_pem.is_some())
            .finish_non_exhaustive()
    }
}

fn unreadable(e: &dyn fmt::Display) -> Error {
    Error::InvalidArgument {
        message: format!("could not read the client certificate: {e}"),
    }
}

/// SHA-1 (FIPS 180-4), for certificate thumbprints only.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let bit_length = (data.len() as u64).wrapping_mul(8);
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());
    for block in message.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        for (state, value) in h.iter_mut().zip([a, b, c, d, e]) {
            *state = state.wrapping_add(value);
        }
    }
    let mut digest = [0u8; 20];
    for (chunk, value) in digest.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        *chunk = value.to_be_bytes();
    }
    digest
}

/// The few X.509 fields the client reads: the subject's common name and the Enhanced Key
/// Usage extension. A minimal DER reader; anything unexpected makes [`parse`] return `None`.
mod x509 {
    const SEQUENCE: u8 = 0x30;
    const SET: u8 = 0x31;
    const OID: u8 = 0x06;
    const BOOLEAN: u8 = 0x01;
    const OCTET_STRING: u8 = 0x04;
    const VERSION: u8 = 0xA0;
    const EXTENSIONS: u8 = 0xA3;
    /// 2.5.4.3
    const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
    /// 2.5.29.37
    const EXTENDED_KEY_USAGE: &[u8] = &[0x55, 0x1D, 0x25];

    pub(super) struct Info {
        pub(super) common_name: Option<String>,
        pub(super) extended_key_usages: Vec<Vec<u8>>,
    }

    /// One DER element: its tag, its contents and what follows it.
    fn read(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
        let (&tag, rest) = input.split_first()?;
        let (&first, mut rest) = rest.split_first()?;
        let length = if first < 0x80 {
            usize::from(first)
        } else {
            let count = usize::from(first & 0x7F);
            if count == 0 || count > 4 || rest.len() < count {
                return None;
            }
            let length = rest[..count]
                .iter()
                .fold(0usize, |acc, b| (acc << 8) | usize::from(*b));
            rest = &rest[count..];
            length
        };
        if rest.len() < length {
            return None;
        }
        Some((tag, &rest[..length], &rest[length..]))
    }

    fn expect(input: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
        match read(input)? {
            (t, value, rest) if t == tag => Some((value, rest)),
            _ => None,
        }
    }

    pub(super) fn parse(der: &[u8]) -> Option<Info> {
        let (certificate, _) = expect(der, SEQUENCE)?;
        let (tbs, _) = expect(certificate, SEQUENCE)?;
        let mut rest = tbs;
        if rest.first() == Some(&VERSION) {
            rest = read(rest)?.2;
        }
        // serialNumber, signature, issuer, validity.
        for _ in 0..4 {
            rest = read(rest)?.2;
        }
        let (subject, after_subject) = expect(rest, SEQUENCE)?;
        // subjectPublicKeyInfo.
        rest = read(after_subject)?.2;
        let mut extended_key_usages = Vec::new();
        while !rest.is_empty() {
            let (tag, value, next) = read(rest)?;
            rest = next;
            if tag == EXTENSIONS {
                extended_key_usages = parse_extended_key_usages(value)?;
            }
        }
        Some(Info {
            common_name: parse_common_name(subject),
            extended_key_usages,
        })
    }

    fn parse_extended_key_usages(extensions: &[u8]) -> Option<Vec<Vec<u8>>> {
        let (mut extensions, _) = expect(extensions, SEQUENCE)?;
        let mut usages = Vec::new();
        while !extensions.is_empty() {
            let (extension, next) = expect(extensions, SEQUENCE)?;
            extensions = next;
            let (oid, rest) = expect(extension, OID)?;
            let rest = match read(rest)? {
                (BOOLEAN, _, rest) => rest,
                _ => rest,
            };
            let (value, _) = expect(rest, OCTET_STRING)?;
            if oid != EXTENDED_KEY_USAGE {
                continue;
            }
            let (mut purposes, _) = expect(value, SEQUENCE)?;
            while !purposes.is_empty() {
                let (purpose, next) = expect(purposes, OID)?;
                usages.push(purpose.to_vec());
                purposes = next;
            }
        }
        Some(usages)
    }

    fn parse_common_name(mut name: &[u8]) -> Option<String> {
        while !name.is_empty() {
            let (mut set, next) = expect(name, SET)?;
            name = next;
            while !set.is_empty() {
                let (attribute, next) = expect(set, SEQUENCE)?;
                set = next;
                let (oid, rest) = expect(attribute, OID)?;
                if oid != COMMON_NAME {
                    continue;
                }
                let (tag, value, _) = read(rest)?;
                return Some(match tag {
                    // BMPString: UTF-16BE.
                    0x1E => String::from_utf16_lossy(
                        &value
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|c| u16::from_be_bytes(*c))
                            .collect::<Vec<_>>(),
                    ),
                    _ => String::from_utf8_lossy(value).into_owned(),
                });
            }
        }
        None
    }

    /// The DER contents of an OID given in dotted form.
    pub(super) fn encode_oid(dotted: &str) -> Vec<u8> {
        let arcs: Vec<u64> = dotted.split('.').filter_map(|a| a.parse().ok()).collect();
        let mut out = Vec::new();
        if arcs.len() < 2 {
            return out;
        }
        let mut push = |mut value: u64| {
            let mut bytes = vec![(value & 0x7F) as u8];
            value >>= 7;
            while value > 0 {
                bytes.push(((value & 0x7F) as u8) | 0x80);
                value >>= 7;
            }
            out.extend(bytes.iter().rev());
        };
        push(arcs[0] * 40 + arcs[1]);
        for arc in &arcs[2..] {
            push(*arc);
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A self-signed test certificate (and its key) with the Client Authentication usage,
    /// generated for these tests only.
    pub(crate) const CLIENT_PEM: &str = "-----BEGIN CERTIFICATE-----
MIIBwDCCAWWgAwIBAgIUDfqt2udkytBPio+ND3rLqnupCaUwCgYIKoZIzj0EAwIw
IzEhMB8GA1UEAwwYcmF2ZW5kYi1ydXN0LXRlc3QtY2xpZW50MCAXDTI2MTIxMTIy
MzAzM1oYDzIxMjYxMTE3MjIzMDMzWjAjMSEwHwYDVQQDDBhyYXZlbmRiLXJ1c3Qt
dGVzdC1jbGllbnQwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAAQddBP8ed0cwf7Q
JHgx+HXK5xmxIf1FHWhI2RE6NtiOADWzASb6nGqkTHomv1tmwxjfiGEjmgUk8nyb
2PV19S7Co3UwczAdBgNVHQ4EFgQUyN39DAdz76GYqaelVben1CnLx4MwHwYDVR0j
BBgwFoAUyN39DAdz76GYqaelVben1CnLx4MwDwYDVR0TAQH/BAUwAwEB/zATBgNV
HSUEDDAKBggrBgEFBQcDAjALBgNVHQ8EBAMCB4AwCgYIKoZIzj0EAwIDSQAwRgIh
AND5w/G0MZ/YkYmk6p1SazQ+nyjmv+D9CKbg3fqDWA0PAiEAjTDUxiD3ZEpQN3sH
bL3lP66VGxwXhpnArKdGNjaS0Qc=
-----END CERTIFICATE-----
-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg1S+ZjQRqNHCaKnkM
xEiFbvxNqLOuf8lNebBMqKlbtAqhRANCAAQddBP8ed0cwf7QJHgx+HXK5xmxIf1F
HWhI2RE6NtiOADWzASb6nGqkTHomv1tmwxjfiGEjmgUk8nyb2PV19S7C
-----END PRIVATE KEY-----
";

    /// A self-signed test certificate whose only usage is Server Authentication.
    const SERVER_ONLY_PEM: &str = "-----BEGIN CERTIFICATE-----
MIIBnjCCAUSgAwIBAgIUJcnbskeRDEi7AMvG5TFk4zJ4/VEwCgYIKoZIzj0EAwIw
GTEXMBUGA1UEAwwObm8tY2xpZW50LWF1dGgwIBcNMjYxMjExMjIzMDM3WhgPMjEy
NjExMTcyMjMwMzdaMBkxFzAVBgNVBAMMDm5vLWNsaWVudC1hdXRoMFkwEwYHKoZI
zj0CAQYIKoZIzj0DAQcDQgAETf1n+AgalqrW8JRxcI6Sf0tFOVmPBhrToTpqr6oW
1zJyDLH2tJW72oz/Mx2vjjVswrRwIxB34s9ySyRXAzrLMaNoMGYwHQYDVR0OBBYE
FDSeEsmo1N3FfFsKjeYtcsWnwuIOMB8GA1UdIwQYMBaAFDSeEsmo1N3FfFsKjeYt
csWnwuIOMA8GA1UdEwEB/wQFMAMBAf8wEwYDVR0lBAwwCgYIKwYBBQUHAwEwCgYI
KoZIzj0EAwIDSAAwRQIhAOI5lCEWEAy2E3D0mmHlOYZj4dGxcrRmyKyIvoZm3kaT
AiBfZKhIDVPOoqacwUJQ4HzR2wwvANJuxXCMEWh9NIo0Ow==
-----END CERTIFICATE-----
-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgB8vZwUQFLpAwhA2r
iG8vgTOGwKaMXyE1/fOHgsbkB96hRANCAARN/Wf4CBqWqtbwlHFwjpJ/S0U5WY8G
GtOhOmqvqhbXMnIMsfa0lbvajP8zHa+ONWzCtHAjEHfiz3JLJFcDOssx
-----END PRIVATE KEY-----
";

    #[test]
    fn rejects_text_that_is_not_a_certificate() {
        assert!(matches!(
            Certificate::from_pem("not a certificate"),
            Err(Error::InvalidArgument { .. })
        ));
    }

    #[test]
    fn reads_the_thumbprint_and_common_name() {
        let certificate = Certificate::from_pem(CLIENT_PEM).unwrap();
        // `openssl x509 -noout -fingerprint -sha1`
        assert_eq!(
            certificate.thumbprint(),
            "755B0A98423537A207DEAF0DEAD8627DEF10A493"
        );
        assert_eq!(certificate.common_name(), Some("ravendb-rust-test-client"));
        let debug = format!("{certificate:?}");
        assert!(!debug.contains("PRIVATE"), "{debug}");
        assert!(debug.contains("755B0A98"), "{debug}");
    }

    #[test]
    fn requires_the_client_authentication_usage_like_csharp() {
        assert!(matches!(
            Certificate::from_pem(SERVER_ONLY_PEM),
            Err(Error::InvalidOperation { message, .. })
                if message == "Client certificate no-client-auth must be defined with the following 'Enhanced Key Usage': Client Authentication (Oid 1.3.6.1.5.5.7.3.2)"
        ));
    }

    #[test]
    fn trusts_ca_certificates_and_keys_the_cache_by_them() {
        let certificate = Certificate::from_pem(CLIENT_PEM).unwrap();
        let ca = &CLIENT_PEM[..CLIENT_PEM.find("-----BEGIN PRIVATE KEY").unwrap()];
        let trusting = certificate.clone().with_trusted_ca(ca).unwrap();
        assert_eq!(trusting.trusted_ca_certificates().unwrap().len(), 1);
        assert_eq!(certificate.trusted_ca_certificates().unwrap().len(), 0);
        assert_ne!(certificate.cache_key(), trusting.cache_key());
        assert_eq!(
            certificate.cache_key(),
            Certificate::from_pem(CLIENT_PEM).unwrap().cache_key()
        );
        assert!(matches!(
            certificate.with_trusted_ca("nothing here"),
            Err(Error::InvalidArgument { .. })
        ));
    }

    #[test]
    fn sha1_matches_the_standard_vectors() {
        let hex = |d: [u8; 20]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            hex(sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(sha1(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    #[test]
    fn encodes_oids() {
        assert_eq!(
            x509::encode_oid("1.3.6.1.5.5.7.3.2"),
            [0x2B, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x02]
        );
        assert_eq!(x509::encode_oid("2.5.29.37"), [0x55, 0x1D, 0x25]);
        assert_eq!(
            x509::encode_oid("1.3.6.1.4.1.45751.2.1"),
            [0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0xE5, 0x37, 0x02, 0x01]
        );
    }
}
