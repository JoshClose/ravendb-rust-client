//! Port of `Raven.Client/Documents/Smuggler/SmugglerResult.cs` (with `SmugglerProgress`),
//! `SmugglerProgressBase.cs` (with `Counts` and its subclasses, `DatabaseRecordProgress`
//! and `FileCounts`), `ShardedSmugglerResult.cs`, `ShardedSmugglerProgress.cs`,
//! `OfflineMigrationResult.cs` and `OfflineMigrationProgress.cs`.
//!
//! C#'s class hierarchy (`SmugglerProgressBase` → `SmugglerResult`, `Counts` →
//! `CountsWithLastEtag` → …) becomes flat structs with every property of their C# class,
//! so `result.documents.read_count` reads as `result.Documents.ReadCount` does. Results
//! that extend `SmugglerResult` (restore, backup, offline migration) hold one with
//! `#[serde(flatten)]`, as [`OfflineMigrationResult`] does.
//!
//! These are what the server reports, so they only deserialize. The server writes them with
//! `ToJson`, which leaves out `SmugglerResult.Message`.

use crate::util::Size;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::fmt;
use std::time::Duration;

/// .NET's `{0:#,#;;0}`: thousands separators, and `0` for zero.
fn group(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    if value < 0 {
        out.push('-');
    }
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Declares one of the `Counts` types: the properties of `Counts`, then the type's own.
macro_rules! counts {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $( $(#[$field_meta:meta])* pub $field:ident: $ty:ty, )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
        #[serde(rename_all = "PascalCase")]
        #[non_exhaustive]
        pub struct $name {
            /// Port of `StartTime`: when processing of these items started.
            #[serde(default, with = "crate::serde::date_time::option")]
            pub start_time: Option<DateTime<Utc>>,
            /// Port of `Processed`: whether these items were processed.
            #[serde(default)]
            pub processed: bool,
            /// Port of `ReadCount`: how many items were read.
            #[serde(default)]
            pub read_count: i64,
            /// Port of `Skipped`: whether these items were skipped.
            #[serde(default)]
            pub skipped: bool,
            /// Port of `ErroredCount`: how many items failed.
            #[serde(default)]
            pub errored_count: i64,
            /// Port of `SizeInBytes`.
            #[serde(default)]
            pub size_in_bytes: i64,
            $( $(#[$field_meta])* #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")] pub $field: $ty, )*
        }

        impl $name {
            /// Port of `Counts.ToString`: `Read: 1,234. Errored: 2. Size: 3 KBytes.`
            // `DatabaseRecordProgress` overrides it without calling it.
            #[allow(dead_code)]
            fn counts_text(&self) -> String {
                let mut text = format!("Read: {}.", group(self.read_count));
                if self.errored_count > 0 {
                    text.push_str(&format!(" Errored: {}.", group(self.errored_count)));
                }
                if self.size_in_bytes > 0 {
                    text.push_str(&format!(" Size: {}.", Size::humane(self.size_in_bytes)));
                }
                text
            }
        }
    };
}

counts! {
    /// Port of `SmugglerProgressBase.Counts`: how many items of one kind were processed.
    pub struct Counts {}
}

counts! {
    /// Port of `SmugglerProgressBase.CountsWithLastEtag`.
    pub struct CountsWithLastEtag {
        /// Port of `LastEtag`: the etag of the last item processed.
        pub last_etag: i64,
    }
}

counts! {
    /// Port of `SmugglerProgressBase.CountsWithLastEtagAndAttachments`.
    pub struct CountsWithLastEtagAndAttachments {
        /// Port of `LastEtag`: the etag of the last item processed.
        pub last_etag: i64,
        /// Port of `Attachments`: the attachments of these items.
        pub attachments: Counts,
    }
}

counts! {
    /// Port of `SmugglerProgressBase.CountsWithSkippedCountAndLastEtag`.
    pub struct CountsWithSkippedCountAndLastEtag {
        /// Port of `LastEtag`: the etag of the last item processed.
        pub last_etag: i64,
        /// Port of `SkippedCount`: how many items were skipped (by the transform script or
        /// the collections filter).
        pub skipped_count: i64,
    }
}

counts! {
    /// Port of `SmugglerProgressBase.CountsWithSkippedCountAndLastEtagAndAttachments`: the
    /// counts of documents and revisions.
    pub struct CountsWithSkippedCountAndLastEtagAndAttachments {
        /// Port of `LastEtag`: the etag of the last item processed.
        pub last_etag: i64,
        /// Port of `Attachments`: the attachments of these items.
        pub attachments: Counts,
        /// Port of `SkippedCount`: how many items were skipped (by the transform script or
        /// the collections filter).
        pub skipped_count: i64,
    }
}

counts! {
    /// Port of `SmugglerProgressBase.DatabaseRecordProgress`: what the database record part
    /// of an import changed. The server writes only the flags that are set.
    pub struct DatabaseRecordProgress {
        /// Port of `SortersUpdated`.
        pub sorters_updated: bool,
        /// Port of `AnalyzersUpdated`.
        pub analyzers_updated: bool,
        /// Port of `SinkPullReplicationsUpdated`.
        pub sink_pull_replications_updated: bool,
        /// Port of `HubPullReplicationsUpdated`.
        pub hub_pull_replications_updated: bool,
        /// Port of `RavenEtlsUpdated`.
        pub raven_etls_updated: bool,
        /// Port of `SqlEtlsUpdated`.
        pub sql_etls_updated: bool,
        /// Port of `ExternalReplicationsUpdated`.
        pub external_replications_updated: bool,
        /// Port of `PeriodicBackupsUpdated`.
        pub periodic_backups_updated: bool,
        /// Port of `ConflictSolverConfigUpdated`.
        pub conflict_solver_config_updated: bool,
        /// Port of `TimeSeriesConfigurationUpdated`.
        pub time_series_configuration_updated: bool,
        /// Port of `DocumentsCompressionConfigurationUpdated`.
        pub documents_compression_configuration_updated: bool,
        /// Port of `RevisionsConfigurationUpdated`.
        pub revisions_configuration_updated: bool,
        /// Port of `ExpirationConfigurationUpdated`.
        pub expiration_configuration_updated: bool,
        /// Port of `RefreshConfigurationUpdated`.
        pub refresh_configuration_updated: bool,
        /// Port of `DataArchivalConfigurationUpdated`.
        pub data_archival_configuration_updated: bool,
        /// Port of `RavenConnectionStringsUpdated`.
        pub raven_connection_strings_updated: bool,
        /// Port of `SqlConnectionStringsUpdated`.
        pub sql_connection_strings_updated: bool,
        /// Port of `ClientConfigurationUpdated`.
        pub client_configuration_updated: bool,
        /// Port of `UnusedDatabaseIdsUpdated`.
        pub unused_database_ids_updated: bool,
        /// Port of `LockModeUpdated`.
        pub lock_mode_updated: bool,
        /// Port of `OlapEtlsUpdated`.
        pub olap_etls_updated: bool,
        /// Port of `OlapConnectionStringsUpdated`.
        pub olap_connection_strings_updated: bool,
        /// Port of `ElasticSearchEtlsUpdated`.
        pub elastic_search_etls_updated: bool,
        /// Port of `ElasticSearchConnectionStringsUpdated`.
        pub elastic_search_connection_strings_updated: bool,
        /// Port of `PostreSQLConfigurationUpdated` (sic: the C# name and wire name).
        #[serde(rename = "PostreSQLConfigurationUpdated")]
        pub postre_sql_configuration_updated: bool,
        /// Port of `QueueEtlsUpdated`.
        pub queue_etls_updated: bool,
        /// Port of `QueueConnectionStringsUpdated`.
        pub queue_connection_strings_updated: bool,
        /// Port of `QueueSinksUpdated`.
        pub queue_sinks_updated: bool,
        /// Port of `IndexesHistoryUpdated`.
        pub indexes_history_updated: bool,
        /// Port of `SnowflakeEtlsUpdated` (RavenDB 7.2).
        pub snowflake_etls_updated: bool,
        /// Port of `EmbeddingsGenerationsUpdated` (RavenDB 7.2).
        pub embeddings_generations_updated: bool,
        /// Port of `GenAiTasksUpdated` (RavenDB 7.2).
        pub gen_ai_tasks_updated: bool,
        /// Port of `SchemaValidationConfigUpdated` (RavenDB 7.2).
        pub schema_validation_config_updated: bool,
        /// Port of `RemoteAttachmentsConfigurationUpdated` (RavenDB 7.2).
        pub remote_attachments_configuration_updated: bool,
        /// Port of `SnowflakeConnectionStringsUpdated` (RavenDB 7.2).
        pub snowflake_connection_strings_updated: bool,
        /// Port of `AiConnectionStringsUpdated` (RavenDB 7.2).
        pub ai_connection_strings_updated: bool,
        /// Port of `AiAgentsUpdated` (RavenDB 7.2).
        pub ai_agents_updated: bool,
        /// Port of `CdcSinksUpdated` (RavenDB 7.2; C#'s `ToString` doesn't list it).
        pub cdc_sinks_updated: bool,
    }
}

impl fmt::Display for Counts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.counts_text())
    }
}

impl fmt::Display for CountsWithLastEtag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.counts_text())
    }
}

