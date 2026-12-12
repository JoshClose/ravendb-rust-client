//! Samples for the "Export and import" page (`book/src/client-api/smuggler.md`).

// ANCHOR: export
use ravendb_client::documents::smuggler::{
    DatabaseSmugglerExportOptions, DatabaseSmugglerImportOptions,
};
use ravendb_client::prelude::*;
use std::path::Path;

/// Exports the store's default database to `file` and returns how many documents it wrote.
pub async fn export_database(store: &DocumentStore, file: &Path) -> Result<i64> {
    let operation = store
        .smuggler()
        .export(&DatabaseSmugglerExportOptions::new(), file)
        .await?;
    let result = operation.wait_for_completion().await?;
    let exported = result
        .as_ref()
        .and_then(|result| result.as_smuggler())
        .map_or(0, |result| result.documents.read_count);
    Ok(exported)
}
// ANCHOR_END: export

// ANCHOR: import
/// Imports `file` into the database `database` of the same server.
pub async fn import_database(store: &DocumentStore, database: &str, file: &Path) -> Result<()> {
    store
        .smuggler()
        .for_database(database)
        .import(&DatabaseSmugglerImportOptions::new(), file)
        .await?
        .wait_for_completion()
        .await?;
    Ok(())
}
// ANCHOR_END: import

// ANCHOR: options
use ravendb_client::documents::smuggler::DatabaseItemType;

/// Exports the documents of the `Orders` collection, with their attachments and counters
/// and without the internal notes, leaving out indexes and everything else.
pub async fn export_orders(store: &DocumentStore, file: &Path) -> Result<()> {
    let options = DatabaseSmugglerExportOptions::new()
        .operate_on_types(
            DatabaseItemType::DOCUMENTS
                | DatabaseItemType::ATTACHMENTS
                | DatabaseItemType::COUNTER_GROUPS,
        )
        .collections(["Orders"])
        .transform_script("delete this.InternalNotes;");
    store
        .smuggler()
        .export(&options, file)
        .await?
        .wait_for_completion()
        .await?;
    Ok(())
}
// ANCHOR_END: options

// ANCHOR: skip
/// Imports `file` without its tombstones, skipping the documents of drafts: the script
/// throws `skip` for each document to leave out.
pub async fn import_without_drafts(store: &DocumentStore, file: &Path) -> Result<()> {
    let mut options = DatabaseSmugglerImportOptions::new()
        .transform_script("if (this.Status === 'Draft') throw 'skip';");
    options.operate_on_types -= DatabaseItemType::TOMBSTONES;
    store
        .smuggler()
        .import(&options, file)
        .await?
        .wait_for_completion()
        .await?;
    Ok(())
}
// ANCHOR_END: skip

// ANCHOR: streams
use tokio::io::AsyncReadExt;

/// Copies a database through memory: exports it into a buffer, then imports the buffer
/// into `target`.
pub async fn copy_through_memory(
    store: &DocumentStore,
    target: &str,
) -> std::result::Result<usize, Box<dyn std::error::Error>> {
    let (writer, mut reader) = tokio::io::duplex(64 * 1024);
    let export = store
        .smuggler()
        .export_to_writer(&DatabaseSmugglerExportOptions::new(), writer)
        .await?;
    // Read the other end while the export runs; it ends once the export is written.
    let mut dump = Vec::new();
    let (read, exported) =
        futures_util::future::join(reader.read_to_end(&mut dump), export.wait_for_completion())
            .await;
    exported?;
    read?;

    let size = dump.len();
    store
        .smuggler()
        .for_database(target)
        .import_from_reader(
            &DatabaseSmugglerImportOptions::new(),
            std::io::Cursor::new(dump),
        )
        .await?
        .wait_for_completion()
        .await?;
    Ok(size)
}
// ANCHOR_END: streams

// ANCHOR: to_database
/// Copies the default database of `source` into the default database of `target`, which
/// may be on another server.
pub async fn copy_database(source: &DocumentStore, target: &DocumentStore) -> Result<()> {
    let import = source
        .smuggler()
        .export_to_database(&DatabaseSmugglerExportOptions::new(), &target.smuggler())
        .await?;
    // `export_to_database` returns the import, once the export has been uploaded.
    import.wait_for_completion().await?;
    Ok(())
}
// ANCHOR_END: to_database

