//! Client configuration on a single server, and the request executor's events.
//!
//! Ported from the Node.js client's tests (MIT): `test/Documents/Operations/ClientConfigurationTest.ts`
//! (can handle no configuration, can save and read client configuration) and
//! `test/Ported/Client/ClientConfigurationTests.ts` (the executor follows the database's
//! configuration, and reverts when it is disabled).

use ravendb_client::documents::commands::GetDocumentsCommand;
use ravendb_client::documents::operations::configuration::{
    ClientConfiguration, GetClientConfigurationOperation, PutClientConfigurationOperation,
};
use ravendb_client::http::ReadBalanceBehavior;
use ravendb_client::prelude::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

/// Saves the database's client configuration. `Ok(false)` (after a note) when the server's
/// license doesn't allow one: unlicensed servers answer with a `LicenseLimitException`.
async fn put_configuration(
    store: &DocumentStore,
    configuration: ClientConfiguration,
) -> ravendb_client::Result<bool> {
    match store
        .maintenance()
        .send(PutClientConfigurationOperation::new(configuration))
        .await
    {
        Ok(()) => Ok(true),
        Err(Error::LicenseLimit { .. }) => {
            eprintln!(
                "skipping a client configuration test: the server's license has no client configuration"
            );
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_handle_no_configuration() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let result = store
        .maintenance()
        .send(GetClientConfigurationOperation::new())
        .await?;
    // The server answers with its etag and no configuration.
    assert!(result.expect("a result").configuration.is_none());
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_save_and_read_client_configuration() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let mut configuration = ClientConfiguration::default();
    configuration.etag = 123;
    configuration.max_number_of_requests_per_session = Some(80);
    configuration.read_balance_behavior = Some(ReadBalanceBehavior::FastestNode);
    configuration.disabled = true;
    configuration.set_identity_parts_separator(Some('-'))?;
    if !put_configuration(&store, configuration).await? {
        return Ok(());
    }

    let result = store
        .maintenance()
        .send(GetClientConfigurationOperation::new())
        .await?;
    let configuration = result
        .and_then(|r| r.configuration)
        .expect("a configuration");
    assert!(configuration.etag > 0);
    assert!(configuration.disabled);
    assert_eq!(configuration.max_number_of_requests_per_session, Some(80));
    assert_eq!(
        configuration.read_balance_behavior,
        Some(ReadBalanceBehavior::FastestNode)
    );
    assert_eq!(configuration.identity_parts_separator(), Some('-'));
    store.close().await;
    Ok(())
}

/// Sends reads until `check` holds on the executor (the server asks for a refresh with a
/// response header once the configuration's etag changed).
async fn wait_for(executor: &RequestExecutor, check: impl Fn(&RequestExecutor) -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10) {
        let mut command = GetDocumentsCommand::new("users/1");
        let _ = executor.execute(&mut command, None).await;
        if check(executor) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn the_executor_follows_the_database_client_configuration() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;
    assert_eq!(
        executor.conventions().max_number_of_requests_per_session(),
        30
    );
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events = seen.clone();
    let _handle = executor.on_client_configuration_changed(move |args| {
        events.lock().unwrap().push((
            args.raft_command_index,
            args.configuration
                .and_then(|c| c.max_number_of_requests_per_session),
        ));
    });

    let mut configuration = ClientConfiguration::default();
    configuration.max_number_of_requests_per_session = Some(10);
    configuration.set_identity_parts_separator(Some('$'))?;
    if !put_configuration(&store, configuration.clone()).await? {
        return Ok(());
    }
    assert!(
        wait_for(&executor, |e| e
            .conventions()
            .max_number_of_requests_per_session()
            == 10)
        .await
    );
    assert_eq!(executor.conventions().identity_parts_separator(), '$');
    let etag = executor.client_configuration_etag();
    assert!(etag > 0);
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|&(index, max)| index == etag && max == Some(10))
    );
    // The store's conventions stay as they were built.
    assert_eq!(store.conventions().max_number_of_requests_per_session(), 30);

    // A disabled configuration brings back the store's conventions.
    configuration.disabled = true;
    assert!(put_configuration(&store, configuration).await?);
    assert!(
        wait_for(&executor, |e| e
            .conventions()
            .max_number_of_requests_per_session()
            == 30)
        .await
    );
    assert_eq!(executor.conventions().identity_parts_separator(), '/');
    store.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn before_and_succeed_request_events_see_each_request() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;
    // The first request runs the topology update, which also goes through the events.
    let mut command = GetDocumentsCommand::new("users/1");
    executor.execute(&mut command, None).await?;

    let before = Arc::new(Mutex::new(Vec::new()));
    let seen_before = before.clone();
    let before_handle = executor.on_before_request(move |args| {
        seen_before
            .lock()
            .unwrap()
            .push((args.url.to_owned(), args.attempt_number));
        args.request
            .add_header("X-Test-Header", "from-event")
            .unwrap();
    });
    let succeeded = Arc::new(Mutex::new(Vec::new()));
    let statuses = succeeded.clone();
    let succeed_handle = executor.on_succeed_request(move |args| {
        statuses
            .lock()
            .unwrap()
            .push(args.response.status().as_u16());
    });

    let mut command = GetDocumentsCommand::new("users/1");
    executor.execute(&mut command, None).await?;
    {
        let before = before.lock().unwrap();
        assert_eq!(before.len(), 1);
        assert!(before[0].0.contains("/docs?"), "{}", before[0].0);
        assert_eq!(before[0].1, 1);
    }
    // The first read cached the 404, so the server answers this one with 304 Not Modified,
    // which counts as a success (as in C#).
    assert_eq!(*succeeded.lock().unwrap(), vec![304]);

    let mut command = ravendb_client::documents::commands::PutDocumentCommand::new(
        "users/1",
        None,
        &serde_json::json!({}),
    )?;
    executor.execute(&mut command, None).await?;
    assert_eq!(*succeeded.lock().unwrap(), vec![304, 201]);

    before_handle.unregister();
    succeed_handle.unregister();
    let mut command = GetDocumentsCommand::new("users/1");
    executor.execute(&mut command, None).await?;
    assert_eq!(before.lock().unwrap().len(), 2);
    assert_eq!(succeeded.lock().unwrap().len(), 2);
    store.close().await;
    Ok(())
}
