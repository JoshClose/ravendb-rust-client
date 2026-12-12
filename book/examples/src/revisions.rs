//! Samples for the page `book/src/document-extensions/revisions.md`.

// ANCHOR: configure
use ravendb_client::documents::operations::revisions::{
    ConfigureRevisionsOperation, RevisionsCollectionConfiguration, RevisionsConfiguration,
};
use ravendb_client::prelude::*;
use std::time::Duration;

/// Keeps revisions of orders for 30 days (at least 10 of them) and stops creating revisions
/// of logs. Collections not listed get no revisions, since there is no default.
pub async fn configure_revisions(store: &DocumentStore) -> Result<()> {
    let configuration = RevisionsConfiguration::new()
        .collection(
            "Orders",
            RevisionsCollectionConfiguration::new()
                .minimum_revisions_to_keep(10)
                .minimum_revision_age_to_keep(Duration::from_secs(30 * 24 * 60 * 60)),
        )
        .collection(
            "Logs",
            RevisionsCollectionConfiguration::new().disabled(true),
        );
    store
        .maintenance()
        .send(ConfigureRevisionsOperation::new(configuration))
        .await?;
    Ok(())
}
// ANCHOR_END: configure

// ANCHOR: bin_cleaner
use ravendb_client::documents::operations::revisions::{
    ConfigureRevisionsBinCleanerOperation, RevisionsBinConfiguration,
};

/// Removes revisions-bin entries older than a week, checking every hour.
pub async fn clean_the_bin_weekly(store: &DocumentStore) -> Result<()> {
    let configuration = RevisionsBinConfiguration::new()
        .minimum_entries_age_to_keep_in_min(7 * 24 * 60)
        .cleaner_frequency_in_sec(60 * 60);
    store
        .maintenance()
        .send(ConfigureRevisionsBinCleanerOperation::new(configuration))
        .await?;
    Ok(())
}
// ANCHOR_END: bin_cleaner

// ANCHOR: get_revisions
use ravendb_client::documents::operations::revisions::GetRevisionsOperation;
use serde_json::Value;

/// The names an order had, newest first, ten revisions at a time.
pub async fn order_history(store: &DocumentStore, id: &str) -> Result<Vec<String>> {
    let mut names = Vec::new();
    let mut start = 0;
    loop {
        let page = store
            .operations()
            .send(
                GetRevisionsOperation::<Value>::new(id)
                    .start(start)
                    .page_size(10),
            )
            .await?;
        let Some(page) = page else { break };
        for revision in &page.results {
            names.push(revision["Name"].as_str().unwrap_or_default().to_owned());
        }
        start += 10;
        if page.results.is_empty() || start >= page.total_results {
            break;
        }
    }
    Ok(names)
}
// ANCHOR_END: get_revisions

// ANCHOR: commands
use ravendb_client::documents::commands::GetRevisionsCommand;

/// The change vectors of a document's revisions, newest first, read without their content.
pub async fn revision_change_vectors(store: &DocumentStore, id: &str) -> Result<Vec<String>> {
    let mut command = GetRevisionsCommand::by_id(id, None, None).metadata_only(true);
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    let revisions = command.into_result().map(|r| r.results).unwrap_or_default();
    Ok(revisions
        .iter()
        .filter_map(|revision| revision["@metadata"]["@change-vector"].as_str())
        .map(str::to_owned)
        .collect())
}

/// The revision with this change vector, or `None` if there is none.
pub async fn revision(store: &DocumentStore, change_vector: &str) -> Result<Option<Value>> {
    let mut command = GetRevisionsCommand::by_change_vector(change_vector);
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(command
        .into_result()
        .and_then(|result| result.results.into_iter().next()))
}
// ANCHOR_END: commands

// ANCHOR: before
use ravendb_client::serde::parse_date_time;

/// The document as it was at `when` (a date such as `2026-01-31T12:00:00Z`).
pub async fn as_of(store: &DocumentStore, id: &str, when: &str) -> Result<Option<Value>> {
    let mut command = GetRevisionsCommand::before(id, parse_date_time(when)?);
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(command
        .into_result()
        .and_then(|result| result.results.into_iter().next()))
}
// ANCHOR_END: before

