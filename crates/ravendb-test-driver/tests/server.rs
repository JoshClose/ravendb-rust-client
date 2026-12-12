//! Integration tests: they need a RavenDB server, from `RAVENDB_TEST_URL` or Docker.
//!
//! Run them with `cargo test -p ravendb-test-driver -- --include-ignored`.

use ravendb_test_driver::{DEFAULT_IMAGE, Error, TestServer};
use std::time::{Duration, Instant};

/// The names `GET /databases` lists, read with a plain HTTP client rather than the driver's.
async fn listed_databases(server: &TestServer) -> Vec<String> {
    let mut client = reqwest::Client::builder().no_proxy();
    if let Some(tls) = server.tls() {
        client = client.identity(reqwest::Identity::from_pem(tls.client_pem()).unwrap());
        if let Some(ca) = tls.ca_pem() {
            client = client.tls_certs_only(reqwest::Certificate::from_pem_bundle(ca).unwrap());
        }
    }
    let body: serde_json::Value = client
        .build()
        .unwrap()
        .get(format!("{}/databases", server.url()))
        .send()
        .await
        .expect("GET /databases")
        .error_for_status()
        .expect("GET /databases succeeds")
        .json()
        .await
        .expect("GET /databases returns JSON");
    body["Databases"]
        .as_array()
        .expect("a Databases array")
        .iter()
        .map(|db| db["Name"].as_str().expect("a Name").to_owned())
        .collect()
}

async fn wait_until_absent(server: &TestServer, name: &str) {
    let started = Instant::now();
    while server.database_exists(name).await.unwrap() {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "database {name} was not deleted"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The Phase 0 exit criterion: create a database, see it, delete it, see it gone.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn creates_and_deletes_a_database() {
    let server = TestServer::shared().await.unwrap();
    let db = server.create_database().await.unwrap();
    let name = db.name().to_owned();
    assert!(name.starts_with("test_"), "{name}");

    assert!(listed_databases(&server).await.contains(&name));
    assert!(server.database_names().await.unwrap().contains(&name));
    assert!(server.database_exists(&name).await.unwrap());

    db.delete().await.unwrap();

    assert!(!listed_databases(&server).await.contains(&name));
    assert!(!server.database_exists(&name).await.unwrap());
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn dropping_a_database_deletes_it() {
    let server = TestServer::shared().await.unwrap();
    let db = ravendb_test_driver::database().await.unwrap();
    let name = db.name().to_owned();
    assert!(server.database_exists(&name).await.unwrap());

    drop(db);

    wait_until_absent(&server, &name).await;
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn a_panicking_test_still_deletes_its_database() {
    let server = TestServer::shared().await.unwrap();
    let db = server.create_database().await.unwrap();
    let name = db.name().to_owned();

    let result = tokio::spawn(async move {
        let _db = db;
        panic!("simulated test failure");
    })
    .await;
    assert!(result.unwrap_err().is_panic());

    wait_until_absent(&server, &name).await;
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn creating_an_existing_database_fails() {
    let server = TestServer::shared().await.unwrap();
    let db = server.create_database().await.unwrap();

    let err = server.create_database_named(db.name()).await.unwrap_err();
    match &err {
        Error::Server {
            status, type_name, ..
        } => {
            assert_eq!(*status, 409, "{err}");
            assert_eq!(
                type_name.as_deref(),
                Some("Raven.Client.Exceptions.ConcurrencyException"),
                "{err}"
            );
        }
        other => panic!("expected Error::Server, got {other:?}"),
    }
    db.delete().await.unwrap();
}

/// When the driver starts the container, the server runs the requested release.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn runs_the_requested_server_version() {
    let server = TestServer::shared().await.unwrap();
    let version = server.version().await.unwrap();
    println!("server {} at {}", version.full_version, server.url());

    if std::env::var_os("RAVENDB_TEST_URL").is_some() {
        return;
    }
    let image = std::env::var("RAVENDB_TEST_IMAGE").unwrap_or_else(|_| DEFAULT_IMAGE.into());
    // ravendb/ravendb:6.2.24-ubuntu.22.04-x64 -> 6.2.24
    let tag = image.rsplit_once(':').map(|(_, t)| t).unwrap_or_default();
    let release = tag.split('-').next().unwrap_or_default();
    if release.starts_with(|c: char| c.is_ascii_digit()) {
        assert_eq!(version.full_version, release, "image {image}");
    }
}

/// A dedicated server's container is gone as soon as its last handle is dropped. Needs Docker,
/// so it does nothing when `RAVENDB_TEST_URL` is set.
#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn dedicated_server_is_removed_when_dropped() {
    if std::env::var_os("RAVENDB_TEST_URL").is_some() {
        eprintln!("RAVENDB_TEST_URL is set; skipping the Docker-only test");
        return;
    }
    let server = TestServer::start().await.unwrap();
    let container = server.container_name().unwrap().to_owned();
    let db = server.create_database().await.unwrap();
    assert!(server.database_exists(db.name()).await.unwrap());
    drop(db);
    drop(server);

    let out = std::process::Command::new("docker")
        .args(["ps", "--all", "--quiet", "--filter"])
        .arg(format!("name=^{container}$"))
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stdout).trim().is_empty(),
        "container {container} still exists"
    );
}
