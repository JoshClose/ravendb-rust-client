//! Samples for the "Data subscriptions" page (`book/src/subscriptions.md`).

// ANCHOR: model
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct Order {
    #[serde(default)]
    pub id: Option<String>,
    pub company: String,
    pub total: f64,
    #[serde(default)]
    pub shipped: bool,
}
// ANCHOR_END: model

// ANCHOR: create
use ravendb_client::documents::subscriptions::SubscriptionCreationOptions;

/// Creates two subscriptions and returns their names.
pub async fn create_subscriptions(store: &DocumentStore) -> Result<(String, String)> {
    let subscriptions = store.subscriptions();
    // Every order: the query is `from 'Orders' as doc`, the name is chosen by the server.
    let all_orders = subscriptions
        .create_for::<Order>(SubscriptionCreationOptions::new())
        .await?;
    // Large orders, with a name of our own and an RQL query.
    let large_orders = subscriptions
        .create(
            SubscriptionCreationOptions::new()
                .name("large-orders")
                .query("from Orders where Total > 100"),
        )
        .await?;
    Ok((all_orders, large_orders))
}
// ANCHOR_END: create

// ANCHOR: includes
/// A subscription that sends each order's company and its "Likes" counter along with it.
pub async fn create_with_includes(store: &DocumentStore) -> Result<String> {
    store
        .subscriptions()
        .create_for::<Order>(SubscriptionCreationOptions::new().includes(|include| {
            include
                .include_documents("Company")
                .include_counter("Likes")
        }))
        .await
}
// ANCHOR_END: includes

// ANCHOR: worker
use ravendb_client::documents::subscriptions::{
    SubscriptionBatch, SubscriptionRun, SubscriptionWorker, SubscriptionWorkerOptions,
};

/// Starts a worker that marks every order of the subscription as shipped.
pub fn ship_orders(
    store: &DocumentStore,
    subscription: &str,
) -> Result<(SubscriptionWorker<Order>, SubscriptionRun)> {
    let worker = store
        .subscriptions()
        .subscription_worker::<Order>(SubscriptionWorkerOptions::new(subscription))?;
    let run = worker.run(|batch: SubscriptionBatch<Order>| async move {
        // The session already holds the batch's orders: no request to load them.
        let mut session = batch.open_session()?;
        for item in batch.items() {
            item.result()?.write().shipped = true;
        }
        session.save_changes().await
    });
    Ok((worker, run))
}
// ANCHOR_END: worker

// ANCHOR: options
use ravendb_client::documents::subscriptions::SubscriptionOpeningStrategy;
use std::time::Duration;

/// Options for a standby worker: it waits while another worker holds the subscription.
pub fn standby_options(subscription: &str) -> Result<SubscriptionWorkerOptions> {
    SubscriptionWorkerOptions::new(subscription)
        .strategy(SubscriptionOpeningStrategy::WaitForFree)
        .max_docs_per_batch(256)
        .time_to_wait_before_connection_retry(Duration::from_secs(10))
        .with_connection_stream_timeout(Duration::from_secs(60))
}
// ANCHOR_END: options

// ANCHOR: errors
/// Runs a worker until it stops, and says why it stopped.
pub async fn process_until_stopped(store: &DocumentStore, subscription: &str) -> Result<String> {
    let worker = store
        .subscriptions()
        .subscription_worker::<Order>(SubscriptionWorkerOptions::new(subscription))?;
    let run = worker.run(|batch: SubscriptionBatch<Order>| async move {
        if batch.items().iter().any(|item| item.result().is_err()) {
            return Err(std::io::Error::other(
                "an order the subscription couldn't process",
            ));
        }
        Ok(())
    });
    match run.await {
        Ok(()) => Ok("closed".into()),
        Err(Error::SubscriptionInUse { .. }) => Ok("another worker holds it".into()),
        Err(Error::SubscriptionDoesNotExist { .. }) => Ok("it was deleted".into()),
        Err(Error::SubscriberError { source, .. }) => Ok(format!(
            "the batch processor failed: {}",
            source.map(|e| e.to_string()).unwrap_or_default()
        )),
        Err(other) => Err(other),
    }
}
// ANCHOR_END: errors