// ANCHOR: progress
use ravendb_client::documents::operations::OperationProgress;
use std::time::Duration;

/// Exports `file`, printing the progress, and fails if it takes more than ten minutes.
pub async fn export_with_progress(store: &DocumentStore, file: &Path) -> Result<()> {
    let operation = store
        .smuggler()
        .export(&DatabaseSmugglerExportOptions::new(), file)
        .await?
        .on_progress(|progress| {
            if let OperationProgress::Smuggler(progress) = progress {
                println!("documents: {}", progress.documents);
            }
        });
    let result = operation
        .wait_for_completion_with_timeout(Duration::from_secs(600))
        .await?;
    if let Some(result) = result.as_ref().and_then(|result| result.as_smuggler()) {
        for message in &result.messages {
            println!("{message}");
        }
    }
    Ok(())
}
// ANCHOR_END: progress

// ANCHOR: incremental
/// Restores a periodic backup's folder (a full backup and its incremental backups) into
/// the store's default database.
pub async fn restore_backup_folder(store: &DocumentStore, folder: &Path) -> Result<()> {
    store
        .smuggler()
        .import_incremental(&DatabaseSmugglerImportOptions::new(), folder)
        .await
}
// ANCHOR_END: incremental

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::documents::commands::PutDocumentCommand;
    use ravendb_client::documents::operations::GetStatisticsOperation;
    use serde_json::json;
    use std::path::PathBuf;

    async fn put(store: &DocumentStore, id: &str, document: serde_json::Value) -> Result<()> {
        let mut put = PutDocumentCommand::new(id, None, &document)?;
        store.request_executor(None)?.execute(&mut put, None).await
    }

    async fn documents(store: &DocumentStore) -> Result<i64> {
        Ok(store
            .maintenance()
            .send(GetStatisticsOperation::new())
            .await?
            .count_of_documents)
    }

    fn scratch_dir() -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "phase6b-book-smuggler-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn options_combine_types() {
        let options = DatabaseSmugglerExportOptions::new()
            .operate_on_types(DatabaseItemType::DOCUMENTS | DatabaseItemType::COUNTER_GROUPS);
        assert_eq!(
            options.operate_on_types.to_string(),
            "Documents, CounterGroups"
        );
    }

    #[tokio::test]
    #[ignore = "requires a RavenDB server"]
    async fn the_samples_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = scratch_dir();
        let source = ravendb_test_driver::database().await?;
        let store = source.store()?;
        put(
            &store,
            "orders/1",
            json!({ "Status": "Draft", "InternalNotes": "x", "@metadata": { "@collection": "Orders" } }),
        )
        .await?;
        put(
            &store,
            "orders/2",
            json!({ "Status": "Shipped", "@metadata": { "@collection": "Orders" } }),
        )
        .await?;
        put(
            &store,
            "users/1",
            json!({ "@metadata": { "@collection": "Users" } }),
        )
        .await?;

        let file = dir.join("all.ravendbdump");
        assert_eq!(export_database(&store, &file).await?, 3);
        export_with_progress(&store, &dir.join("progress.ravendbdump")).await?;

        let target = ravendb_test_driver::database().await?;
        let target_store = target.store()?;
        import_database(&store, target.name(), &file).await?;
        assert_eq!(documents(&target_store).await?, 3);

        let orders = dir.join("orders.ravendbdump");
        export_orders(&store, &orders).await?;
        let drafts = ravendb_test_driver::database().await?;
        let drafts_store = drafts.store()?;
        import_without_drafts(&drafts_store, &orders).await?;
        assert_eq!(documents(&drafts_store).await?, 1);

        let memory = ravendb_test_driver::database().await?;
        assert!(copy_through_memory(&store, memory.name()).await? > 0);
        assert_eq!(documents(&memory.store()?).await?, 3);

        let copy = ravendb_test_driver::database().await?;
        let copy_store = copy.store()?;
        copy_database(&store, &copy_store).await?;
        assert_eq!(documents(&copy_store).await?, 3);

        let backups = dir.join("backups");
        std::fs::create_dir_all(&backups)?;
        std::fs::copy(&file, backups.join("2026-01-01-00-00.ravendb-full-backup"))?;
        let restored = ravendb_test_driver::database().await?;
        let restored_store = restored.store()?;
        restore_backup_folder(&restored_store, &backups).await?;
        assert_eq!(documents(&restored_store).await?, 3);

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
