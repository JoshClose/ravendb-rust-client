//! Port of `Raven.Client/Documents/Smuggler/DatabaseItemType.cs`: the `[Flags]` enums
//! `DatabaseItemType` and `DatabaseRecordItemType`, which say what an export or import
//! covers.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::ops::{BitAnd, BitOr, BitOrAssign, Sub, SubAssign};

/// Declares a C# `[Flags]` enum the client sends by name: a set of known flags (with C#'s
/// numeric values) plus names this client version doesn't know, which are kept and written
/// back.
///
/// Written as Newtonsoft.Json's `StringEnumConverter` writes flags: the names of the set
/// flags, lowest value first, joined with `", "`, and `"None"` when nothing is set.
macro_rules! smuggler_flags {
    (
        $(#[$meta:meta])*
        pub struct $name:ident: $repr:ty {
            $( $(#[$flag_meta:meta])* $flag:ident = $bit:expr => $wire:literal, )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
        pub struct $name {
            bits: $repr,
            unknown: Vec<String>,
        }

        impl $name {
            /// `None`: nothing.
            pub const NONE: Self = Self::from_bits(0);
            $( $(#[$flag_meta])* pub const $flag: Self = Self::from_bits($bit); )*

            const NAMES: &'static [($repr, &'static str)] = &[ $( ($bit, $wire), )* ];

            pub(crate) const fn from_bits(bits: $repr) -> Self {
                Self {
                    bits,
                    unknown: Vec::new(),
                }
            }

            /// The C# numeric value of the known flags.
            pub fn bits(&self) -> $repr {
                self.bits
            }

            /// Whether nothing is set (C#'s `None`).
            pub fn is_empty(&self) -> bool {
                self.bits == 0 && self.unknown.is_empty()
            }

            /// Whether every flag of `other` is set.
            pub fn contains(&self, other: Self) -> bool {
                self.bits & other.bits == other.bits
                    && other.unknown.iter().all(|name| self.unknown.contains(name))
            }

            /// Sets the flags of `other` (C#'s `|=`).
            pub fn insert(&mut self, other: Self) {
                self.bits |= other.bits;
                for name in other.unknown {
                    if !self.unknown.contains(&name) {
                        self.unknown.push(name);
                    }
                }
            }

            /// Clears the flags of `other` (C#'s `&= ~other`).
            pub fn remove(&mut self, other: Self) {
                self.bits &= !other.bits;
                self.unknown.retain(|name| !other.unknown.contains(name));
            }

            /// The names this client version doesn't know, as given to [`parse`](Self::parse).
            pub fn unknown_names(&self) -> &[String] {
                &self.unknown
            }

            /// Port of `Enum.Parse` for this flags enum: names separated by commas, spaces
            /// around them ignored, `"None"` for nothing. Names this client version doesn't
            /// know are kept, so a newer server's types can be sent.
            pub fn parse(value: &str) -> Self {
                let mut result = Self::NONE;
                for name in value.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                    match Self::NAMES.iter().find(|(_, known)| *known == name) {
                        Some((bit, _)) => result.bits |= bit,
                        None if name == "None" => {}
                        None => {
                            if !result.unknown.iter().any(|known| known == name) {
                                result.unknown.push(name.to_owned());
                            }
                        }
                    }
                }
                result
            }
        }

        impl BitOr for $name {
            type Output = Self;

            fn bitor(mut self, rhs: Self) -> Self {
                self.insert(rhs);
                self
            }
        }

        impl BitOrAssign for $name {
            fn bitor_assign(&mut self, rhs: Self) {
                self.insert(rhs);
            }
        }

        impl BitAnd for $name {
            type Output = Self;

            fn bitand(mut self, rhs: Self) -> Self {
                self.bits &= rhs.bits;
                self.unknown.retain(|name| rhs.unknown.contains(name));
                self
            }
        }

        impl Sub for $name {
            type Output = Self;

            fn sub(mut self, rhs: Self) -> Self {
                self.remove(rhs);
                self
            }
        }

        impl SubAssign for $name {
            fn sub_assign(&mut self, rhs: Self) {
                self.remove(rhs);
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let names: Vec<&str> = Self::NAMES
                    .iter()
                    .filter(|(bit, _)| self.bits & bit != 0)
                    .map(|(_, name)| *name)
                    .chain(self.unknown.iter().map(String::as_str))
                    .collect();
                if names.is_empty() {
                    f.write_str("None")
                } else {
                    f.write_str(&names.join(", "))
                }
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                Ok(Self::parse(&String::deserialize(deserializer)?))
            }
        }
    };
}

smuggler_flags! {
    /// Port of `DatabaseItemType`, a C# `[Flags]` enum: the kinds of items an export or
    /// import covers (`DatabaseSmugglerOptions.OperateOnTypes`).
    ///
    /// ```
    /// use ravendb_client::documents::smuggler::DatabaseItemType;
    ///
    /// let mut types = DatabaseItemType::DOCUMENTS | DatabaseItemType::INDEXES;
    /// assert_eq!(types.to_string(), "Documents, Indexes");
    /// types -= DatabaseItemType::INDEXES;
    /// assert!(types.contains(DatabaseItemType::DOCUMENTS));
    /// assert_eq!(DatabaseItemType::parse("Documents, Attachments").bits(), 1 | 1 << 14);
    /// ```
    pub struct DatabaseItemType: u32 {
        /// `Documents`.
        DOCUMENTS = 1 << 0 => "Documents",
        /// `RevisionDocuments`.
        REVISION_DOCUMENTS = 1 << 1 => "RevisionDocuments",
        /// `Indexes`.
        INDEXES = 1 << 2 => "Indexes",
        /// `Identities`.
        IDENTITIES = 1 << 4 => "Identities",
        /// `Tombstones`.
        TOMBSTONES = 1 << 5 => "Tombstones",
        /// `LegacyAttachments`.
        LEGACY_ATTACHMENTS = 1 << 6 => "LegacyAttachments",
        /// `Conflicts`.
        CONFLICTS = 1 << 7 => "Conflicts",
        /// `CompareExchange`.
        COMPARE_EXCHANGE = 1 << 8 => "CompareExchange",
        /// `LegacyDocumentDeletions`.
        LEGACY_DOCUMENT_DELETIONS = 1 << 9 => "LegacyDocumentDeletions",
        /// `LegacyAttachmentDeletions`.
        LEGACY_ATTACHMENT_DELETIONS = 1 << 10 => "LegacyAttachmentDeletions",
        /// `DatabaseRecord`.
        DATABASE_RECORD = 1 << 11 => "DatabaseRecord",
        /// `Unknown` (a C# flag of that name, not a type this client doesn't know).
        UNKNOWN = 1 << 12 => "Unknown",
        /// `Attachments`.
        ATTACHMENTS = 1 << 14 => "Attachments",
        /// `CounterGroups`: counters.
        COUNTER_GROUPS = 1 << 15 => "CounterGroups",
        /// `Subscriptions`.
        SUBSCRIPTIONS = 1 << 16 => "Subscriptions",
        /// `CompareExchangeTombstones`.
        COMPARE_EXCHANGE_TOMBSTONES = 1 << 17 => "CompareExchangeTombstones",
        /// `TimeSeries`.
        TIME_SERIES = 1 << 18 => "TimeSeries",
        /// `ReplicationHubCertificates`.
        REPLICATION_HUB_CERTIFICATES = 1 << 19 => "ReplicationHubCertificates",
        /// `TimeSeriesDeletedRanges`.
        TIME_SERIES_DELETED_RANGES = 1 << 20 => "TimeSeriesDeletedRanges",
    }
}

smuggler_flags! {
    /// Port of `DatabaseRecordItemType`, a C# `[Flags]` enum (a `long` since RavenDB 7.2): the
    /// parts of the database record an export or import covers when it includes
    /// [`DatabaseItemType::DATABASE_RECORD`]
    /// (`DatabaseSmugglerOptions.OperateOnDatabaseRecordTypes`).
    ///
    /// ```
    /// use ravendb_client::documents::smuggler::DatabaseRecordItemType;
    ///
    /// let types = DatabaseRecordItemType::CLIENT | DatabaseRecordItemType::SORTERS;
    /// assert_eq!(types.to_string(), "Client, Sorters");
    /// ```
    pub struct DatabaseRecordItemType: u64 {
        /// `ConflictSolverConfig`.
        CONFLICT_SOLVER_CONFIG = 1 << 0 => "ConflictSolverConfig",
        /// `Settings`.
        SETTINGS = 1 << 1 => "Settings",
        /// `Revisions`.
        REVISIONS = 1 << 2 => "Revisions",
        /// `Expiration`.
        EXPIRATION = 1 << 4 => "Expiration",
        /// `PeriodicBackups`.
        PERIODIC_BACKUPS = 1 << 5 => "PeriodicBackups",
        /// `ExternalReplications`.
        EXTERNAL_REPLICATIONS = 1 << 6 => "ExternalReplications",
        /// `RavenConnectionStrings`.
        RAVEN_CONNECTION_STRINGS = 1 << 7 => "RavenConnectionStrings",
        /// `SqlConnectionStrings`.
        SQL_CONNECTION_STRINGS = 1 << 8 => "SqlConnectionStrings",
        /// `RavenEtls`.
        RAVEN_ETLS = 1 << 9 => "RavenEtls",
        /// `SqlEtls`.
        SQL_ETLS = 1 << 10 => "SqlEtls",
        /// `Client`: the client configuration.
        CLIENT = 1 << 11 => "Client",
        /// `Sorters`.
        SORTERS = 1 << 12 => "Sorters",
        /// `SinkPullReplications`.
        SINK_PULL_REPLICATIONS = 1 << 13 => "SinkPullReplications",
        /// `HubPullReplications`.
        HUB_PULL_REPLICATIONS = 1 << 14 => "HubPullReplications",
        /// `TimeSeries`: the time-series configuration.
        TIME_SERIES = 1 << 15 => "TimeSeries",
        /// `DocumentsCompression`.
        DOCUMENTS_COMPRESSION = 1 << 16 => "DocumentsCompression",
        /// `Analyzers`.
        ANALYZERS = 1 << 17 => "Analyzers",
        /// `LockMode`.
        LOCK_MODE = 1 << 18 => "LockMode",
        /// `OlapConnectionStrings`.
        OLAP_CONNECTION_STRINGS = 1 << 19 => "OlapConnectionStrings",
        /// `OlapEtls`.
        OLAP_ETLS = 1 << 20 => "OlapEtls",
        /// `ElasticSearchConnectionStrings`.
        ELASTIC_SEARCH_CONNECTION_STRINGS = 1 << 21 => "ElasticSearchConnectionStrings",
        /// `ElasticSearchEtls`.
        ELASTIC_SEARCH_ETLS = 1 << 22 => "ElasticSearchEtls",
        /// `PostgreSQLIntegration`.
        POSTGRE_SQL_INTEGRATION = 1 << 23 => "PostgreSQLIntegration",
        /// `QueueConnectionStrings`.
        QUEUE_CONNECTION_STRINGS = 1 << 24 => "QueueConnectionStrings",
        /// `QueueEtls`.
        QUEUE_ETLS = 1 << 25 => "QueueEtls",
        /// `IndexesHistory`.
        INDEXES_HISTORY = 1 << 26 => "IndexesHistory",
        /// `Refresh`.
        REFRESH = 1 << 27 => "Refresh",
        /// `QueueSinks`.
        QUEUE_SINKS = 1 << 28 => "QueueSinks",
        /// `DataArchival`.
        DATA_ARCHIVAL = 1 << 29 => "DataArchival",
        /// `SnowflakeConnectionStrings` (RavenDB 7.2).
        SNOWFLAKE_CONNECTION_STRINGS = 1 << 30 => "SnowflakeConnectionStrings",
        /// `SnowflakeEtls` (RavenDB 7.2).
        SNOWFLAKE_ETLS = 1 << 31 => "SnowflakeEtls",
        /// `EmbeddingsGenerations`: the embeddings-generation tasks (RavenDB 7.2).
        EMBEDDINGS_GENERATIONS = 1 << 32 => "EmbeddingsGenerations",
        /// `AiConnectionStrings` (RavenDB 7.2).
        AI_CONNECTION_STRINGS = 1 << 33 => "AiConnectionStrings",
        /// `GenAiEtls`: the GenAI tasks (RavenDB 7.2).
        GEN_AI_ETLS = 1 << 34 => "GenAiEtls",
        /// `AiAgents` (RavenDB 7.2).
        AI_AGENTS = 1 << 35 => "AiAgents",
        /// `RemoteAttachments`: the remote-attachments configuration (RavenDB 7.2).
        REMOTE_ATTACHMENTS = 1 << 36 => "RemoteAttachments",
        /// `SchemaValidation`: the schema-validation configuration (RavenDB 7.2).
        SCHEMA_VALIDATION = 1 << 37 => "SchemaValidation",
        /// `CdcSinks` (RavenDB 7.2).
        CDC_SINKS = 1 << 38 => "CdcSinks",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_are_written_as_newtonsoft_writes_them() {
        assert_eq!(DatabaseItemType::NONE.to_string(), "None");
        assert_eq!(DatabaseItemType::default().to_string(), "None");
        // Lowest value first, whatever order they were combined in.
        let types = DatabaseItemType::ATTACHMENTS | DatabaseItemType::DOCUMENTS;
        assert_eq!(types.to_string(), "Documents, Attachments");
        assert_eq!(
            serde_json::to_string(&types).unwrap(),
            r#""Documents, Attachments""#
        );
        assert_eq!(
            DatabaseRecordItemType::POSTGRE_SQL_INTEGRATION.to_string(),
            "PostgreSQLIntegration"
        );
    }

    #[test]
    fn flags_parse_tolerantly_and_keep_unknown_names() {
        let types = DatabaseItemType::parse("None,Documents ,  Indexes");
        assert_eq!(
            types,
            DatabaseItemType::DOCUMENTS | DatabaseItemType::INDEXES
        );
        assert!(DatabaseItemType::parse("").is_empty());
        assert_eq!(DatabaseItemType::parse("None"), DatabaseItemType::NONE);

        let record = DatabaseRecordItemType::parse("Client, FutureSinks");
        assert!(record.contains(DatabaseRecordItemType::CLIENT));
        assert_eq!(record.unknown_names(), ["FutureSinks"]);
        assert_eq!(record.to_string(), "Client, FutureSinks");
        let back: DatabaseRecordItemType =
            serde_json::from_str(r#""Client, FutureSinks""#).unwrap();
        assert_eq!(back, record);
        assert!(record.contains(DatabaseRecordItemType::parse("FutureSinks")));
    }

    #[test]
    fn record_types_past_32_bits_are_known() {
        // C# made `DatabaseRecordItemType` a `long` in 7.2 for these.
        let record = DatabaseRecordItemType::parse("Client, CdcSinks, SnowflakeEtls");
        assert!(record.unknown_names().is_empty());
        assert_eq!(record.bits(), 1 << 11 | 1 << 31 | 1 << 38);
        assert_eq!(record.to_string(), "Client, SnowflakeEtls, CdcSinks");
        assert_eq!(DatabaseRecordItemType::REMOTE_ATTACHMENTS.bits(), 1 << 36);
        assert_eq!(
            DatabaseRecordItemType::EMBEDDINGS_GENERATIONS.to_string(),
            "EmbeddingsGenerations"
        );
    }

    #[test]
    fn flags_combine_like_csharp() {
        let mut types = DatabaseItemType::DOCUMENTS;
        types |= DatabaseItemType::TOMBSTONES;
        assert_eq!(types.bits(), 1 | 1 << 5);
        types -= DatabaseItemType::DOCUMENTS;
        assert_eq!(types, DatabaseItemType::TOMBSTONES);
        let both = DatabaseItemType::DOCUMENTS | DatabaseItemType::TOMBSTONES;
        assert_eq!(
            both.clone() & DatabaseItemType::TOMBSTONES,
            DatabaseItemType::TOMBSTONES
        );
        assert_eq!(
            both - DatabaseItemType::TOMBSTONES,
            DatabaseItemType::DOCUMENTS
        );
        let mut unknown = DatabaseItemType::parse("Documents, Future");
        unknown.remove(DatabaseItemType::parse("Future"));
        assert_eq!(unknown, DatabaseItemType::DOCUMENTS);
        assert_eq!(DatabaseItemType::UNKNOWN.to_string(), "Unknown");
    }
}
