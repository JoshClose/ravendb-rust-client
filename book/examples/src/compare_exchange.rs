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

// ANCHOR: session
use ravendb_client::documents::session::{SessionOptions, TransactionMode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, Document)]
#[serde(rename_all = "PascalCase")]
pub struct Account {
    #[serde(default)]
    pub id: Option<String>,
    pub email: String,
    /// The key of the email's reservation, so loads can include it.
    pub email_key: String,
}

fn cluster_wide() -> SessionOptions {
    SessionOptions::new().transaction_mode(TransactionMode::ClusterWide)
}

/// Creates the account and reserves its email in one cluster-wide transaction: if the
/// email is taken, nothing is saved.
pub async fn sign_up(store: &DocumentStore, id: &str, email: &str) -> Result<bool> {
    let mut session = store.open_session_with(cluster_wide())?;
    let email_key = format!("emails/{email}");
    session
        .advanced()
        .cluster_transaction()
        .create_compare_exchange_value(email_key.as_str(), id.to_owned())?;
    session.store_with_id(
        Account {
            id: None,
            email: email.to_owned(),
            email_key,
        },
        id,
    )?;
    match session.save_changes().await {
        Ok(()) => Ok(true),
        Err(Error::ClusterTransactionConcurrency { .. }) => Ok(false),
        Err(error) => Err(error),
    }
}
// ANCHOR_END: session

// ANCHOR: session_change
/// Moves the account to `new_email`: releases the old reservation and takes the new one
/// together with the document change.
pub async fn change_email(store: &DocumentStore, id: &str, new_email: &str) -> Result<bool> {
    let mut session = store.open_session_with(cluster_wide())?;
    let Some(account) = session.load::<Account>(id).await? else {
        return Ok(false);
    };
    let old_key = account.read().email_key.clone();
    let new_key = format!("emails/{new_email}");
    let mut cluster = session.advanced().cluster_transaction();
    // Tracked like a document: reading the key again in this session needs no request.
    if let Some(reservation) = cluster
        .get_compare_exchange_value::<String>(old_key)
        .await?
    {
        cluster.delete_tracked_compare_exchange_value(&reservation)?;
    }
    cluster.create_compare_exchange_value(new_key.as_str(), id.to_owned())?;
    account.modify(|a| {
        a.email = new_email.to_owned();
        a.email_key = new_key;
    });
    match session.save_changes().await {
        Ok(()) => Ok(true),
        Err(Error::ClusterTransactionConcurrency { .. }) => Ok(false),
        Err(error) => Err(error),
    }
}
// ANCHOR_END: session_change

// ANCHOR: session_include
/// Loads the account with its reservation in one request.
pub async fn account_and_reservation(
    store: &DocumentStore,
    id: &str,
) -> Result<Option<(Account, Option<String>)>> {
    let mut session = store.open_session_with(cluster_wide())?;
    let Some(account) = session
        .load::<Account>(id)
        .include_compare_exchange_value("EmailKey")
        .await?
    else {
        return Ok(None);
    };
    let email_key = account.read().email_key.clone();
    // The include made this a lookup in the session, not a request:
    let reservation = session
        .advanced()
        .cluster_transaction()
        .get_compare_exchange_value::<String>(email_key)
        .await?;
    debug_assert_eq!(session.advanced().number_of_requests(), 1);
    Ok(Some((account.get(), reservation.and_then(|r| r.get()))))
}
// ANCHOR_END: session_include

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

        assert!(sign_up(&store, "accounts/1", "ann@example.com").await?);
        assert!(!sign_up(&store, "accounts/2", "ann@example.com").await?);
        assert!(change_email(&store, "accounts/1", "anne@example.com").await?);
        assert!(email_owner(&store, "ann@example.com").await?.is_none());
        assert!(sign_up(&store, "accounts/2", "ann@example.com").await?);
        let (account, reservation) = account_and_reservation(&store, "accounts/1")
            .await?
            .expect("stored");
        assert_eq!(account.email, "anne@example.com");
        assert_eq!(reservation.as_deref(), Some("accounts/1"));

        store.close().await;
        db.delete().await?;
        Ok(())
    }
}