/// Port of `CountsWithLastEtagAndAttachments.ToString`.
fn with_attachments(text: String, attachments: &Counts) -> String {
    if attachments.read_count > 0 {
        format!("{text}\nAttachments: {attachments}")
    } else {
        text
    }
}

impl fmt::Display for CountsWithLastEtagAndAttachments {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&with_attachments(self.counts_text(), &self.attachments))
    }
}

impl fmt::Display for CountsWithSkippedCountAndLastEtag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Skipped: {}. {}",
            group(self.skipped_count),
            self.counts_text()
        )
    }
}

impl fmt::Display for CountsWithSkippedCountAndLastEtagAndAttachments {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = with_attachments(self.counts_text(), &self.attachments);
        if self.skipped_count > 0 {
            write!(f, "Skipped: {}. {text}", group(self.skipped_count))
        } else {
            f.write_str(&text)
        }
    }
}

/// Port of `DatabaseRecordProgress.ToString`: the configurations an import updated, or an
/// empty string.
impl fmt::Display for DatabaseRecordProgress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let updated = [
            (self.revisions_configuration_updated, "Revisions"),
            (self.expiration_configuration_updated, "Expiration"),
            (self.refresh_configuration_updated, "Refresh"),
            (self.data_archival_configuration_updated, "Data Archival"),
            (
                self.remote_attachments_configuration_updated,
                "Remote Attachments",
            ),
            (
                self.raven_connection_strings_updated,
                "RavenDB Connection Strings",
            ),
            (
                self.sql_connection_strings_updated,
                "SQL Connection Strings",
            ),
            (
                self.snowflake_connection_strings_updated,
                "Snowflake Connection Strings",
            ),
            (self.ai_connection_strings_updated, "AI Connection Strings"),
            (self.ai_agents_updated, "AI Agents"),
            (self.conflict_solver_config_updated, "Conflicts Solvers"),
            (
                self.schema_validation_config_updated,
                "Schema Validation Configurations",
            ),
            (self.periodic_backups_updated, "Periodic Backups"),
            (self.external_replications_updated, "External Replications"),
            (self.raven_etls_updated, "RavenDB ETLs"),
            (self.sql_etls_updated, "SQL ETLs"),
            (self.snowflake_etls_updated, "Snowflake ETLs"),
            (
                self.embeddings_generations_updated,
                "Embeddings Generation tasks",
            ),
            (self.gen_ai_tasks_updated, "GenAI tasks"),
            (self.sorters_updated, "Sorters"),
            (self.analyzers_updated, "Analyzers"),
            (
                self.sink_pull_replications_updated,
                "Pull Replication Sinks",
            ),
            (self.hub_pull_replications_updated, "Pull Replication Hubs"),
            (self.client_configuration_updated, "Client"),
            (self.unused_database_ids_updated, "Unused Database IDs"),
            (self.time_series_configuration_updated, "Time Series"),
            (
                self.documents_compression_configuration_updated,
                "Documents Compression",
            ),
            (self.lock_mode_updated, "Lock Mode"),
            (
                self.olap_connection_strings_updated,
                "OLAP Connection Strings",
            ),
            (self.olap_etls_updated, "OLAP ETLs"),
            (
                self.elastic_search_connection_strings_updated,
                "ElasticSearch Connection Strings",
            ),
            (self.elastic_search_etls_updated, "ElasticSearch ETLs"),
            (
                self.queue_connection_strings_updated,
                "Queue Connection Strings",
            ),
            (self.queue_etls_updated, "Queue ETLs"),
            (
                self.postre_sql_configuration_updated,
                "PostgreSQL Integration",
            ),
            (self.indexes_history_updated, "Indexes History"),
        ];
        let mut lines = updated.iter().filter(|(set, _)| *set).peekable();
        if lines.peek().is_none() {
            return Ok(());
        }
        writeln!(f, "Following configurations were updated:")?;
        for (_, name) in lines {
            writeln!(f, "- {name}")?;
        }
        Ok(())
    }
}

