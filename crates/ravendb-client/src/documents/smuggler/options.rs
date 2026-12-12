//! Port of `Raven.Client/Documents/Smuggler/DatabaseSmugglerOptions.cs` (with
//! `ExportCompressionAlgorithm`), `DatabaseSmugglerExportOptions.cs` and
//! `DatabaseSmugglerImportOptions.cs`.
//!
//! C# derives the export and import options from `DatabaseSmugglerOptions`; here each of
//! the three is a flat struct with the shared settings and its own. They serialize as C#'s
//! default serializer writes them: the derived class's properties first, then the shared
//! ones, nulls included, flags as names (`"Documents, Indexes"`), and the internal `IsShard`
//! property (always `false` from a client).

use super::{DatabaseItemType, DatabaseRecordItemType};
use serde::{Deserialize, Serialize};

/// Port of `ExportCompressionAlgorithm`: how the server compresses an export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ExportCompressionAlgorithm {
    /// `Zstd`.
    Zstd,
    /// `Gzip`.
    Gzip,
}

/// Port of `DefaultMaxStepsForTransformScript`.
const DEFAULT_MAX_STEPS_FOR_TRANSFORM_SCRIPT: i32 = 10 * 1000;

/// Port of `DatabaseSmugglerOptions.DefaultOperateOnTypes`: `Indexes`, `Documents`,
/// `RevisionDocuments`, `Conflicts`, `DatabaseRecord`, `ReplicationHubCertificates`,
/// `Identities`, `CompareExchange`, `Attachments`, `CounterGroups`, `Subscriptions`,
/// `TimeSeries` and `TimeSeriesDeletedRanges`.
pub const DEFAULT_OPERATE_ON_TYPES: DatabaseItemType = DatabaseItemType::from_bits(
    1 << 2 // Indexes
        | 1 << 0 // Documents
        | 1 << 1 // RevisionDocuments
        | 1 << 7 // Conflicts
        | 1 << 11 // DatabaseRecord
        | 1 << 19 // ReplicationHubCertificates
        | 1 << 4 // Identities
        | 1 << 8 // CompareExchange
        | 1 << 14 // Attachments
        | 1 << 15 // CounterGroups
        | 1 << 16 // Subscriptions
        | 1 << 18 // TimeSeries
        | 1 << 20, // TimeSeriesDeletedRanges
);

/// Port of `DatabaseSmugglerOptions.DefaultOperateOnDatabaseRecordTypes`: every part of the
/// database record this client version knows.
pub const DEFAULT_OPERATE_ON_DATABASE_RECORD_TYPES: DatabaseRecordItemType =
    DatabaseRecordItemType::from_bits(
        1 << 11 // Client
            | 1 << 0 // ConflictSolverConfig
            | 1 << 4 // Expiration
            | 1 << 6 // ExternalReplications
            | 1 << 5 // PeriodicBackups
            | 1 << 7 // RavenConnectionStrings
            | 1 << 9 // RavenEtls
            | 1 << 2 // Revisions
            | 1 << 1 // Settings
            | 1 << 8 // SqlConnectionStrings
            | 1 << 12 // Sorters
            | 1 << 10 // SqlEtls
            | 1 << 14 // HubPullReplications
            | 1 << 13 // SinkPullReplications
            | 1 << 15 // TimeSeries
            | 1 << 16 // DocumentsCompression
            | 1 << 17 // Analyzers
            | 1 << 18 // LockMode
            | 1 << 19 // OlapConnectionStrings
            | 1 << 20 // OlapEtls
            | 1 << 21 // ElasticSearchConnectionStrings
            | 1 << 22 // ElasticSearchEtls
            | 1 << 23 // PostgreSQLIntegration
            | 1 << 24 // QueueConnectionStrings
            | 1 << 25 // QueueEtls
            | 1 << 26 // IndexesHistory
            | 1 << 27 // Refresh
            | 1 << 29 // DataArchival
            | 1 << 28 // QueueSinks
            | 1 << 31 // SnowflakeEtls
            | 1 << 30 // SnowflakeConnectionStrings
            | 1 << 32 // EmbeddingsGenerations
            | 1 << 33 // AiConnectionStrings
            | 1 << 34 // GenAiEtls
            | 1 << 35 // AiAgents
            | 1 << 36 // RemoteAttachments
            | 1 << 37 // SchemaValidation
            | 1 << 38, // CdcSinks
    );