// ANCHOR: bin
use ravendb_client::documents::commands::GetRevisionsBinEntryCommand;

/// The ids of deleted documents that still have revisions (the first 100).
pub async fn deleted_documents(store: &DocumentStore) -> Result<Vec<String>> {
    let mut command = GetRevisionsBinEntryCommand::new(0, Some(100));
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(command
        .into_result()
        .results
        .iter()
        .filter_map(|entry| entry["@metadata"]["@id"].as_str())
        .map(str::to_owned)
        .collect())
}
// ANCHOR_END: bin

// ANCHOR: delete
use ravendb_client::documents::operations::revisions::DeleteRevisionsOperation;

/// Deletes the revisions of an order created before `cutoff`, then two specific revisions of
/// another one. Returns how many revisions went.
pub async fn trim_revisions(
    store: &DocumentStore,
    cutoff: &str,
    change_vectors: [&str; 2],
) -> Result<i64> {
    let old = store
        .maintenance()
        .send(
            DeleteRevisionsOperation::for_document("orders/1")
                .range(None, Some(parse_date_time(cutoff)?)),
        )
        .await?;
    let specific = store
        .maintenance()
        .send(DeleteRevisionsOperation::for_document("orders/2").change_vectors(change_vectors))
        .await?;
    Ok(old.total_deletes + specific.total_deletes)
}
// ANCHOR_END: delete

// ANCHOR: revert
use ravendb_client::documents::operations::revisions::RevertRevisionsByIdOperation;

/// Puts back the version of `id` saved as the revision `change_vector`.
pub async fn restore(store: &DocumentStore, id: &str, change_vector: &str) -> Result<()> {
    store
        .operations()
        .send(RevertRevisionsByIdOperation::for_document(
            id,
            change_vector,
        ))
        .await
}
// ANCHOR_END: revert

// ANCHOR: enforce
use ravendb_client::documents::operations::revisions::{
    EnforceConfigurationResult, EnforceRevisionsConfigurationOperation,
    EnforceRevisionsConfigurationParameters,
};

/// Applies the current configuration to the existing revisions of orders and returns how
/// many revisions it deleted.
pub async fn enforce_on_orders(store: &DocumentStore) -> Result<i32> {
    let operation = store
        .operations()
        .start(EnforceRevisionsConfigurationOperation::with_parameters(
            EnforceRevisionsConfigurationParameters::new().collections(["Orders"]),
        ))
        .await?;
    let Some(result) = operation.wait_for_completion().await? else {
        return Ok(0);
    };
    let result = EnforceConfigurationResult::try_from(result)?;
    Ok(result.removed_revisions)
}
// ANCHOR_END: enforce

// ANCHOR: resume
use ravendb_client::documents::operations::revisions::RevisionsOperationContinuationParameters;

/// Runs the enforcement again from where `previous` stopped, on the same node.
pub async fn resume_enforcement(
    store: &DocumentStore,
    previous: &EnforceConfigurationResult,
) -> Result<Option<EnforceConfigurationResult>> {
    let continuation = RevisionsOperationContinuationParameters::new()
        .start_from_etags(previous.last_processed_etags.clone())
        .etag_barriers(previous.etag_barriers_used.clone())
        .node_tags(previous.node_tags.clone());
    let operation = store
        .operations()
        .start(EnforceRevisionsConfigurationOperation::with_parameters(
            EnforceRevisionsConfigurationParameters::new().continuation_parameters(continuation),
        ))
        .await?;
    operation
        .wait_for_completion()
        .await?
        .map(EnforceConfigurationResult::try_from)
        .transpose()
}
// ANCHOR_END: resume

// ANCHOR: adopt
use ravendb_client::documents::operations::revisions::{
    AdoptOrphanedRevisionsOperation, AdoptOrphanedRevisionsResult,
};

/// Moves orphaned revisions into the revisions bin and returns how many documents had some.
pub async fn adopt_orphans(store: &DocumentStore) -> Result<i32> {
    let operation = store
        .operations()
        .start(AdoptOrphanedRevisionsOperation::new())
        .await?;
    match operation.wait_for_completion().await? {
        Some(result) => Ok(AdoptOrphanedRevisionsResult::try_from(result)?.adopted_count),
        None => Ok(0),
    }
}
// ANCHOR_END: adopt

