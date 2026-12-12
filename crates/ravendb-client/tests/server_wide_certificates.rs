//! Certificate operations and encryption keys against a TLS-secured server.
//!
//! These tests run only when `RAVENDB_TEST_URL` is an `https` URL, with
//! `RAVENDB_TEST_CLIENT_CERT` (a PEM file with an admin client certificate and its key) and
//! `RAVENDB_TEST_CA_CERT` (the CA that issued the server certificate), as printed by
//! `cargo xtask test-server up --secure`. Elsewhere they print a note and return.
//!
//! Ported from the Node.js client's `test/Ported/HttpsTest.ts` ("can replace certificate",
//! "can crud certificates", "shouldThrowAuthorizationExceptionWhenNotAuthorized",
//! "canUseServerGeneratedCertificate") and `test/ServerWide/PutSecretKeyCommandTests.ts`
//! (MIT). The Node.js tests read the generated certificate from the archive's `.pfx` file;
//! the Rust client reads PEM, so these use its `.crt` and `.key` files.

use ravendb_client::documents::commands::GetDocumentsCommand;
use ravendb_client::prelude::*;
use ravendb_client::server_wide::DatabaseRecord;
use ravendb_client::server_wide::commands::PutSecretKeyCommand;
use ravendb_client::server_wide::operations::certificates::{
    CertificateRawData, CreateClientCertificateOperation, DatabaseAccess,
    DeleteCertificateOperation, EditClientCertificateOperation, EditClientCertificateParameters,
    GetCertificateMetadataOperation, GetCertificateOperation, GetCertificatesMetadataOperation,
    GetCertificatesOperation, PutClientCertificateOperation, ReplaceClusterCertificateOperation,
    SecurityClearance,
};
use ravendb_client::server_wide::operations::{CreateDatabaseOperation, DeleteDatabasesOperation};
use ravendb_test_driver::{CA_CERT_ENV, CLIENT_CERT_ENV, TestServer, URL_ENV};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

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

/// A store authenticating with a certificate the server generated.
fn store_with(
    server: &TestServer,
    database: &str,
    generated: &CertificateRawData,
) -> Result<DocumentStore, Box<dyn std::error::Error>> {
    let certificate =
        Certificate::from_pem(generated.certificate_pem()?)?.with_trusted_ca(ca_pem()?)?;
    Ok(DocumentStore::builder()
        .urls([server.url()])
        .database(database)
        .certificate(certificate)
        .initialize()?)
}

fn unique(name: &str) -> String {
    format!("{name}-{}", uuid::Uuid::new_v4().simple())
}

// Node HttpsTest "can replace certificate": garbage, so the shared server keeps its
// certificate.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn replacing_the_cluster_certificate_checks_it() -> TestResult {
    let Some(server) = secured_server().await? else {
        return Ok(());
    };
    let store = server.store()?;
    let error = store
        .maintenance()
        .server()
        .send(ReplaceClusterCertificateOperation::new(
            vec![1, 2, 3, 4],
            true,
        ))
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Unable to load the provided certificate"),
        "{error}"
    );
    store.close().await;
    Ok(())
}

