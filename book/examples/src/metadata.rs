//! Samples for the "Document metadata" page (`book/src/client-api/metadata.md`).

// ANCHOR: model
use ravendb_client::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct Article {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
}
// ANCHOR_END: model

// ANCHOR: read
/// The collection of a document and when it was last written, from its metadata.
pub async fn describe(store: &DocumentStore, id: &str) -> Result<Option<String>> {
    let mut session = store.open_session()?;
    let Some(article) = session.load::<Article>(id).await? else {
        return Ok(None);
    };
    let metadata = session.advanced().metadata_for(&article)?;
    let collection = metadata.get_string("@collection").unwrap_or("@empty");
    let modified = metadata.get_string("@last-modified").unwrap_or("never");
    let custom_keys = metadata.keys().filter(|key| !key.starts_with('@')).count();
    Ok(Some(format!(
        "{collection}, last modified {modified}, {custom_keys} custom keys"
    )))
}
// ANCHOR_END: read

// ANCHOR: write
/// Records a review in the article's metadata. The article itself doesn't change.
pub async fn review(store: &DocumentStore, id: &str, reviewer: &str) -> Result<bool> {
    let mut session = store.open_session()?;
    let Some(article) = session.load::<Article>(id).await? else {
        return Ok(false);
    };
    let mut metadata = session.advanced().metadata_for(&article)?;
    metadata.insert("Reviewed".to_owned(), true.into());
    metadata.insert(
        "Review".to_owned(),
        json!({
            "By": reviewer,
            "Stars": 3,
            "Rounds": [{ "Stars": 2 }, { "Stars": 3 }],
        }),
    );
    metadata.remove("Draft");
    session.save_changes().await?;
    Ok(true)
}
// ANCHOR_END: write

// ANCHOR: nested
/// Adds a star to the review and closes its rounds. Returns the new number of stars.
pub async fn add_star(store: &DocumentStore, id: &str) -> Result<Option<i64>> {
    let mut session = store.open_session()?;
    let Some(article) = session.load::<Article>(id).await? else {
        return Ok(None);
    };
    let mut metadata = session.advanced().metadata_for(&article)?;
    // Reading: a nested object has the same typed getters.
    let reviewer = metadata
        .get_object("Review")
        .and_then(|review| review.get_string("By"));
    if reviewer.is_none() {
        return Ok(None);
    }
    // Changing: reach the nested object through the dictionary, so the session knows.
    let Some(review) = metadata.get_object_mut("Review") else {
        return Ok(None);
    };
    let stars = review.get_i64("Stars").unwrap_or(0) + 1;
    review.insert("Stars".to_owned(), stars.into());
    for round in review.get_objects_mut("Rounds").unwrap_or_default() {
        round.insert("Closed".to_owned(), true.into());
    }
    session.save_changes().await?;
    Ok(Some(stars))
}
// ANCHOR_END: nested

// ANCHOR: changes
/// What `save_changes` would write after some metadata edits, one line per change.
pub async fn pending_changes(store: &DocumentStore, id: &str) -> Result<Vec<String>> {
    let mut session = store.open_session()?;
    let Some(article) = session.load::<Article>(id).await? else {
        return Ok(Vec::new());
    };
    let mut metadata = session.advanced().metadata_for(&article)?;
    // The value it already has: not a change.
    metadata.insert("Reviewed".to_owned(), true.into());
    metadata.insert("Stage".to_owned(), "published".into());
    if let Some(review) = metadata.get_object_mut("Review") {
        review.remove("By");
    }
    let mut changes: Vec<String> = session
        .advanced()
        .what_changed_for(&article)?
        .iter()
        .map(|change| format!("{} ({:?})", change.field_full_name(), change.change))
        .collect();
    changes.sort();
    Ok(changes)
}
// ANCHOR_END: changes

// ANCHOR: plain_maps
/// The names of a document's attachments, from its metadata: the metadata of a revision,
/// of a subscription item, of a stream result or of an event.
pub fn attachment_names(metadata: &Map<String, Value>) -> Vec<&str> {
    metadata
        .get_objects("@attachments")
        .unwrap_or_default()
        .into_iter()
        .filter_map(|attachment| attachment.get_string("Name"))
        .collect()
}
// ANCHOR_END: plain_maps

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_names_come_from_any_metadata_map() {
        let metadata = json!({
            "@id": "articles/1",
            "@attachments": [
                { "Name": "cover.png", "Size": 3, "ContentType": "image/png" },
                { "Name": "notes.txt", "Size": 5, "ContentType": "text/plain" }
            ]
        });
        let metadata = metadata.as_object().expect("an object");
        assert_eq!(attachment_names(metadata), ["cover.png", "notes.txt"]);
        assert!(attachment_names(&Map::new()).is_empty());
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_metadata_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        let id = "articles/1";
        {
            let mut session = store.open_session()?;
            let article = session.store_with_id(
                Article {
                    id: None,
                    title: "Metadata".into(),
                },
                id,
            )?;
            session
                .advanced()
                .metadata_for(&article)?
                .insert("Draft".to_owned(), true.into());
            session.save_changes().await?;
        }

        let description = describe(&store, id).await?.expect("exists");
        assert!(
            description.starts_with("Articles, last modified 2"),
            "{description}"
        );
        // `Draft` and the type name.
        assert!(description.ends_with(", 2 custom keys"), "{description}");
        assert_eq!(describe(&store, "articles/404").await?, None);

        assert!(review(&store, id, "ayende").await?);
        assert!(!review(&store, "articles/404", "ayende").await?);
        assert_eq!(add_star(&store, id).await?, Some(4));
        assert_eq!(add_star(&store, "articles/404").await?, None);

        let mut session = store.open_session()?;
        let article = session.load::<Article>(id).await?.expect("exists");
        let metadata = session.advanced().metadata_for(&article)?;
        assert_eq!(metadata.get_bool("Reviewed"), Some(true));
        assert!(!metadata.contains_key("Draft"));
        assert_eq!(
            metadata.get("Review"),
            Some(&json!({
                "By": "ayende",
                "Stars": 4,
                "Rounds": [
                    { "Stars": 2, "Closed": true },
                    { "Stars": 3, "Closed": true }
                ],
            }))
        );
        assert!(attachment_names(&metadata).is_empty());

        assert_eq!(
            pending_changes(&store, id).await?,
            [
                "@metadata.Review.By (RemovedField)",
                "@metadata.Stage (NewField)"
            ]
        );
        store.close().await;
        Ok(())
    }
}
