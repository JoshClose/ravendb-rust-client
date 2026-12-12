//! Samples for the "Changes API" page (`book/src/client-api/changes.md`).

// ANCHOR: single_document
use futures_util::StreamExt;
use ravendb_client::documents::changes::DocumentChangeTypes;
use ravendb_client::prelude::*;

/// Waits for the next change to `id` and returns its change vector.
pub async fn wait_for_document_change(store: &DocumentStore, id: &str) -> Result<Option<String>> {
    let changes = store.changes(None)?;
    let mut document = changes.for_document(id)?;
    // The server confirms the subscription; changes made before this aren't reported.
    document.ensure_subscribed_now().await?;

    while let Some(change) = document.next().await {
        let change = change?;
        if change.change_type == DocumentChangeTypes::Put {
            return Ok(change.change_vector);
        }
    }
    Ok(None) // the changes were closed
}
// ANCHOR_END: single_document

// ANCHOR: collection
use ravendb_client::documents::changes::DocumentChange;

/// Collects the next `count` changes to documents of the `Orders` collection.
pub async fn watch_orders(store: &DocumentStore, count: usize) -> Result<Vec<DocumentChange>> {
    let changes = store.changes(None)?;
    let orders = changes.for_documents_in_collection("Orders")?;
    orders.ensure_subscribed_now().await?;
    orders
        .take(count)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect()
}
// ANCHOR_END: collection

// ANCHOR: background
use tokio::task::JoinHandle;

/// Logs every change to documents whose id starts with `prefix`, until the store closes.
pub async fn log_changes(store: &DocumentStore, prefix: &str) -> Result<JoinHandle<()>> {
    let changes = store.changes(None)?;
    let _status = changes.on_connection_status_changed(|connected| {
        println!("changes connected: {connected}");
    });
    let mut documents = changes.for_documents_starting_with(prefix)?;
    documents.ensure_subscribed_now().await?;

    Ok(tokio::spawn(async move {
        while let Some(change) = documents.next().await {
            match change {
                Ok(change) => println!("{change}"),
                // The connection reconnects by itself; errors are only reported.
                Err(error) => eprintln!("changes error: {error}"),
            }
        }
    }))
}
// ANCHOR_END: background

// ANCHOR: counters
use ravendb_client::documents::changes::CounterChange;

/// Returns the next change to a counter of `document_id`.
pub async fn next_counter_change(
    store: &DocumentStore,
    document_id: &str,
) -> Result<Option<CounterChange>> {
    let changes = store.changes(None)?;
    let mut counters = changes.for_counters_of_document(document_id)?;
    counters.ensure_subscribed_now().await?;
    counters.next().await.transpose()
}
// ANCHOR_END: counters

// ANCHOR: operations
use ravendb_client::documents::operations::{DeleteByQueryOperation, OperationStatus};

/// Deletes the `Logs` collection and prints the status changes of the operation.
pub async fn delete_logs(store: &DocumentStore) -> Result<()> {
    let (_, node) = store.request_executor(None)?.preferred_node().await?;
    let tag = node.cluster_tag.unwrap_or_default();
    let changes = store.changes_for_node(None, &tag)?;
    let mut operations = changes.for_all_operations()?;
    operations.ensure_subscribed_now().await?;

    let operation = store
        .operations()
        .start(DeleteByQueryOperation::new("from Logs"))
        .await?;
    while let Some(change) = operations.next().await {
        let change = change?;
        if change.operation_id == operation.id() {
            println!("{change}");
            if change.state.status != OperationStatus::InProgress {
                break;
            }
        }
    }
    Ok(())
}
// ANCHOR_END: operations

// ANCHOR: polling
use ravendb_client::documents::operations::OperationStatusFetchMode;

/// A store whose operation handles poll instead of using the Changes API.
pub fn polling_store(url: &str, database: &str) -> Result<DocumentStore> {
    DocumentStore::builder()
        .urls([url])
        .database(database)
        .conventions(
            DocumentConventions::builder()
                .operation_status_fetch_mode(OperationStatusFetchMode::Polling)
                .build()?,
        )
        .initialize()
}
// ANCHOR_END: polling

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::documents::commands::PutDocumentCommand;
    use ravendb_client::documents::commands::batches::{
        CountersBatchCommandData, SingleNodeBatchCommand,
    };
    use ravendb_client::documents::operations::counters::CounterOperation;
    use serde_json::json;
    use std::time::Duration;

    async fn put(store: &DocumentStore, id: &str, collection: &str) -> Result<()> {
        let document = json!({ "Name": id, "@metadata": { "@collection": collection } });
        let mut put = PutDocumentCommand::new(id, None, &document)?;
        store.request_executor(None)?.execute(&mut put, None).await
    }

    #[test]
    fn polling_is_a_convention() {
        let store = polling_store("http://localhost:8080", "Northwind").unwrap();
        assert_eq!(
            store.conventions().operation_status_fetch_mode(),
            OperationStatusFetchMode::Polling
        );
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        let timeout = Duration::from_secs(15);

        let waiting = tokio::spawn({
            let store = store.clone();
            async move { wait_for_document_change(&store, "users/1").await }
        });
        let orders = tokio::spawn({
            let store = store.clone();
            async move { watch_orders(&store, 2).await }
        });
        let logger = log_changes(&store, "users/").await?;
        // Let both subscriptions reach the server before writing.
        store.changes(None)?.ensure_connected_now().await?;
        tokio::time::sleep(Duration::from_millis(500)).await;
        put(&store, "users/1", "Users").await?;
        put(&store, "orders/1", "Orders").await?;
        put(&store, "orders/2", "Orders").await?;
        assert!(tokio::time::timeout(timeout, waiting).await???.is_some());
        assert_eq!(tokio::time::timeout(timeout, orders).await???.len(), 2);

        let counter = tokio::spawn({
            let store = store.clone();
            async move { next_counter_change(&store, "users/1").await }
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        let mut increment = SingleNodeBatchCommand::new(
            store.conventions(),
            vec![Box::new(CountersBatchCommandData::new(
                "users/1",
                vec![CounterOperation::increment("Likes", 1)],
            )?)],
        );
        store
            .request_executor(None)?
            .execute(&mut increment, None)
            .await?;
        let change = tokio::time::timeout(timeout, counter).await???;
        assert_eq!(change.and_then(|c| c.name).as_deref(), Some("Likes"));

        put(&store, "logs/1", "Logs").await?;
        tokio::time::timeout(timeout, delete_logs(&store)).await??;

        store.close().await;
        // Closing the store ends the logger's stream.
        tokio::time::timeout(timeout, logger).await??;
        Ok(())
    }
}