// Node HttpsTest "can crud certificates".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_crud_certificates() -> TestResult {
    let Some(server) = secured_server().await? else {
        return Ok(());
    };
    let db = server.create_database().await?;
    let store = db.store()?;
    let operations = store.maintenance().server();
    let (name1, name2) = (unique("cert1"), unique("cert2"));
    let mut thumbprints = Vec::new();

    let outcome = async {
        // Create two certificates: the server answers with a zip archive.
        let cert1 = operations
            .send(CreateClientCertificateOperation::new(
                &name1,
                Vec::<(String, DatabaseAccess)>::new(),
                SecurityClearance::Operator,
            ))
            .await?;
        assert!(cert1.raw_data.len() > 4096);
        assert_eq!(&cert1.raw_data[..2], b"PK");
        let files = cert1.files()?;
        assert!(files.iter().any(|(n, _)| n.ends_with(".pfx")), "{files:?}");
        assert!(files.iter().any(|(n, _)| n.ends_with(".crt")));

        operations
            .send(
                CreateClientCertificateOperation::new(
                    &name2,
                    [(db.name(), DatabaseAccess::ReadWrite)],
                    SecurityClearance::ValidUser,
                )
                .password("secret"),
            )
            .await?;

        // List them.
        let definitions = operations
            .send(GetCertificatesOperation::new(0, 100))
            .await?
            .unwrap_or_default();
        let find = |name: &str| {
            definitions
                .iter()
                .find(|d| d.name.as_deref() == Some(name))
                .cloned()
        };
        let definition1 = find(&name1).expect("cert1");
        let definition2 = find(&name2).expect("cert2");
        let thumbprint1 = definition1.thumbprint.clone().unwrap();
        let thumbprint2 = definition2.thumbprint.clone().unwrap();
        thumbprints.extend([thumbprint1.clone(), thumbprint2.clone()]);
        assert_eq!(definition2.security_clearance, SecurityClearance::ValidUser);
        assert_eq!(
            definition2.access_to(db.name()),
            Some(&DatabaseAccess::ReadWrite)
        );
        assert!(definition2.not_after.is_some() && definition2.not_before.is_some());

        // Delete cert1.
        operations
            .send(DeleteCertificateOperation::new(&thumbprint1))
            .await?;
        assert!(
            operations
                .send(GetCertificateOperation::new(&thumbprint1))
                .await?
                .is_none()
        );
        let definition2 = operations
            .send(GetCertificateOperation::new(&thumbprint2))
            .await?
            .expect("cert2");
        assert_eq!(definition2.name.as_deref(), Some(name2.as_str()));

        // Register cert1's public certificate again, as cert3.
        let name3 = unique("cert3");
        let pem = cert1.certificate_pem()?;
        operations
            .send(PutClientCertificateOperation::from_pem(
                &name3,
                &pem,
                Vec::<(String, DatabaseAccess)>::new(),
                SecurityClearance::ClusterAdmin,
            )?)
            .await?;
        let definitions = operations
            .send(GetCertificatesOperation::new(0, 100))
            .await?
            .unwrap_or_default();
        let names: Vec<_> = definitions.iter().filter_map(|d| d.name.clone()).collect();
        assert!(!names.contains(&name1));
        assert!(names.contains(&name3), "{names:?}");

        // Rename it and lower its clearance.
        let renamed = unique("cert3-newName");
        operations
            .send(EditClientCertificateOperation::new(
                EditClientCertificateParameters::new(
                    &thumbprint1,
                    &renamed,
                    Vec::<(String, DatabaseAccess)>::new(),
                    SecurityClearance::ValidUser,
                ),
            ))
            .await?;
        let metadata = operations
            .send(GetCertificateMetadataOperation::new(&thumbprint1))
            .await?
            .expect("the metadata");
        assert_eq!(metadata.name.as_deref(), Some(renamed.as_str()));
        assert_eq!(metadata.security_clearance, SecurityClearance::ValidUser);
        assert!(metadata.not_after.is_some() && metadata.not_before.is_some());
        assert!(!metadata.disabled);

        // Disable it (RavenDB 7.2).
        operations
            .send(EditClientCertificateOperation::new(
                EditClientCertificateParameters::new(
                    &thumbprint1,
                    &renamed,
                    Vec::<(String, DatabaseAccess)>::new(),
                    SecurityClearance::ValidUser,
                )
                .disabled(true),
            ))
            .await?;
        let metadata = operations
            .send(GetCertificateMetadataOperation::new(&thumbprint1))
            .await?
            .expect("the metadata");
        assert!(metadata.disabled);
        assert_eq!(metadata.name.as_deref(), Some(renamed.as_str()));

        let by_name = operations
            .send(GetCertificatesMetadataOperation::with_name(&renamed))
            .await?
            .unwrap_or_default();
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].security_clearance, SecurityClearance::ValidUser);
        let all = operations
            .send(GetCertificatesMetadataOperation::new())
            .await?
            .unwrap_or_default();
        assert!(all.len() >= 2);
        Ok::<(), Box<dyn std::error::Error>>(())
    }
    .await;
    for thumbprint in &thumbprints {
        // cert1 may be deleted already.
        let _ = operations
            .send(DeleteCertificateOperation::new(thumbprint))
            .await;
    }
    outcome?;

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node HttpsTest "canUseServerGeneratedCertificate" and
// "shouldThrowAuthorizationExceptionWhenNotAuthorized".
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn generated_certificates_carry_their_permissions() -> TestResult {
    let Some(server) = secured_server().await? else {
        return Ok(());
    };
    let db = server.create_database().await?;
    let store = db.store()?;
    let operations = store.maintenance().server();

    let operator = operations
        .send(CreateClientCertificateOperation::new(
            unique("operator"),
            Vec::<(String, DatabaseAccess)>::new(),
            SecurityClearance::Operator,
        ))
        .await?;
    let other_db = operations
        .send(CreateClientCertificateOperation::new(
            unique("users-auth-test"),
            [("db1", DatabaseAccess::ReadWrite)],
            SecurityClearance::ValidUser,
        ))
        .await?;

    let outcome = async {
        // An operator may read any database.
        let operator_store = store_with(&server, db.name(), &operator)?;
        let mut get = GetDocumentsCommand::new("users/1");
        operator_store
            .request_executor(None)?
            .execute(&mut get, None)
            .await?;
        operator_store.close().await;

        // A user of db1 may not read this one.
        let user_store = store_with(&server, db.name(), &other_db)?;
        let mut get = GetDocumentsCommand::new("users/1");
        let error = user_store
            .request_executor(None)?
            .execute(&mut get, None)
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Authorization { .. }), "{error:?}");
        assert!(error.to_string().contains("Forbidden access to"), "{error}");
        user_store.close().await;
        Ok::<(), Box<dyn std::error::Error>>(())
    }
    .await;

    for generated in [&operator, &other_db] {
        let certificate = Certificate::from_pem(generated.certificate_pem()?)?;
        operations
            .send(DeleteCertificateOperation::new(certificate.thumbprint()))
            .await?;
    }
    outcome?;

    store.close().await;
    db.delete().await?;
    Ok(())
}