/// Declares one of the option types: its own fields first (as C#'s serializer writes a
/// derived class's properties first), then the settings every option type shares, with
/// C#'s defaults and a chained setter for each shared setting.
macro_rules! smuggler_options {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $(
                $(#[$field_meta:meta])*
                pub $field:ident: $ty:ty = $default:expr,
            )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "PascalCase", default)]
        #[non_exhaustive]
        pub struct $name {
            $( $(#[$field_meta])* pub $field: $ty, )*
            /// Port of `OperateOnTypes`: the kinds of items to export or import (default
            /// [`DEFAULT_OPERATE_ON_TYPES`]).
            pub operate_on_types: DatabaseItemType,
            /// Port of `OperateOnDatabaseRecordTypes`: the parts of the database record to
            /// export or import when [`operate_on_types`](Self::operate_on_types) includes
            /// [`DatabaseItemType::DATABASE_RECORD`] (default
            /// [`DEFAULT_OPERATE_ON_DATABASE_RECORD_TYPES`]).
            pub operate_on_database_record_types: DatabaseRecordItemType,
            /// Port of `IncludeExpired`: whether documents with an `@expires` date in the past
            /// are included (default true).
            pub include_expired: bool,
            /// Port of `IncludeArtificial`: whether artificial documents (the output of
            /// map-reduce indexes) are included (default false).
            pub include_artificial: bool,
            /// Port of `IncludeArchived`: whether archived documents are included (default
            /// true).
            pub include_archived: bool,
            /// Port of `RemoveAnalyzers`: whether the analyzers of indexes are removed.
            pub remove_analyzers: bool,
            /// Port of `TransformScript`: a JavaScript patch run on each document; `this` is
            /// the document, and `throw 'skip'` leaves it out.
            pub transform_script: Option<String>,
            /// Port of `MaxStepsForTransformScript` (default 10,000).
            pub max_steps_for_transform_script: i32,
            /// Port of `EncryptionKey`: the base64 key of an encrypted export.
            pub encryption_key: Option<String>,
            /// Port of `Collections`: the collections to export or import; empty means all.
            pub collections: Vec<String>,
            /// Port of `MaxReadOpsPerSecond`: throttles reads on the server.
            pub max_read_ops_per_second: Option<i32>,
            /// Port of `SkipCorruptedData`: whether an export continues past corrupted data
            /// (reporting it in the result) instead of stopping.
            pub skip_corrupted_data: bool,
            /// Port of the internal `IsShard`: only the server sets it.
            #[serde(rename = "IsShard")]
            is_shard: bool,
        }

        impl Default for $name {
            fn default() -> Self {
                Self {
                    $( $field: $default, )*
                    operate_on_types: DEFAULT_OPERATE_ON_TYPES,
                    operate_on_database_record_types: DEFAULT_OPERATE_ON_DATABASE_RECORD_TYPES,
                    include_expired: true,
                    include_artificial: false,
                    include_archived: true,
                    remove_analyzers: false,
                    transform_script: None,
                    max_steps_for_transform_script: DEFAULT_MAX_STEPS_FOR_TRANSFORM_SCRIPT,
                    encryption_key: None,
                    collections: Vec::new(),
                    max_read_ops_per_second: None,
                    skip_corrupted_data: false,
                    is_shard: false,
                }
            }
        }

        impl $name {
            /// The options with C#'s defaults.
            pub fn new() -> Self {
                Self::default()
            }

            /// Sets [`operate_on_types`](Self::operate_on_types).
            #[must_use]
            pub fn operate_on_types(mut self, types: DatabaseItemType) -> Self {
                self.operate_on_types = types;
                self
            }

            /// Sets [`operate_on_database_record_types`](Self::operate_on_database_record_types).
            #[must_use]
            pub fn operate_on_database_record_types(mut self, types: DatabaseRecordItemType) -> Self {
                self.operate_on_database_record_types = types;
                self
            }

            /// Sets [`include_expired`](Self::include_expired).
            #[must_use]
            pub fn include_expired(mut self, include: bool) -> Self {
                self.include_expired = include;
                self
            }

            /// Sets [`include_artificial`](Self::include_artificial).
            #[must_use]
            pub fn include_artificial(mut self, include: bool) -> Self {
                self.include_artificial = include;
                self
            }

            /// Sets [`include_archived`](Self::include_archived).
            #[must_use]
            pub fn include_archived(mut self, include: bool) -> Self {
                self.include_archived = include;
                self
            }

            /// Sets [`remove_analyzers`](Self::remove_analyzers).
            #[must_use]
            pub fn remove_analyzers(mut self, remove: bool) -> Self {
                self.remove_analyzers = remove;
                self
            }

            /// Sets [`transform_script`](Self::transform_script).
            #[must_use]
            pub fn transform_script(mut self, script: impl Into<String>) -> Self {
                self.transform_script = Some(script.into());
                self
            }

            /// Sets [`max_steps_for_transform_script`](Self::max_steps_for_transform_script).
            #[must_use]
            pub fn max_steps_for_transform_script(mut self, steps: i32) -> Self {
                self.max_steps_for_transform_script = steps;
                self
            }

            /// Sets [`encryption_key`](Self::encryption_key).
            #[must_use]
            pub fn encryption_key(mut self, key: impl Into<String>) -> Self {
                self.encryption_key = Some(key.into());
                self
            }

            /// Sets [`collections`](Self::collections).
            #[must_use]
            pub fn collections<I, S>(mut self, collections: I) -> Self
            where
                I: IntoIterator<Item = S>,
                S: Into<String>,
            {
                self.collections = collections.into_iter().map(Into::into).collect();
                self
            }

            /// Sets [`max_read_ops_per_second`](Self::max_read_ops_per_second).
            #[must_use]
            pub fn max_read_ops_per_second(mut self, max: i32) -> Self {
                self.max_read_ops_per_second = Some(max);
                self
            }

            /// Sets [`skip_corrupted_data`](Self::skip_corrupted_data).
            #[must_use]
            pub fn skip_corrupted_data(mut self, skip: bool) -> Self {
                self.skip_corrupted_data = skip;
                self
            }
        }
    };
}