// ANCHOR: throttle
/// Applies the configuration to every collection, at most 500 documents a second, so a large
/// database isn't slowed down while it runs.
pub async fn enforce_slowly(store: &DocumentStore) -> Result<i32> {
    let parameters =
        EnforceRevisionsConfigurationParameters::new().max_ops_per_second(Some(500))?;
    let operation = store
        .operations()
        .start(EnforceRevisionsConfigurationOperation::with_parameters(
            parameters,
        ))
        .await?;
    match operation.wait_for_completion().await? {
        Some(result) => Ok(EnforceConfigurationResult::try_from(result)?.removed_revisions),
        None => Ok(0),
    }
}
// ANCHOR_END: throttle

// ANCHOR: collection_stats
use ravendb_client::documents::operations::GetCollectionRevisionsStatisticsOperation;

/// Prints how many revisions each collection has.
pub async fn print_revision_counts(store: &DocumentStore) -> Result<i64> {
    let stats = store
        .maintenance()
        .send(GetCollectionRevisionsStatisticsOperation::new())
        .await?;
    for (collection, count) in &stats.collections {
        println!("{collection}: {count} revisions");
    }
    Ok(stats.count_of_revisions)
}
// ANCHOR_END: collection_stats

// ANCHOR: session_read
use ravendb_client::documents::session::ForceRevisionStrategy;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct Order {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
}

/// The names an order had, newest first, read through the session.
pub async fn order_names(store: &DocumentStore, id: &str) -> Result<Vec<String>> {
    let mut session = store.open_session()?;
    let count = session.advanced().revisions().get_count_for(id).await?;
    let revisions = session
        .advanced()
        .revisions()
        .get_for::<Order>(id)
        .page_size(count.clamp(1, 1024) as i32)
        .await?;
    // Revisions are read-only snapshots: the session never saves changes made to them.
    Ok(revisions
        .iter()
        .map(|order| order.read().name.clone())
        .collect())
}

/// The order as it was at `when`, and the change vector of that revision.
pub async fn order_as_of(
    store: &DocumentStore,
    id: &str,
    when: &str,
) -> Result<Option<(String, String)>> {
    let mut session = store.open_session()?;
    let Some(order) = session
        .advanced()
        .revisions()
        .get_before::<Order>(id, parse_date_time(when)?)
        .await?
    else {
        return Ok(None);
    };
    let change_vector = session
        .advanced()
        .change_vector_for(&order)?
        .unwrap_or_default();
    let name = order.read().name.clone();
    Ok(Some((name, change_vector)))
}
// ANCHOR_END: session_read

// ANCHOR: session_force
/// Renames an order, keeping a revision of it as it was before, even in a collection
/// without revisions configured.
pub async fn rename_with_snapshot(store: &DocumentStore, id: &str, name: &str) -> Result<()> {
    let mut session = store.open_session()?;
    let order = session.load::<Order>(id).await?.expect("the order exists");
    session
        .advanced()
        .revisions()
        .force_revision_creation_for(&order, ForceRevisionStrategy::Before)?;
    order.write().name = name.to_owned();
    session.save_changes().await
}
// ANCHOR_END: session_force

