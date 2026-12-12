//! Client certificates and private CAs against a TLS-secured server.
//!
//! These tests run only when `RAVENDB_TEST_URL` is an `https` URL, with
//! `RAVENDB_TEST_CLIENT_CERT` (a PEM file with an admin client certificate and its key) and
//! `RAVENDB_TEST_CA_CERT` (the CA that issued the server certificate), as printed by
//! `cargo xtask test-server up --secure`. Elsewhere they print a note and return.
//!
//! `can_connect_with_a_client_certificate` is ported from the Node.js client's
//! `test/Ported/HttpsTest.ts` (MIT). The other tests follow the behavior of C#'s
//! `RequestExecutor` (the 403 message) and `DefaultRavenHttpClientFactory`.

use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::operations::GetDatabaseNamesOperation;
use ravendb_test_driver::{CA_CERT_ENV, CLIENT_CERT_ENV, TestServer, URL_ENV};
use serde_json::json;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// A throwaway self-signed client certificate the server doesn't know (CN
/// `ravendb-rust-test-client`, Client Authentication usage), generated for these tests.
const UNKNOWN_CLIENT_PEM: &str = "-----BEGIN CERTIFICATE-----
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

/// The secured server, or `None` (after a note) when the environment doesn't name one.
async fn secured_server() -> Result<Option<TestServer>, Box<dyn std::error::Error>> {
    let secured = std::env::var(URL_ENV).is_ok_and(|url| url.starts_with("https://"))
        && std::env::var_os(CLIENT_CERT_ENV).is_some()
        && std::env::var_os(CA_CERT_ENV).is_some();
    if !secured {
        eprintln!(
            "skipping a TLS test: set {URL_ENV} to an https URL, with {CLIENT_CERT_ENV} and \
             {CA_CERT_ENV} (see `cargo xtask test-server up --secure`)"
        );
        return Ok(None);
    }
    Ok(Some(TestServer::shared().await?))
}

fn ca_pem() -> std::io::Result<Vec<u8>> {
    std::fs::read(std::env::var_os(CA_CERT_ENV).unwrap_or_default())
}

fn client_pem() -> std::io::Result<Vec<u8>> {
    std::fs::read(std::env::var_os(CLIENT_CERT_ENV).unwrap_or_default())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_connect_with_a_client_certificate() -> TestResult {
    let Some(server) = secured_server().await? else {
        return Ok(());
    };
    let db = server.create_database().await?;
    let certificate = Certificate::from_pem(client_pem()?)?.with_trusted_ca(ca_pem()?)?;
    let store = DocumentStore::builder()
        .urls([server.url()])
        .database(db.name())
        .certificate(certificate)
        .initialize()?;

    let executor = store.request_executor(None)?;
    let mut put = PutDocumentCommand::new("users/1", None, &json!({ "Name": "Jane" }))?;
    executor.execute(&mut put, None).await?;
    let mut get = GetDocumentsCommand::new("users/1");
    executor.execute(&mut get, None).await?;
    assert!(get.into_result().is_some());
    assert!(
        executor.topology().expect("a topology").nodes[0]
            .url
            .starts_with("https://")
    );

    let names = store
        .maintenance()
        .server()
        .send(GetDatabaseNamesOperation::new(0, 100))
        .await?;
    assert!(names.iter().any(|n| n == db.name()));

    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn unknown_client_certificates_are_forbidden() -> TestResult {
    let Some(server) = secured_server().await? else {
        return Ok(());
    };
    let db = server.create_database().await?;
    let certificate = Certificate::from_pem(UNKNOWN_CLIENT_PEM)?.with_trusted_ca(ca_pem()?)?;
    let thumbprint = certificate.thumbprint();
    let store = DocumentStore::builder()
        .urls([server.url()])
        .database(db.name())
        .certificate(certificate)
        .initialize()?;

    let executor = store.request_executor(None)?;
    let mut get = GetDocumentsCommand::new("users/1");
    match executor.execute(&mut get, None).await {
        Err(Error::Authorization { message, .. }) => {
            assert!(
                message.contains(&format!(
                    "ravendb-rust-test-client (Thumbprint: {thumbprint}) does not have permission to access it or is unknown."
                )),
                "{message}"
            );
        }
        other => panic!("expected an authorization error, got {other:?}"),
    }
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn the_server_certificate_must_be_trusted() -> TestResult {
    let Some(server) = secured_server().await? else {
        return Ok(());
    };
    // Without the private CA, the server's certificate doesn't verify.
    let store = DocumentStore::builder()
        .urls([server.url()])
        .certificate(Certificate::from_pem(client_pem()?)?)
        .initialize()?;
    let result = store
        .maintenance()
        .server()
        .send(GetDatabaseNamesOperation::new(0, 10))
        .await;
    match result {
        Err(Error::AllTopologyNodesDown { message, .. }) => {
            assert!(message.contains(server.url()), "{message}");
        }
        Err(Error::Transport { .. }) => {}
        other => panic!("expected a TLS failure, got {other:?}"),
    }
    store.close().await;
    Ok(())
}