smuggler_options! {
    /// Port of `DatabaseSmugglerOptions`: the settings exports and imports share. The
    /// smuggler takes [`DatabaseSmugglerExportOptions`] and [`DatabaseSmugglerImportOptions`];
    /// this type is the C# base class, which import options can be made from.
    pub struct DatabaseSmugglerOptions {}
}

smuggler_options! {
    /// Port of `DatabaseSmugglerExportOptions`: what
    /// [`DatabaseSmuggler::export`](super::DatabaseSmuggler::export) exports.
    ///
    /// ```
    /// use ravendb_client::documents::smuggler::{
    ///     DatabaseItemType, DatabaseSmugglerExportOptions, ExportCompressionAlgorithm,
    /// };
    ///
    /// let options = DatabaseSmugglerExportOptions::new()
    ///     .operate_on_types(DatabaseItemType::DOCUMENTS | DatabaseItemType::INDEXES)
    ///     .collections(["Orders", "Employees"])
    ///     .compression_algorithm(ExportCompressionAlgorithm::Gzip);
    /// assert!(options.include_expired);
    /// ```
    pub struct DatabaseSmugglerExportOptions {
        /// Port of `CompressionAlgorithm`: how the server compresses the export; `None` lets
        /// the server choose.
        pub compression_algorithm: Option<ExportCompressionAlgorithm> = None,
    }
}

smuggler_options! {
    /// Port of `DatabaseSmugglerImportOptions`: what
    /// [`DatabaseSmuggler::import`](super::DatabaseSmuggler::import) imports.
    ///
    /// ```
    /// use ravendb_client::documents::smuggler::DatabaseSmugglerImportOptions;
    ///
    /// let options = DatabaseSmugglerImportOptions::new().skip_revision_creation(true);
    /// assert!(options.skip_revision_creation);
    /// ```
    pub struct DatabaseSmugglerImportOptions {
        /// Port of `SkipRevisionCreation`: whether imported documents skip the revisions the
        /// database's revisions configuration would create.
        pub skip_revision_creation: bool = false,
    }
}