// ANCHOR: hooks
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Counts the orders the server has confirmed, and logs reconnections and the worker's end.
pub fn count_confirmed(worker: &SubscriptionWorker<Order>) -> Arc<AtomicUsize> {
    let confirmed = Arc::new(AtomicUsize::new(0));
    let counter = confirmed.clone();
    // Keep a registration to remove the handler later; dropping it keeps the handler.
    let _registration = worker.on_after_acknowledgment(move |batch| {
        counter.fetch_add(batch.number_of_items_in_batch(), Ordering::SeqCst);
        async {}
    });
    let _retries = worker.on_subscription_connection_retry(|error| {
        eprintln!("reconnecting after: {error}");
    });
    let _closed = worker.on_closed(|| eprintln!("the worker was closed"));
    confirmed
}
// ANCHOR_END: hooks

// ANCHOR: status
use ravendb_client::documents::EventRegistration;
use ravendb_client::documents::subscriptions::SubscriptionWorkerState;

/// Logs the worker's failures as they happen.
pub fn log_failures(worker: &SubscriptionWorker<Order>) -> EventRegistration {
    worker.on_state_changed(|status| {
        if matches!(
            status.state(),
            SubscriptionWorkerState::Retrying | SubscriptionWorkerState::Faulted
        ) {
            eprintln!("subscription worker: {status}");
        }
    })
}

/// Whether the worker is connected, or for how long it has been failing.
pub fn health(worker: &SubscriptionWorker<Order>) -> std::result::Result<(), String> {
    let status = worker.status();
    match status.failing_since_utc() {
        None if status.state() != SubscriptionWorkerState::Faulted => Ok(()),
        _ => Err(status.to_string()),
    }
}
// ANCHOR_END: status

// ANCHOR: manage
use ravendb_client::documents::subscriptions::SubscriptionUpdateOptions;

/// Changes a subscription's query, pauses it, resumes it and finally deletes it.
pub async fn manage(store: &DocumentStore, subscription: &str) -> Result<()> {
    let subscriptions = store.subscriptions();
    subscriptions
        .update(SubscriptionUpdateOptions::new(subscription).query("from Orders where Total > 500"))
        .await?;
    let state = subscriptions.subscription_state(subscription).await?;
    println!("{:?} runs on node {:?}", state.query, state.node_tag);

    subscriptions.disable(subscription).await?; // the workers are disconnected
    subscriptions.enable(subscription).await?;
    subscriptions.drop_connection(subscription).await?; // close every worker's connection
    for state in subscriptions.subscriptions(0, 10).await? {
        println!("{:?}", state.subscription_name);
    }
    subscriptions.delete(subscription).await
}
// ANCHOR_END: manage

// ANCHOR: tryout
use ravendb_client::documents::subscriptions::SubscriptionTryout;
use ravendb_client::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};

/// Asks the server which documents a subscription with this query would send.
pub struct TrySubscriptionCommand {
    tryout: SubscriptionTryout,
    response: Vec<u8>,
}

impl RavenCommand for TrySubscriptionCommand {
    /// The response's JSON: `{"Results": [...], "Includes": {...}}`.
    type Result = Vec<u8>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let url = format!(
            "{}/databases/{}/subscriptions/try?pageSize=10",
            node.url, node.database
        );
        Ok(RavenRequest::post(url).with_body(RequestBody::json(&self.tryout)?))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.response = response.unwrap_or_default().to_vec();
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        self.response
    }
}

/// The ids of the first documents a subscription on `query` would send.
pub async fn try_query(
    store: &DocumentStore,
    query: &str,
) -> std::result::Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
    let mut command = TrySubscriptionCommand {
        tryout: SubscriptionTryout::new(query),
        response: Vec::new(),
    };
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    let result: serde_json::Value = serde_json::from_slice(&command.into_result())?;
    let documents = result["Results"].as_array().into_iter().flatten();
    Ok(documents
        .filter_map(|document| document["@metadata"]["@id"].as_str())
        .map(str::to_owned)
        .collect())
}
// ANCHOR_END: tryout

