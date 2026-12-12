//! The request executor against a live server: topology, error mapping, the HTTP cache.
//!
//! Ported from the Node.js client's tests (MIT): `test/Executor/RequestExecutorTests.ts`,
//! `test/ServerWide/GetTopologyCommandTests.ts`, `test/ServerWide/GetNodeInfoCommandTests.ts`
//! and `test/ServerWide/GetClusterTopologyCommandTests.ts`. The HTTP cache test follows the
//! behavior of C#'s `RequestExecutor` (ETag, `If-None-Match`, 304 replay).

use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::http::{
    ClusterRequestExecutor, RavenRequest, ServerNode, ServerNodeRole, UpdateTopologyParameters,
};
use ravendb_client::prelude::*;
use ravendb_client::server_wide::RachisState;
use ravendb_client::server_wide::commands::{
    GetClusterTopologyCommand, GetDatabaseTopologyCommand, GetNodeInfoCommand,
};
use ravendb_client::server_wide::operations::GetDatabaseNamesOperation;
use ravendb_client::util::url_encode;
use serde_json::json;
use std::time::Duration;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_topology() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let mut command = GetDatabaseTopologyCommand::new();
    executor.execute(&mut command, None).await?;
    let topology = command.into_result();
    assert!(topology.etag > 0);
    assert_eq!(topology.nodes.len(), 1);
    let node = &topology.nodes[0];
    assert!(!node.url.is_empty());
    assert_eq!(node.database, db.name());
    assert_eq!(node.cluster_tag.as_deref(), Some("A"));
    assert_eq!(node.server_role, ServerNodeRole::Member);

    // The executor learned the same topology with its first request.
    let known = executor.topology().expect("a topology");
    assert_eq!(known.nodes, topology.nodes);
    assert_eq!(executor.topology_etag(), known.etag);
    assert!(executor.last_server_version().is_some());

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_get_node_info_and_cluster_topology() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let mut command = GetNodeInfoCommand::new();
    executor.execute(&mut command, None).await?;
    let info = command.into_result();
    assert_eq!(info.node_tag.as_deref(), Some("A"));
    assert_eq!(info.server_role, ServerNodeRole::Member);
    assert!(info.number_of_cores > 0);
    assert_eq!(info.current_state, Some(RachisState::Leader));

    let mut command = GetClusterTopologyCommand::new();
    executor.execute(&mut command, None).await?;
    let response = command.into_result();
    assert_eq!(response.leader.as_deref(), Some("A"));
    let topology = response.topology.expect("a cluster topology");
    assert!(topology.members.contains_key("A"));

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_fetch_database_names() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let executor = RequestExecutor::create(
        &[db.server_url()],
        db.name(),
        None,
        DocumentConventions::default(),
    )?;

    let operation = GetDatabaseNamesOperation::new(0, 1024);
    let mut command = operation.get_command(executor.conventions())?;
    executor.execute(&mut command, None).await?;
    assert!(command.into_result().iter().any(|name| name == db.name()));

    executor.close();
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn requests_to_a_missing_database_fail_with_database_does_not_exist() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let executor = RequestExecutor::create(
        &[db.server_url()],
        "no_such_db",
        None,
        DocumentConventions::default(),
    )?;

    // Failures don't block the connection pool.
    for _ in 0..40 {
        let mut command = GetDocumentsCommand::new("users/1");
        let error = executor.execute(&mut command, None).await.unwrap_err();
        assert!(
            matches!(error, Error::DatabaseDoesNotExist { .. }),
            "unexpected error: {error:?}"
        );
    }

    let operation = GetDatabaseNamesOperation::new(0, 20);
    let mut command = operation.get_command(executor.conventions())?;
    let error = executor.execute(&mut command, None).await.unwrap_err();
    assert!(
        matches!(error, Error::DatabaseDoesNotExist { .. }),
        "{error:?}"
    );

    executor.close();
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn throws_when_updating_topology_of_not_existing_db() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let executor = RequestExecutor::create(
        &[db.server_url()],
        db.name(),
        None,
        DocumentConventions::default(),
    )?;
    let node = ServerNode::new(db.server_url(), "nope");
    let error = executor
        .update_topology(
            UpdateTopologyParameters::new(node).with_timeout(Some(Duration::from_secs(5))),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::DatabaseDoesNotExist { .. }),
        "{error:?}"
    );

    executor.close();
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_create_single_node_request_executor() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let executor = RequestExecutor::create_for_single_node_without_configuration_updates(
        db.server_url(),
        db.name(),
        None,
        DocumentConventions::default(),
    )?;
    let nodes = executor.topology_nodes().expect("a topology");
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].url, db.server_url());
    assert_eq!(nodes[0].database, db.name());

    let mut command = GetDocumentsCommand::new("users/1");
    executor.execute(&mut command, None).await?;
    assert_eq!(command.into_result(), None);
    // The first request asked the node for its tag.
    assert_eq!(
        executor.topology_nodes().unwrap()[0].cluster_tag.as_deref(),
        Some("A")
    );

    executor.close();
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn can_choose_online_node() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let executor = RequestExecutor::create(
        &["http://127.0.0.1:1", "http://127.0.0.1:2", db.server_url()],
        db.name(),
        None,
        DocumentConventions::default(),
    )?;
    let mut command = GetDocumentsCommand::new("users/1");
    executor.execute(&mut command, None).await?;
    let nodes = executor.topology_nodes().expect("a topology");
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].database, db.name());

    executor.close();
    db.delete().await?;
    Ok(())
}