// ANCHOR: session_lazy
/// The revisions of two orders and the metadata of a third, in one request.
pub async fn three_histories(
    store: &DocumentStore,
    ids: [&str; 3],
) -> Result<(usize, usize, usize)> {
    let mut session = store.open_session()?;
    let first = session
        .advanced()
        .revisions()
        .lazily()
        .get_for::<Order>(ids[0]);
    let second = session
        .advanced()
        .revisions()
        .lazily()
        .get_for::<Order>(ids[1]);
    let third = session
        .advanced()
        .revisions()
        .lazily()
        .get_metadata_for(ids[2]);
    // The first value runs all three.
    let first = first.value(&mut session).await?;
    let second = second.value(&mut session).await?;
    let third = third.value(&mut session).await?;
    assert_eq!(session.advanced().number_of_requests(), 1);
    Ok((first.len(), second.len(), third.len()))
}
// ANCHOR_END: session_lazy

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::documents::commands::{DeleteDocumentCommand, PutDocumentCommand};
    use serde_json::json;

    async fn put(store: &DocumentStore, id: &str, collection: &str, name: &str) -> Result<()> {
        let document = json!({ "Name": name, "@metadata": { "@collection": collection } });
        let mut put = PutDocumentCommand::new(id, None, &document)?;
        store.request_executor(None)?.execute(&mut put, None).await
    }

    #[test]
    fn dates_parse_with_or_without_a_fraction() {
        assert!(parse_date_time("2026-01-31T12:00:00Z").is_ok());
        assert!(parse_date_time("2026-01-31T12:00:00.1234567Z").is_ok());
        assert!(parse_date_time("yesterday").is_err());
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        // A server without a license may refuse the configuration.
        match configure_revisions(&store).await {
            Err(Error::LicenseLimit { .. }) => {
                eprintln!("skipping the revisions samples: the server's license refuses them");
                return Ok(());
            }
            other => other?,
        }
        clean_the_bin_weekly(&store).await?;

        for name in ["one", "two", "three"] {
            put(&store, "orders/1", "Orders", name).await?;
            put(&store, "orders/2", "Orders", name).await?;
        }
        put(&store, "logs/1", "Logs", "log").await?;

        assert_eq!(
            order_history(&store, "orders/1").await?,
            ["three", "two", "one"]
        );
        assert!(order_history(&store, "logs/1").await?.is_empty());

        let change_vectors = revision_change_vectors(&store, "orders/1").await?;
        assert_eq!(change_vectors.len(), 3);
        let oldest = revision(&store, &change_vectors[2])
            .await?
            .expect("a revision");
        assert_eq!(oldest["Name"], "one");
        assert!(revision(&store, "A:1-missing").await?.is_none());

        let now = "2100-01-01T00:00:00Z";
        assert_eq!(
            as_of(&store, "orders/1", now).await?.expect("a revision")["Name"],
            "three"
        );

        restore(&store, "orders/1", &change_vectors[2]).await?;
        assert_eq!(order_history(&store, "orders/1").await?[0], "one");

        let other = revision_change_vectors(&store, "orders/2").await?;
        let deleted = trim_revisions(&store, now, [&other[1], &other[2]]).await?;
        assert_eq!(deleted, 4 + 2);

        assert_eq!(enforce_on_orders(&store).await?, 0);
        let first = store
            .operations()
            .start(EnforceRevisionsConfigurationOperation::new())
            .await?
            .wait_for_completion()
            .await?
            .expect("a result");
        let first = EnforceConfigurationResult::try_from(first)?;
        let resumed = resume_enforcement(&store, &first).await?.expect("a result");
        assert_eq!(resumed.removed_revisions, 0);
        assert_eq!(enforce_slowly(&store).await?, 0);
        // The trim deleted every revision of orders/1; orders/2 has one left.
        assert_eq!(print_revision_counts(&store).await?, 1);

        let mut delete = DeleteDocumentCommand::new("orders/2", None);
        store
            .request_executor(None)?
            .execute(&mut delete, None)
            .await?;
        assert_eq!(deleted_documents(&store).await?, ["orders/2"]);
        assert_eq!(adopt_orphans(&store).await?, 0);

        store.close().await;
        db.delete().await?;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_session_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        {
            let mut session = store.open_session()?;
            for id in ["orders/1", "orders/2", "orders/3"] {
                session.store_with_id(
                    Order {
                        id: None,
                        name: "first".to_owned(),
                    },
                    id,
                )?;
            }
            session.save_changes().await?;
        }
        // No revisions are configured: forcing one still creates it.
        rename_with_snapshot(&store, "orders/1", "second").await?;
        assert_eq!(order_names(&store, "orders/1").await?, ["first"]);
        let (name, change_vector) = order_as_of(&store, "orders/1", "2100-01-01T00:00:00Z")
            .await?
            .expect("a revision");
        assert_eq!(name, "first");
        assert!(!change_vector.is_empty());
        assert_eq!(
            three_histories(&store, ["orders/1", "orders/2", "orders/3"]).await?,
            (1, 0, 0)
        );
        Ok(())
    }
}