// ANCHOR: revisions
use ravendb_client::documents::subscriptions::Revision;

/// Logs each change of an order's total, from the orders' revisions.
pub async fn watch_totals(
    store: &DocumentStore,
) -> Result<(SubscriptionWorker<Revision<Order>>, SubscriptionRun)> {
    let subscriptions = store.subscriptions();
    let name = subscriptions
        .create_for_revisions::<Order>(SubscriptionCreationOptions::new())
        .await?;
    let worker = subscriptions
        .subscription_worker_for_revisions::<Order>(SubscriptionWorkerOptions::new(name))?;
    let run = worker.run(|batch: SubscriptionBatch<Revision<Order>>| async move {
        for item in batch.items() {
            let revision = item.result()?.get();
            let before = revision.previous.map(|order| order.total);
            let after = revision.current.map(|order| order.total);
            println!("{}: {before:?} -> {after:?}", item.id());
        }
        Ok::<(), Error>(())
    });
    Ok((worker, run))
}
// ANCHOR_END: revisions

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "licensed-tests")]
    use ravendb_client::documents::operations::revisions::{
        ConfigureRevisionsOperation, RevisionsCollectionConfiguration, RevisionsConfiguration,
    };

    async fn store_orders(store: &DocumentStore) -> Result<()> {
        let mut session = store.open_session()?;
        for (i, total) in [10.0, 250.0, 1000.0].into_iter().enumerate() {
            session.store_with_id(
                Order {
                    company: "companies/1".into(),
                    total,
                    ..Order::default()
                },
                format!("orders/{}", i + 1),
            )?;
        }
        session.save_changes().await
    }

    async fn shipped(store: &DocumentStore) -> Result<usize> {
        let mut session = store.open_session()?;
        let orders = session
            .load_many::<Order, _, _>(["orders/1", "orders/2", "orders/3"])
            .await?;
        Ok(orders
            .values()
            .flatten()
            .filter(|order| order.read().shipped)
            .count())
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        store_orders(&store).await?;

        let (all_orders, large_orders) = create_subscriptions(&store).await?;
        assert_eq!(large_orders, "large-orders");
        create_with_includes(&store).await?;
        assert_eq!(store.subscriptions().subscriptions(0, 10).await?.len(), 3);

        let large = try_query(&store, "from Orders where Total > 100")
            .await
            .map_err(|e| e.to_string())?;
        assert_eq!(large, ["orders/2", "orders/3"]);

        let (worker, run) = ship_orders(&store, &all_orders)?;
        let confirmed = count_confirmed(&worker);
        let _logging = log_failures(&worker);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        while shipped(&store).await? < 3 && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(shipped(&store).await?, 3);
        while confirmed.load(Ordering::SeqCst) < 3 && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(confirmed.load(Ordering::SeqCst) >= 3);
        assert_eq!(health(&worker), Ok(()));
        worker.close().await;
        run.await?;
        assert_eq!(worker.status().state(), SubscriptionWorkerState::Stopped);

        assert!(standby_options(&large_orders).is_ok());
        assert_eq!(
            process_until_stopped(&store, "missing").await?,
            "it was deleted"
        );
        manage(&store, &large_orders).await?;
        assert_eq!(store.subscriptions().subscriptions(0, 10).await?.len(), 2);

        // Needs a license: an unlicensed server refuses revisions subscriptions.
        #[cfg(feature = "licensed-tests")]
        {
            store
                .maintenance()
                .send(ConfigureRevisionsOperation::new(
                    RevisionsConfiguration::new()
                        .collection("Orders", RevisionsCollectionConfiguration::new()),
                ))
                .await?;
            let (worker, run) = watch_totals(&store).await?;
            store_orders(&store).await?;
            worker.close().await;
            run.await?;
        }
        Ok(())
    }
}
