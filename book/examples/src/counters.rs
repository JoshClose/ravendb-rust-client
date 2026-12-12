//! Samples for the "Counters" page (`book/src/document-extensions/counters.md`).

// ANCHOR: session
use ravendb_client::DocumentStore as Store;

/// Counts a like and a view of `post_id` in a session, then reads the new totals (no request:
/// `save_changes` returned them).
pub async fn like_in_session(store: &Store, post_id: &str) -> ravendb_client::Result<(i64, i64)> {
    let mut session = store.open_session()?;
    let mut counters = session.counters_for(post_id);
    counters.increment("likes", 1)?;
    counters.increment("views", 1)?;
    session.save_changes().await?;

    let mut counters = session.counters_for(post_id);
    let likes = counters.get("likes").await?.unwrap_or_default();
    let views = counters.get("views").await?.unwrap_or_default();
    Ok((likes, views))
}
// ANCHOR_END: session

// ANCHOR: include
/// A post with its `likes` counter, loaded in one request.
#[derive(Debug, serde::Serialize, serde::Deserialize, ravendb_client::Document)]
#[serde(rename_all = "PascalCase")]
pub struct Post {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
}

/// The title and likes of `post_id`, read with one request.
pub async fn post_with_likes(
    store: &Store,
    post_id: &str,
) -> ravendb_client::Result<Option<(String, Option<i64>)>> {
    let mut session = store.open_session()?;
    let Some(post) = session
        .load::<Post>(post_id)
        .include_counter("likes")
        .await?
    else {
        return Ok(None);
    };
    // Served from the session: the include brought the counter.
    let likes = session.counters_for_entity(&post).get("likes").await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(Some((post.read().title.clone(), likes)))
}
// ANCHOR_END: include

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

        assert_eq!(like_in_session(&store, "posts/1").await?, (3, 3));
        assert_eq!(
            post_with_likes(&store, "posts/1").await?,
            Some(("Hello".to_owned(), Some(3)))
        );
        assert_eq!(post_with_likes(&store, "posts/2").await?, None);

        store.close().await;
        db.delete().await?;
        Ok(())
    }
}
