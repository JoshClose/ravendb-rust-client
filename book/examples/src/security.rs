//! Samples for the "Security" page (`book/src/client-api/security.md`).

use std::error::Error as StdError;

// ANCHOR: client_certificate
use ravendb_client::prelude::*;
use std::path::Path;

/// Opens a store for a secured server. `pem_file` holds the client certificate and its
/// private key, both PEM-encoded.
pub fn create_secure_store(
    url: &str,
    database: &str,
    pem_file: &Path,
) -> std::result::Result<DocumentStore, Box<dyn StdError>> {
    let certificate = Certificate::from_pem(std::fs::read(pem_file)?)?;
    println!(
        "connecting as {} (thumbprint {})",
        certificate.common_name().unwrap_or("<no CN>"),
        certificate.thumbprint()
    );
    let store = DocumentStore::builder()
        .urls([url])
        .database(database)
        .certificate(certificate)
        .initialize()?;
    Ok(store)
}
// ANCHOR_END: client_certificate

// ANCHOR: private_ca
/// Like `create_secure_store`, for a server whose certificate was issued by a private CA:
/// `ca_file` holds the CA certificate (PEM) to trust in addition to the system's roots.
pub fn create_store_trusting_ca(
    url: &str,
    database: &str,
    pem_file: &Path,
    ca_file: &Path,
) -> std::result::Result<DocumentStore, Box<dyn StdError>> {
    let certificate = Certificate::from_pem(std::fs::read(pem_file)?)?
        .with_trusted_ca(std::fs::read(ca_file)?)?;
    let store = DocumentStore::builder()
        .urls([url])
        .database(database)
        .certificate(certificate)
        .initialize()?;
    Ok(store)
}
// ANCHOR_END: private_ca

// ANCHOR: check_access
use ravendb_client::server_wide::operations::GetDatabaseNamesOperation;

/// Whether the store's certificate may list the server's databases.
pub async fn can_list_databases(store: &DocumentStore) -> Result<bool> {
    match store
        .maintenance()
        .server()
        .send(GetDatabaseNamesOperation::new(0, 1))
        .await
    {
        Ok(_) => Ok(true),
        // HTTP 403: the server doesn't know the certificate, or it lacks the permission.
        // The message names the certificate and its thumbprint.
        Err(Error::Authorization { message, .. }) => {
            eprintln!("{message}");
            Ok(false)
        }
        Err(e) => Err(e),
    }
}
// ANCHOR_END: check_access

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A throwaway self-signed client certificate made for these samples.
    const TEST_CLIENT_PEM: &str = "-----BEGIN CERTIFICATE-----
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

    fn temp_file(name: &str, contents: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("ravendb-book-{}-{name}", std::process::id()));
        std::fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn stores_with_certificates_need_https() {
        let pem = temp_file("client.pem", TEST_CLIENT_PEM);
        let store = create_secure_store("https://a.example.com:443", "Northwind", &pem).unwrap();
        assert_eq!(
            store.certificate().map(|c| c.thumbprint()).as_deref(),
            Some("755B0A98423537A207DEAF0DEAD8627DEF10A493")
        );
        // A certificate means HTTPS.
        let error = create_secure_store("http://a.example.com:8080", "Northwind", &pem)
            .err()
            .unwrap();
        assert!(error.to_string().contains("but a certificate is specified"));

        // The test certificate is self-signed, so it can stand in for a CA here.
        let ca = temp_file(
            "ca.pem",
            TEST_CLIENT_PEM
                .split("-----BEGIN PRIVATE KEY")
                .next()
                .unwrap(),
        );
        let store =
            create_store_trusting_ca("https://a.example.com:443", "Northwind", &pem, &ca).unwrap();
        assert!(store.certificate().is_some());
        std::fs::remove_file(pem).unwrap();
        std::fs::remove_file(ca).unwrap();
    }

    /// Runs against `cargo xtask test-server up --secure` (its `RAVENDB_TEST_URL`,
    /// `RAVENDB_TEST_CLIENT_CERT` and `RAVENDB_TEST_CA_CERT`); returns early elsewhere.
    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn connects_to_a_secured_server() -> std::result::Result<(), Box<dyn StdError>> {
        let (Ok(url), Some(client), Some(ca)) = (
            std::env::var("RAVENDB_TEST_URL"),
            std::env::var_os("RAVENDB_TEST_CLIENT_CERT"),
            std::env::var_os("RAVENDB_TEST_CA_CERT"),
        ) else {
            return Ok(());
        };
        if !url.starts_with("https://") {
            return Ok(());
        }
        let store = create_store_trusting_ca(&url, "unused", Path::new(&client), Path::new(&ca))?;
        assert!(can_list_databases(&store).await?);
        store.close().await;
        Ok(())
    }
}
