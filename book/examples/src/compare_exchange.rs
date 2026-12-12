//! Samples for the "Compare exchange" page (`book/src/compare-exchange.md`).

// ANCHOR: reserve
use ravendb_client::documents::operations::compare_exchange::{
    GetCompareExchangeValueOperation, PutCompareExchangeValueOperation,
};
use ravendb_client::prelude::*;

/// Reserves `email` for `user_id`. Returns `false` if another user has it.
pub async fn reserve_email(store: &DocumentStore, email: &str, user_id: &str) -> Result<bool> {
    let key = format!("emails/{email}");
    // Index 0 means "create": the put fails if the key already exists.
    let result = store
        .operations()
        .send(PutCompareExchangeValueOperation::new(
            key,
            user_id.to_owned(),
            0,
        ))
        .await?;
    Ok(result.successful)
}

/// Who has `email`, if anyone.
pub async fn email_owner(store: &DocumentStore, email: &str) -> Result<Option<String>> {
    let entry = store
        .operations()
        .send(GetCompareExchangeValueOperation::<String>::new(format!(
            "emails/{email}"
        ))?)
        .await?;
    Ok(entry.and_then(|entry| entry.value))
}
// ANCHOR_END: reserve

// ANCHOR: update
/// Moves `email` to `new_user_id`, but only if nobody changed it since it was read.
pub async fn transfer_email(store: &DocumentStore, email: &str, new_user_id: &str) -> Result<bool> {
    let key = format!("emails/{email}");
    let Some(current) = store
        .operations()
        .send(GetCompareExchangeValueOperation::<String>::new(
            key.clone(),
        )?)
        .await?
    else {
        return Ok(false);
    };
    let result = store
        .operations()
        .send(PutCompareExchangeValueOperation::new(
            key,
            new_user_id.to_owned(),
            current.index,
        ))
        .await?;
    // On a concurrent change, `result.value` and `result.index` are the current ones.
    Ok(result.successful)
}
// ANCHOR_END: update

// ANCHOR: list_delete
use ravendb_client::documents::operations::compare_exchange::{
    DeleteCompareExchangeValueOperation, GetCompareExchangeValuesOperation,
};

/// Releases every reserved email, page by page, and returns how many there were.
pub async fn release_all_emails(store: &DocumentStore) -> Result<usize> {
    let mut released = 0;
    loop {
        let page = store
            .operations()
            .send(
                GetCompareExchangeValuesOperation::<String>::starts_with("emails/").page_size(100),
            )
            .await?;
        if page.is_empty() {
            return Ok(released);
        }
        for (key, entry) in page {
            let result = store
                .operations()
                .send(DeleteCompareExchangeValueOperation::<String>::new(
                    key,
                    entry.index,
                ))
                .await?;
            if result.successful {
                released += 1;
            }
        }
    }
}
// ANCHOR_END: list_delete

// ANCHOR: metadata
use serde_json::{Map, Value};

/// Reserves `key` for a day: the server deletes the entry after `@expires`.
pub async fn reserve_for_a_day(store: &DocumentStore, key: &str, expires: &str) -> Result<bool> {
    let mut metadata = Map::new();
    metadata.insert("@expires".to_owned(), Value::from(expires));
    let result = store
        .operations()
        .send(PutCompareExchangeValueOperation::new(key, true, 0).metadata(metadata))
        .await?;
    Ok(result.successful)
}
// ANCHOR_END: metadata

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_keys_fail_before_sending() {
        assert!(GetCompareExchangeValueOperation::<String>::new("").is_err());
        assert!(GetCompareExchangeValuesOperation::<String>::new(Vec::<String>::new()).is_err());
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;

        assert!(reserve_email(&store, "jane@example.com", "users/1").await?);
        assert!(!reserve_email(&store, "jane@example.com", "users/2").await?);
        assert!(reserve_email(&store, "john@example.com", "users/3").await?);
        assert_eq!(
            email_owner(&store, "jane@example.com").await?.as_deref(),
            Some("users/1")
        );
        assert!(transfer_email(&store, "jane@example.com", "users/2").await?);
        assert_eq!(
            email_owner(&store, "jane@example.com").await?.as_deref(),
            Some("users/2")
        );
        assert_eq!(release_all_emails(&store).await?, 2);
        assert!(email_owner(&store, "jane@example.com").await?.is_none());
        assert!(reserve_for_a_day(&store, "locks/report", "2099-01-01T00:00:00.0000000Z").await?);

        store.close().await;
        db.delete().await?;
        Ok(())
    }
}