/// Port of `SmugglerProgressBase.FileCounts`: which file of a multi-file restore is being
/// processed (used by restore results).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct FileCounts {
    /// Port of `CurrentFileName`.
    #[serde(default)]
    pub current_file_name: Option<String>,
    /// Port of `CurrentFile`.
    #[serde(default)]
    pub current_file: i64,
    /// Port of `FileCount`.
    #[serde(default)]
    pub file_count: i64,
}

/// Declares a type with the properties of `SmugglerProgressBase`, then the type's own.
macro_rules! smuggler_progress_base {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $( $(#[$field_meta:meta])* pub $field:ident: $ty:ty, )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Default, PartialEq, Deserialize)]
        #[serde(rename_all = "PascalCase")]
        #[non_exhaustive]
        pub struct $name {
            /// Port of `DatabaseRecord`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub database_record: DatabaseRecordProgress,
            /// Port of `Documents`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub documents: CountsWithSkippedCountAndLastEtagAndAttachments,
            /// Port of `RevisionDocuments`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub revision_documents: CountsWithSkippedCountAndLastEtagAndAttachments,
            /// Port of `Tombstones`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub tombstones: CountsWithLastEtag,
            /// Port of `Conflicts`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub conflicts: CountsWithLastEtag,
            /// Port of `Identities`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub identities: CountsWithLastEtag,
            /// Port of `Indexes`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub indexes: Counts,
            /// Port of `CompareExchange`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub compare_exchange: CountsWithLastEtag,
            /// Port of `Subscriptions`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub subscriptions: Counts,
            /// Port of `ReplicationHubCertificates`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub replication_hub_certificates: Counts,
            /// Port of `Counters`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub counters: CountsWithSkippedCountAndLastEtag,
            /// Port of `TimeSeries`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub time_series: CountsWithSkippedCountAndLastEtag,
            /// Port of `CompareExchangeTombstones`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub compare_exchange_tombstones: Counts,
            /// Port of `TimeSeriesDeletedRanges`.
            #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
            pub time_series_deleted_ranges: CountsWithSkippedCountAndLastEtag,
            $( $(#[$field_meta])* pub $field: $ty, )*
        }
    };
}

smuggler_progress_base! {
    /// Port of `SmugglerResult`: what an export or import did, once it completed.
    ///
    /// Read it from the operation's result with
    /// [`OperationResult::as_smuggler`](crate::documents::operations::OperationResult::as_smuggler):
    ///
    /// ```no_run
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// use ravendb_client::documents::smuggler::DatabaseSmugglerExportOptions;
    ///
    /// let operation = store
    ///     .smuggler()
    ///     .export(&DatabaseSmugglerExportOptions::new(), "backup.ravendbdump")
    ///     .await?;
    /// let result = operation.wait_for_completion().await?;
    /// if let Some(result) = result.as_ref().and_then(|r| r.as_smuggler()) {
    ///     println!("exported {} documents", result.documents.read_count);
    /// }
    /// # Ok(()) }
    /// ```
    pub struct SmugglerResult {
        /// Port of `Messages`: the log of the operation (`[12:00:00 INFO] Started
        /// processing Documents.`, …), including the errors of items that failed.
        #[serde(default, deserialize_with = "crate::http::server_node::null_as_default")]
        pub messages: Vec<String>,
        /// Port of `Elapsed`: how long the operation took.
        #[serde(default, with = "crate::serde::time_span")]
        pub elapsed: Duration,
        /// Port of `LegacyLastDocumentEtag` (imports from RavenDB 3.x).
        #[serde(default)]
        pub legacy_last_document_etag: Option<String>,
        /// Port of `LegacyLastAttachmentEtag` (imports from RavenDB 3.x).
        #[serde(default)]
        pub legacy_last_attachment_etag: Option<String>,
    }
}

impl SmugglerResult {
    /// Port of `GetLastEtag`: the highest etag of the documents, revisions, tombstones,
    /// conflicts, counters and time series processed.
    pub fn last_etag(&self) -> i64 {
        [
            self.documents.last_etag,
            self.revision_documents.last_etag,
            self.tombstones.last_etag,
            self.conflicts.last_etag,
            self.counters.last_etag,
            self.time_series.last_etag,
            self.time_series_deleted_ranges.last_etag,
        ]
        .into_iter()
        .max()
        .unwrap_or_default()
    }

    /// Port of `GetLastRaftIndex`: the highest raft index of the identities and compare
    /// exchange values processed.
    pub fn last_raft_index(&self) -> i64 {
        self.identities
            .last_etag
            .max(self.compare_exchange.last_etag)
    }
}

smuggler_progress_base! {
    /// Port of `SmugglerResult.SmugglerProgress`: how far a running export or import got,
    /// reported by [`SmugglerOperation::on_progress`](super::SmugglerOperation::on_progress).
    pub struct SmugglerProgress {
        /// Port of `Message`: the latest message of the operation's log.
        #[serde(default)]
        pub message: Option<String>,
    }
}

/// Port of `ShardNodeSmugglerResult`: the result of one shard of a sharded database.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ShardNodeSmugglerResult {
    /// Port of `ShardNumber`.
    #[serde(default)]
    pub shard_number: i32,
    /// Port of `NodeTag`: the node that ran this shard's part.
    #[serde(default)]
    pub node_tag: Option<String>,
    /// Port of `Result`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub result: SmugglerResult,
}

/// Port of `ShardedSmugglerResult`: the result of an export or import of a sharded database,
/// per shard.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ShardedSmugglerResult {
    /// Port of `Results`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub results: Vec<ShardNodeSmugglerResult>,
}

/// Port of `ShardedSmugglerProgress`: the progress of one shard of a sharded export or
/// import.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ShardedSmugglerProgress {
    /// The progress (the C# base class `SmugglerProgress`).
    #[serde(flatten)]
    pub progress: SmugglerProgress,
    /// Port of `ShardNumber`.
    #[serde(default)]
    pub shard_number: i32,
    /// Port of `NodeTag`.
    #[serde(default)]
    pub node_tag: Option<String>,
}

