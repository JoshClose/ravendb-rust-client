//! Samples for the "Counters" page (`book/src/document-extensions/counters.md`).

// ANCHOR: increment
use ravendb_client::documents::operations::counters::{
    CounterBatch, CounterBatchOperation, CounterOperation, DocumentCountersOperation,
};
use ravendb_client::prelude::*;

/// Counts a like and a view of `post_id`, and removes its `flagged` counter.
pub async fn record_activity(store: &DocumentStore, post_id: &str) -> Result<()> {
    let batch = CounterBatch::new(vec![DocumentCountersOperation::new(
        post_id,
        vec![
            CounterOperation::increment("likes", 1),
            CounterOperation::increment("views", 1),
            CounterOperation::delete("flagged"),
        ],
    )]);
    store
        .operations()
        .send(CounterBatchOperation::new(batch))
        .await?;
    Ok(())
}
// ANCHOR_END: increment

// ANCHOR: read
use ravendb_client::documents::operations::counters::GetCountersOperation;

/// The value of `counter` on `post_id`; `None` if the counter doesn't exist.
pub async fn counter_value(
    store: &DocumentStore,
    post_id: &str,
    counter: &str,
) -> Result<Option<i64>> {
    let detail = store
        .operations()
        .send(GetCountersOperation::single(post_id, counter))
        .await?;
    Ok(detail
        .and_then(|detail| detail.counters.into_iter().next().flatten())
        .map(|counter| counter.total_value))
}

/// Every counter of `post_id`, by name.
pub async fn all_counters(store: &DocumentStore, post_id: &str) -> Result<Vec<(String, i64)>> {
    let detail = store
        .operations()
        .send(GetCountersOperation::all(post_id))
        .await?;
    Ok(detail
        .map(|detail| detail.counters)
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .filter_map(|counter| Some((counter.counter_name?, counter.total_value)))
        .collect())
}
// ANCHOR_END: read

// ANCHOR: full
/// The value of `likes` on each node of the cluster, by database id.
pub async fn likes_per_node(store: &DocumentStore, post_id: &str) -> Result<Vec<(String, i64)>> {
    let detail = store
        .operations()
        .send(GetCountersOperation::single(post_id, "likes").return_full_results(true))
        .await?;
    let values = detail
        .and_then(|detail| detail.counters.into_iter().next().flatten())
        .and_then(|counter| counter.counter_values)
        .unwrap_or_default();
    Ok(values.into_iter().collect())
}
// ANCHOR_END: full

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::documents::commands::PutDocumentCommand;
    use serde_json::json;

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        let mut put = PutDocumentCommand::new(
            "posts/1",
            None,
            &json!({ "Title": "Hello", "@metadata": { "@collection": "Posts" } }),
        )?;
        store
            .request_executor(None)?
            .execute(&mut put, None)
            .await?;

        record_activity(&store, "posts/1").await?;
        record_activity(&store, "posts/1").await?;
        assert_eq!(counter_value(&store, "posts/1", "likes").await?, Some(2));
        assert_eq!(counter_value(&store, "posts/1", "flagged").await?, None);
        let mut all = all_counters(&store, "posts/1").await?;
        all.sort();
        assert_eq!(all, [("likes".to_owned(), 2), ("views".to_owned(), 2)]);
        let per_node = likes_per_node(&store, "posts/1").await?;
        assert_eq!(per_node.iter().map(|(_, v)| v).sum::<i64>(), 2);

        store.close().await;
        db.delete().await?;
        Ok(())
    }
}
