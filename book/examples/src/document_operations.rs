//! Samples for the "Document operations" page (`book/src/client-api/document-operations.md`).

// ANCHOR: statistics
use ravendb_client::documents::operations::{
    GetCollectionStatisticsOperation, GetDetailedStatisticsOperation,
    GetEssentialStatisticsOperation,
};
use ravendb_client::prelude::*;

/// Prints what the database holds.
pub async fn describe_database(store: &DocumentStore) -> Result<()> {
    let maintenance = store.maintenance();

    let essential = maintenance
        .send(GetEssentialStatisticsOperation::new())
        .await?;
    println!(
        "{} documents, {} indexes",
        essential.count_of_documents, essential.count_of_indexes
    );

    // The detailed statistics dereference to `DatabaseStatistics`.
    let detailed = maintenance
        .send(GetDetailedStatisticsOperation::new())
        .await?;
    println!(
        "{} compare exchange entries, {} identities, database id {:?}",
        detailed.count_of_compare_exchange, detailed.count_of_identities, detailed.database_id
    );

    let collections = maintenance
        .send(GetCollectionStatisticsOperation::new())
        .await?;
    for (collection, count) in &collections.collections {
        println!("{collection}: {count}");
    }
    Ok(())
}
// ANCHOR_END: statistics

// ANCHOR: patch
use ravendb_client::documents::operations::{PatchOperation, PatchRequest, PatchStatus};

/// Adds `amount` to a product's stock, creating the product if it doesn't exist.
pub async fn add_stock(
    store: &DocumentStore,
    product_id: &str,
    amount: i64,
) -> Result<PatchStatus> {
    let patch = PatchRequest::new("this.Stock += args.amount;").with_value("amount", amount);
    let create = PatchRequest::new(
        "this.Stock = args.amount; this['@metadata'] = { '@collection': 'Products' };",
    )
    .with_value("amount", amount);
    store
        .operations()
        .send_patch(PatchOperation::new(product_id, patch)?.patch_if_missing(create))
        .await
}
// ANCHOR_END: patch

// ANCHOR: patch_document
use serde_json::Value;

/// Renames a product and returns the patched document.
pub async fn rename_product(
    store: &DocumentStore,
    product_id: &str,
    name: &str,
) -> Result<Option<Value>> {
    let patch = PatchRequest::new("this.Name = args.name;").with_value("name", name);
    let result = store
        .operations()
        .send_patch_for::<Value>(PatchOperation::new(product_id, patch)?)
        .await?;
    Ok(result.document)
}
// ANCHOR_END: patch_document

// ANCHOR: patch_debug
/// Runs a patch without saving it and returns its `output(...)` lines.
pub async fn dry_run(store: &DocumentStore, product_id: &str) -> Result<Option<Value>> {
    let patch = PatchRequest::new("output('stock was ' + this.Stock); this.Stock = 0;");
    let result = store
        .operations()
        .send(
            PatchOperation::new(product_id, patch)?
                .test(true)
                .return_debug_information(true),
        )
        .await?;
    Ok(result.and_then(|result| result.debug))
}
// ANCHOR_END: patch_debug

// ANCHOR: json_patch
use ravendb_client::documents::commands::batches::JsonPatchDocument;
use ravendb_client::documents::operations::JsonPatchOperation;

/// Applies an RFC 6902 patch to a product.
pub async fn tag_product(store: &DocumentStore, product_id: &str) -> Result<()> {
    let patch = JsonPatchDocument::new()
        .add("/Tags", &["new"])?
        .copy_to("/Name", "/DisplayName")
        .remove("/Draft");
    store
        .operations()
        .send(JsonPatchOperation::new(product_id, patch))
        .await?;
    Ok(())
}
// ANCHOR_END: json_patch

// ANCHOR: expiration
use ravendb_client::documents::operations::expiration::{
    ConfigureExpirationOperation, ExpirationConfiguration,
};
use ravendb_client::documents::operations::refresh::{
    ConfigureRefreshOperation, RefreshConfiguration,
};

/// Deletes documents whose `@expires` time has passed, checking every minute, and refreshes
/// documents whose `@refresh` time has passed.
pub async fn enable_expiration_and_refresh(store: &DocumentStore) -> Result<()> {
    store
        .maintenance()
        .send(ConfigureExpirationOperation::new(
            ExpirationConfiguration::new().delete_frequency_in_sec(60),
        ))
        .await?;
    store
        .maintenance()
        .send(ConfigureRefreshOperation::new(
            RefreshConfiguration::new().refresh_frequency_in_sec(60),
        ))
        .await?;
    Ok(())
}
// ANCHOR_END: expiration

// ANCHOR: recording
use ravendb_client::documents::operations::transactions_recording::{
    StartTransactionsRecordingOperation, StopTransactionsRecordingOperation,
};

/// Records the transactions `work` runs to a file on the server.
pub async fn record<F>(store: &DocumentStore, server_path: &str, work: F) -> Result<()>
where
    F: std::future::Future<Output = Result<()>>,
{
    store
        .maintenance()
        .send(StartTransactionsRecordingOperation::new(server_path))
        .await?;
    let outcome = work.await;
    store
        .maintenance()
        .send(StopTransactionsRecordingOperation::new())
        .await?;
    outcome
}
// ANCHOR_END: recording