/// Port of `OfflineMigrationResult`: the result of an offline migration (a `SmugglerResult`
/// plus the data exporter's counts).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OfflineMigrationResult {
    /// The smuggler result (the C# base class).
    #[serde(flatten)]
    pub smuggler: SmugglerResult,
    /// Port of `DataExporter`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub data_exporter: Counts,
}

/// Port of `OfflineMigrationProgress`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OfflineMigrationProgress {
    /// The progress (the C# base class `SmugglerProgress`).
    #[serde(flatten)]
    pub progress: SmugglerProgress,
    /// Port of `DataExporter`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub data_exporter: Counts,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Captured from a 6.2.24 server: `GET /operations/state` after an export of three
    // documents, a counter, a time series entry and an index.
    #[test]
    fn reads_a_captured_result() {
        use crate::documents::operations::{OperationResult, OperationState, OperationStatus};

        let state: OperationState = serde_json::from_str(include_str!(
            "../../../tests/fixtures/smuggler/operation_state_export.json"
        ))
        .unwrap();
        assert_eq!(state.status, OperationStatus::Completed);
        let operation_result = state.result.unwrap();
        assert_eq!(operation_result.message(), None);
        let Some(result) = operation_result.as_smuggler() else {
            panic!("expected a smuggler result: {operation_result:?}");
        };
        assert!(matches!(operation_result, OperationResult::Smuggler(_)));
        assert_eq!(result.documents.read_count, 3);
        assert_eq!(result.documents.size_in_bytes, 157);
        assert_eq!(result.documents.last_etag, 8);
        assert!(result.documents.processed);
        assert!(result.documents.start_time.is_some());
        assert_eq!(result.documents.attachments.start_time, None);
        assert!(result.tombstones.skipped);
        assert_eq!(result.counters.read_count, 1);
        assert_eq!(result.time_series.read_count, 1);
        assert_eq!(result.indexes.read_count, 1);
        assert_eq!(result.database_record.read_count, 1);
        assert_eq!(result.elapsed, Duration::from_nanos(72_860_800));
        assert_eq!(result.last_etag(), 8);
        assert_eq!(result.last_raft_index(), 0);
        // The server logs its counts with the same `ToString` as the client.
        let documents = format!("Finished processing Documents. {}", result.documents);
        assert!(
            result.messages.iter().any(|m| m.ends_with(&documents)),
            "{documents}"
        );
        let counters = format!("Finished processing CounterGroups. {}", result.counters);
        assert!(
            result.messages.iter().any(|m| m.ends_with(&counters)),
            "{counters}"
        );
        let time_series = format!("Finished processing TimeSeries. {}", result.time_series);
        assert!(
            result.messages.iter().any(|m| m.ends_with(&time_series)),
            "{time_series}"
        );
    }

    #[test]
    fn reads_flags_and_nulls_leniently() {
        let progress: SmugglerProgress = serde_json::from_value(json!({
            "$type": "Raven.Client.Documents.Smuggler.SmugglerResult+SmugglerProgress, Raven.Client",
            "DatabaseRecord": {"ReadCount": 1, "ClientConfigurationUpdated": true, "PostreSQLConfigurationUpdated": true},
            "Documents": null,
            "Counters": {"ReadCount": 5, "SkippedCount": 2, "LastEtag": 9, "StartTime": null},
            "Message": "[10:00:00 INFO] Started processing Documents.",
            "Future": {"A": 1}
        }))
        .unwrap();
        assert_eq!(progress.documents, Default::default());
        assert_eq!(progress.counters.skipped_count, 2);
        assert!(progress.database_record.client_configuration_updated);
        assert_eq!(
            progress.database_record.to_string(),
            "Following configurations were updated:\n- Client\n- PostgreSQL Integration\n"
        );
        assert_eq!(DatabaseRecordProgress::default().to_string(), "");
        assert!(progress.message.unwrap().contains("Started"));
    }

    #[test]
    fn lists_the_configurations_7_2_added_in_csharps_order() {
        let progress: DatabaseRecordProgress = serde_json::from_value(json!({
            "ClientConfigurationUpdated": true,
            "GenAiTasksUpdated": true,
            "RemoteAttachmentsConfigurationUpdated": true,
            "AiAgentsUpdated": true,
            "SchemaValidationConfigUpdated": true,
            "CdcSinksUpdated": true
        }))
        .unwrap();
        assert!(progress.cdc_sinks_updated);
        assert_eq!(
            progress.to_string(),
            "Following configurations were updated:\n- Remote Attachments\n- AI Agents\n\
             - Schema Validation Configurations\n- GenAI tasks\n- Client\n"
        );
    }

    #[test]
    fn counts_format_like_csharp() {
        let counts = Counts {
            read_count: 1234,
            errored_count: 2,
            size_in_bytes: 4096,
            ..Counts::default()
        };
        assert_eq!(
            counts.to_string(),
            "Read: 1,234. Errored: 2. Size: 4 KBytes."
        );
        assert_eq!(Counts::default().to_string(), "Read: 0.");
        let documents = CountsWithSkippedCountAndLastEtagAndAttachments {
            read_count: 3,
            skipped_count: 1,
            attachments: Counts {
                read_count: 2,
                ..Counts::default()
            },
            ..Default::default()
        };
        assert_eq!(
            documents.to_string(),
            "Skipped: 1. Read: 3.\nAttachments: Read: 2."
        );
        let counters = CountsWithSkippedCountAndLastEtag::default();
        assert_eq!(counters.to_string(), "Skipped: 0. Read: 0.");
        assert_eq!(group(-1_000_000), "-1,000,000");
    }

    #[test]
    fn reads_sharded_and_offline_migration_results() {
        let sharded: ShardedSmugglerResult = serde_json::from_value(json!({
            "Results": [{"ShardNumber": 1, "NodeTag": "A", "Result": {"Documents": {"ReadCount": 7}, "Messages": ["x"], "Elapsed": "00:00:01"}}]
        }))
        .unwrap();
        assert_eq!(sharded.results[0].shard_number, 1);
        assert_eq!(sharded.results[0].result.documents.read_count, 7);
        assert_eq!(sharded.results[0].result.elapsed, Duration::from_secs(1));
        let progress: ShardedSmugglerProgress = serde_json::from_value(json!({
            "Documents": {"ReadCount": 4}, "ShardNumber": 2, "NodeTag": "B", "Message": "m"
        }))
        .unwrap();
        assert_eq!(progress.progress.documents.read_count, 4);
        assert_eq!(progress.shard_number, 2);
        let migration: OfflineMigrationResult = serde_json::from_value(json!({
            "Documents": {"ReadCount": 4}, "DataExporter": {"ReadCount": 9}, "Messages": []
        }))
        .unwrap();
        assert_eq!(migration.smuggler.documents.read_count, 4);
        assert_eq!(migration.data_exporter.read_count, 9);
        let migration: OfflineMigrationProgress =
            serde_json::from_value(json!({"DataExporter": {"ReadCount": 1}})).unwrap();
        assert_eq!(migration.data_exporter.read_count, 1);
        let files: FileCounts = serde_json::from_value(
            json!({"CurrentFileName": "a.ravendb-full-backup", "CurrentFile": 1, "FileCount": 2}),
        )
        .unwrap();
        assert_eq!(files.file_count, 2);
    }
}