impl DatabaseSmugglerExportOptions {
    /// Sets [`compression_algorithm`](Self::compression_algorithm).
    #[must_use]
    pub fn compression_algorithm(mut self, algorithm: ExportCompressionAlgorithm) -> Self {
        self.compression_algorithm = Some(algorithm);
        self
    }
}

impl DatabaseSmugglerImportOptions {
    /// Sets [`skip_revision_creation`](Self::skip_revision_creation).
    #[must_use]
    pub fn skip_revision_creation(mut self, skip: bool) -> Self {
        self.skip_revision_creation = skip;
        self
    }
}

/// Port of the `DatabaseSmugglerImportOptions(DatabaseSmugglerOptions)` constructor: copies
/// what C# copies (`IncludeExpired`, `IncludeArtificial`, `IncludeArchived`,
/// `MaxStepsForTransformScript`, `OperateOnTypes`, `RemoveAnalyzers`, `TransformScript`);
/// the rest keeps the import defaults.
macro_rules! import_options_from {
    ($source:ty) => {
        impl From<&$source> for DatabaseSmugglerImportOptions {
            fn from(options: &$source) -> Self {
                Self {
                    include_expired: options.include_expired,
                    include_artificial: options.include_artificial,
                    include_archived: options.include_archived,
                    max_steps_for_transform_script: options.max_steps_for_transform_script,
                    operate_on_types: options.operate_on_types.clone(),
                    remove_analyzers: options.remove_analyzers,
                    transform_script: options.transform_script.clone(),
                    ..Self::default()
                }
            }
        }
    };
}