#[tokio::test]
async fn fails_when_server_is_offline() {
    let executor = RequestExecutor::create(
        &["http://127.0.0.1:1"],
        "db1",
        None,
        DocumentConventions::default(),
    )
    .unwrap();
    let mut command = GetDatabaseTopologyCommand::new();
    let error = executor.execute(&mut command, None).await.unwrap_err();
    match error {
        Error::AllTopologyNodesDown { message, inner, .. } => {
            assert!(message.starts_with(
                "Failed to retrieve database topology from all known nodes.\nhttp://127.0.0.1:1 -> "
            ));
            assert_eq!(inner.len(), 1);
        }
        other => panic!("expected AllTopologyNodesDown, got {other:?}"),
    }
}

/// Loads a document and records whether the body came from the HTTP cache.
struct LoadRaw {
    id: String,
    from_cache: Option<bool>,
    body: Option<Vec<u8>>,
}

impl LoadRaw {
    fn new(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            from_cache: None,
            body: None,
        }
    }
}

impl RavenCommand for LoadRaw {
    type Result = (Option<bool>, Option<Vec<u8>>);

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/docs?id={}",
            node.url,
            node.database,
            url_encode(&self.id)
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, from_cache: bool) -> Result<()> {
        self.from_cache = Some(from_cache);
        self.body = response.map(<[u8]>::to_vec);
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        (self.from_cache, self.body)
    }
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn not_modified_responses_are_replayed_from_the_http_cache() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let store = db.store()?;
    let executor = store.request_executor(None)?;

    let mut put = PutDocumentCommand::new("users/1", None, &json!({ "Name": "John" }))?;
    executor.execute(&mut put, None).await?;

    let mut first = LoadRaw::new("users/1");
    executor.execute(&mut first, None).await?;
    let (from_cache, first_body) = first.into_result();
    assert_eq!(from_cache, Some(false));
    assert!(executor.cache().number_of_items() >= 1);

    let requests = executor.number_of_server_requests();
    let mut second = LoadRaw::new("users/1");
    executor.execute(&mut second, None).await?;
    let (from_cache, second_body) = second.into_result();
    // The server answered 304 to `If-None-Match`, and the cached body was replayed.
    assert_eq!(from_cache, Some(true));
    assert_eq!(second_body, first_body);
    assert_eq!(executor.number_of_server_requests(), requests + 1);

    // After a change the server sends the new body.
    let mut put = PutDocumentCommand::new("users/1", None, &json!({ "Name": "Jane" }))?;
    executor.execute(&mut put, None).await?;
    let mut third = LoadRaw::new("users/1");
    executor.execute(&mut third, None).await?;
    let (from_cache, third_body) = third.into_result();
    assert_eq!(from_cache, Some(false));
    let json: serde_json::Value = serde_json::from_slice(&third_body.unwrap())?;
    assert_eq!(json["Results"][0]["Name"], "Jane");

    // The typed command reads through the cache too.
    let mut get = GetDocumentsCommand::new("users/1");
    executor.execute(&mut get, None).await?;
    assert_eq!(get.into_result().unwrap().results[0]["Name"], "Jane");

    store.close().await;
    db.delete().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn cluster_request_executor_follows_the_cluster_topology() -> TestResult {
    let db = ravendb_test_driver::database().await?;
    let executor =
        ClusterRequestExecutor::create(&[db.server_url()], None, DocumentConventions::default())?;
    let operation = GetDatabaseNamesOperation::new(0, 1024);
    let mut command = ravendb_client::server_wide::operations::ServerOperation::get_command(
        &operation,
        executor.conventions(),
    )?;
    executor.execute(&mut command, None).await?;
    assert!(command.into_result().iter().any(|n| n == db.name()));
    let topology = executor.topology().expect("a topology");
    assert_eq!(topology.nodes.len(), 1);
    assert_eq!(topology.nodes[0].cluster_tag.as_deref(), Some("A"));
    assert_eq!(topology.nodes[0].database, "");

    executor.close();
    db.delete().await?;
    Ok(())
}