// ANCHOR: schema_validation
use ravendb_client::documents::operations::OperationResult;
use ravendb_client::documents::operations::schema_validation::{
    ConfigureSchemaValidationOperation, SchemaDefinition, SchemaValidationConfiguration,
    StartSchemaValidationOperation, StartSchemaValidationParameters,
};

/// A JSON schema: products need a name and a stock that isn't negative.
fn product_schema() -> String {
    serde_json::json!({
        "type": "object",
        "properties": {
            "Name": { "type": "string" },
            "Stock": { "type": "integer", "minimum": 0 },
        },
        "required": ["Name", "Stock"],
    })
    .to_string()
}

/// Has the server refuse products that break the schema (RavenDB 7.2).
pub async fn require_valid_products(store: &DocumentStore) -> Result<()> {
    let configuration = SchemaValidationConfiguration::new()
        .with_validator("Products", SchemaDefinition::new(product_schema()));
    store
        .maintenance()
        .send(ConfigureSchemaValidationOperation::new(configuration))
        .await?;
    Ok(())
}

/// Checks the products already stored against the schema: the ids of the invalid ones.
pub async fn invalid_products(store: &DocumentStore) -> Result<Vec<String>> {
    let parameters = StartSchemaValidationParameters::new(product_schema(), "Products");
    let operation = store
        .maintenance()
        .start(StartSchemaValidationOperation::new(parameters)?)
        .await?;
    let result = operation.wait_for_completion().await?;
    let errors = result
        .as_ref()
        .and_then(OperationResult::as_validate_schema)
        .map(|result| result.errors.keys().cloned().collect())
        .unwrap_or_default();
    Ok(errors)
}
// ANCHOR_END: schema_validation

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
    use serde_json::json;

    #[test]
    fn blank_scripts_fail_before_sending() {
        assert!(PatchOperation::new("products/1", PatchRequest::new(" ")).is_err());
    }

    async fn load(store: &DocumentStore, id: &str) -> Result<Value> {
        let mut get = GetDocumentsCommand::new(id);
        store
            .request_executor(None)?
            .execute(&mut get, None)
            .await?;
        Ok(get.into_result().expect("the document").results[0].clone())
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let db = ravendb_test_driver::database().await?;
        let store = db.store()?;
        let mut put = PutDocumentCommand::new(
            "products/1",
            None,
            &json!({ "Name": "Chai", "Stock": 5, "Draft": true, "@metadata": { "@collection": "Products" } }),
        )?;
        store
            .request_executor(None)?
            .execute(&mut put, None)
            .await?;

        describe_database(&store).await?;
        assert_eq!(
            add_stock(&store, "products/1", 3).await?,
            PatchStatus::Patched
        );
        assert_eq!(
            add_stock(&store, "products/2", 4).await?,
            PatchStatus::Created
        );
        assert_eq!(load(&store, "products/1").await?["Stock"], 8);
        let renamed = rename_product(&store, "products/1", "Chai tea")
            .await?
            .unwrap();
        assert_eq!(renamed["Name"], "Chai tea");
        let output = dry_run(&store, "products/1").await?.unwrap();
        assert!(output.to_string().contains("stock was 8"), "{output}");
        assert_eq!(load(&store, "products/1").await?["Stock"], 8);
        tag_product(&store, "products/1").await?;
        let product = load(&store, "products/1").await?;
        assert_eq!(product["DisplayName"], "Chai tea");
        assert!(product.get("Draft").is_none());

        match enable_expiration_and_refresh(&store).await {
            Ok(()) | Err(Error::LicenseLimit { .. }) => {}
            Err(e) => return Err(e.into()),
        }
        // A file of its own: the server refuses to overwrite one, and test servers are reused.
        let recording = format!("/tmp/sample-recording-{}", db.name());
        record(&store, &recording, async { Ok(()) }).await?;

        let mut put = PutDocumentCommand::new(
            "products/3",
            None,
            &json!({ "Name": "Tofu", "@metadata": { "@collection": "Products" } }),
        )?;
        store
            .request_executor(None)?
            .execute(&mut put, None)
            .await?;
        // products/2 came from the patch without a name, products/3 has no stock.
        assert_eq!(
            invalid_products(&store).await?,
            ["products/2", "products/3"]
        );
        // Needs a license: an unlicensed server refuses to configure schema validation.
        #[cfg(feature = "licensed-tests")]
        {
            require_valid_products(&store).await?;
            let mut put = PutDocumentCommand::new(
                "products/4",
                None,
                &json!({ "Name": "Ikura", "Stock": -1, "@metadata": { "@collection": "Products" } }),
            )?;
            let refused = store.request_executor(None)?.execute(&mut put, None).await;
            assert!(
                matches!(refused, Err(Error::SchemaValidation { .. })),
                "{refused:?}"
            );
        }

        store.close().await;
        db.delete().await?;
        Ok(())
    }
}