import_options_from!(DatabaseSmugglerOptions);
import_options_from!(DatabaseSmugglerExportOptions);

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn defaults_match_csharp() {
        let options = DatabaseSmugglerOptions::new();
        assert_eq!(options.operate_on_types, DEFAULT_OPERATE_ON_TYPES);
        assert_eq!(
            options.operate_on_database_record_types,
            DEFAULT_OPERATE_ON_DATABASE_RECORD_TYPES
        );
        assert!(options.include_expired);
        assert!(!options.include_artificial);
        assert!(options.include_archived);
        assert_eq!(options.max_steps_for_transform_script, 10_000);
        assert!(options.collections.is_empty());
        assert!(DEFAULT_OPERATE_ON_TYPES.contains(DatabaseItemType::TIME_SERIES_DELETED_RANGES));
        assert!(!DEFAULT_OPERATE_ON_TYPES.contains(DatabaseItemType::TOMBSTONES));
        // Every record type C# 7.2 knows: bits 0 to 38 but 3.
        assert_eq!(
            DEFAULT_OPERATE_ON_DATABASE_RECORD_TYPES.bits(),
            ((1u64 << 39) - 1) & !(1 << 3)
        );
    }

    #[test]
    fn export_options_serialize_as_csharp() {
        // What C#'s default serializer writes for `new DatabaseSmugglerExportOptions()`:
        // the derived property first, nulls included.
        let text = serde_json::to_string(&DatabaseSmugglerExportOptions::new()).unwrap();
        assert_eq!(
            text,
            concat!(
                r#"{"CompressionAlgorithm":null,"#,
                r#""OperateOnTypes":"Documents, RevisionDocuments, Indexes, Identities, Conflicts, CompareExchange, DatabaseRecord, Attachments, CounterGroups, Subscriptions, TimeSeries, ReplicationHubCertificates, TimeSeriesDeletedRanges","#,
                r#""OperateOnDatabaseRecordTypes":"ConflictSolverConfig, Settings, Revisions, Expiration, PeriodicBackups, ExternalReplications, RavenConnectionStrings, SqlConnectionStrings, RavenEtls, SqlEtls, Client, Sorters, SinkPullReplications, HubPullReplications, TimeSeries, DocumentsCompression, Analyzers, LockMode, OlapConnectionStrings, OlapEtls, ElasticSearchConnectionStrings, ElasticSearchEtls, PostgreSQLIntegration, QueueConnectionStrings, QueueEtls, IndexesHistory, Refresh, QueueSinks, DataArchival, SnowflakeConnectionStrings, SnowflakeEtls, EmbeddingsGenerations, AiConnectionStrings, GenAiEtls, AiAgents, RemoteAttachments, SchemaValidation, CdcSinks","#,
                r#""IncludeExpired":true,"IncludeArtificial":false,"IncludeArchived":true,"#,
                r#""RemoveAnalyzers":false,"TransformScript":null,"MaxStepsForTransformScript":10000,"#,
                r#""EncryptionKey":null,"Collections":[],"MaxReadOpsPerSecond":null,"#,
                r#""SkipCorruptedData":false,"IsShard":false}"#
            )
        );
        let chosen = DatabaseSmugglerExportOptions::new()
            .compression_algorithm(ExportCompressionAlgorithm::Gzip)
            .operate_on_types(DatabaseItemType::DOCUMENTS)
            .collections(["Orders"])
            .transform_script("this.Foo = 1;")
            .max_read_ops_per_second(200)
            .skip_corrupted_data(true);
        let json = serde_json::to_value(&chosen).unwrap();
        assert_eq!(json["CompressionAlgorithm"], "Gzip");
        assert_eq!(json["OperateOnTypes"], "Documents");
        assert_eq!(json["Collections"], json!(["Orders"]));
        assert_eq!(json["TransformScript"], "this.Foo = 1;");
        assert_eq!(json["MaxReadOpsPerSecond"], 200);
        assert_eq!(json["SkipCorruptedData"], true);
    }

    #[test]
    fn import_options_serialize_and_round_trip() {
        let options = DatabaseSmugglerImportOptions::new()
            .skip_revision_creation(true)
            .operate_on_types(DatabaseItemType::DOCUMENTS | DatabaseItemType::ATTACHMENTS)
            .encryption_key("key");
        // Newtonsoft writes the derived class's properties first.
        assert!(
            serde_json::to_string(&options)
                .unwrap()
                .starts_with(r#"{"SkipRevisionCreation":true,"OperateOnTypes":"#)
        );
        let json = serde_json::to_value(&options).unwrap();
        assert_eq!(json["OperateOnTypes"], "Documents, Attachments");
        assert_eq!(json["EncryptionKey"], "key");
        let back: DatabaseSmugglerImportOptions = serde_json::from_value(json).unwrap();
        assert_eq!(back, options);
        // Missing properties take the defaults; unknown ones are ignored.
        let sparse: DatabaseSmugglerImportOptions =
            serde_json::from_value(json!({"IncludeExpired": false, "Future": 1})).unwrap();
        assert!(!sparse.include_expired);
        assert_eq!(sparse.operate_on_types, DEFAULT_OPERATE_ON_TYPES);
        assert_eq!(
            serde_json::to_value(DatabaseSmugglerOptions::new()).unwrap()["IsShard"],
            Value::Bool(false)
        );
    }

    #[test]
    fn import_options_copy_what_csharp_copies() {
        let export = DatabaseSmugglerExportOptions::new()
            .operate_on_types(DatabaseItemType::DOCUMENTS)
            .operate_on_database_record_types(DatabaseRecordItemType::SETTINGS)
            .collections(["Orders"])
            .transform_script("this.Foo = 1;")
            .include_expired(false)
            .include_artificial(true)
            .include_archived(false)
            .remove_analyzers(true)
            .max_steps_for_transform_script(5)
            .compression_algorithm(ExportCompressionAlgorithm::Zstd);
        let import = DatabaseSmugglerImportOptions::from(&export);
        assert_eq!(import.operate_on_types, DatabaseItemType::DOCUMENTS);
        assert_eq!(import.transform_script.as_deref(), Some("this.Foo = 1;"));
        assert!(!import.include_expired);
        assert!(import.include_artificial);
        assert!(!import.include_archived);
        assert!(import.remove_analyzers);
        assert_eq!(import.max_steps_for_transform_script, 5);
        // Not copied by C#: collections and the record types keep the defaults.
        assert!(import.collections.is_empty());
        assert_eq!(
            import.operate_on_database_record_types,
            DEFAULT_OPERATE_ON_DATABASE_RECORD_TYPES
        );
        let base = DatabaseSmugglerOptions::new().include_expired(false);
        assert!(!DatabaseSmugglerImportOptions::from(&base).include_expired);
    }
}