// Node PutSecretKeyCommandTests, plus creating an encrypted database with the key.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_store_secret_keys_and_create_an_encrypted_database() -> TestResult {
    let Some(server) = secured_server().await? else {
        return Ok(());
    };
    let db = server.create_database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;
    // 256-bit keys (32 equal bytes), base64 encoded.
    let key = |byte: u8| match byte {
        1 => "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=",
        2 => "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=",
        3 => "AwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwM=",
        _ => "BAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQ=",
    };

    // Not 256 bits.
    let error = executor
        .execute(
            &mut PutSecretKeyCommand::new(unique("secret"), "AAAAAAAAAAAAAAAAAAAAAA=="),
            None,
        )
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("must be 256 bits, but was 128 bits"),
        "{error}"
    );

    // Stored once, the same key again is fine; another key needs overwrite.
    let name = unique("secret");
    match executor
        .execute(&mut PutSecretKeyCommand::new(&name, key(1)), None)
        .await
    {
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping the rest: the server's license doesn't include encryption");
            store.close().await;
            db.delete().await?;
            return Ok(());
        }
        result => result?,
    }
    executor
        .execute(&mut PutSecretKeyCommand::new(&name, key(1)), None)
        .await?;
    let error = executor
        .execute(&mut PutSecretKeyCommand::new(&name, key(2)), None)
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Attempt to overwrite secret key"),
        "{error}"
    );
    executor
        .execute(
            &mut PutSecretKeyCommand::new(&name, key(2)).overwrite(true),
            None,
        )
        .await?;

    // An existing database that isn't encrypted takes no key.
    let error = executor
        .execute(&mut PutSecretKeyCommand::new(db.name(), key(3)), None)
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("existing database that is not encrypted"),
        "{error}"
    );

    // With the key in place, an encrypted database can be created.
    let encrypted = unique("encrypted");
    executor
        .execute(&mut PutSecretKeyCommand::new(&encrypted, key(4)), None)
        .await?;
    let mut record = DatabaseRecord::new(&encrypted);
    record.encrypted = true;
    let operations = store.maintenance().server();
    match operations.send(CreateDatabaseOperation::new(record)?).await {
        Err(Error::LicenseLimit { .. }) => {
            eprintln!("skipping the encrypted database: the license doesn't allow encryption");
        }
        result => {
            result?;
            operations
                .send(DeleteDatabasesOperation::new(&encrypted, true))
                .await?;
        }
    }

    store.close().await;
    db.delete().await?;
    Ok(())
}
