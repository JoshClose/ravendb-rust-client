//! Port of `Raven.Client/Constants.cs`.
//!
//! The nested C# classes become nested modules and the names become SCREAMING_SNAKE_CASE:
//! `Constants.Documents.Metadata.Collection` is
//! [`constants::documents::metadata::COLLECTION`](documents::metadata::COLLECTION). The
//! values are wire names and never change. Members that are `internal` in C# are
//! `pub(crate)` here.

#![allow(dead_code)] // Internal constants are ported in full even before they are used.

/// `Constants.Json`.
pub mod json {
    /// `Constants.Json.Fields`.
    pub mod fields {
        /// `$type`.
        pub const TYPE: &str = "$type";
        /// `$values`.
        pub const VALUES: &str = "$values";
    }
}

/// `Constants.QueryString` (internal in C#).
pub(crate) mod query_string {
    pub(crate) const NODE_TAG: &str = "nodeTag";
    pub(crate) const SHARD_NUMBER: &str = "shardNumber";
}

/// `Constants.Headers`: HTTP header names the client and server exchange.
pub mod headers {
    /// `Request-Time`.
    pub const REQUEST_TIME: &str = "Request-Time";
    /// `X-Forwarded-For`: the address of the client a proxy forwards the request for.
    pub const X_FORWARDED_FOR: &str = "X-Forwarded-For";
    /// `Server-Startup-Time`.
    pub const SERVER_STARTUP_TIME: &str = "Server-Startup-Time";
    /// `Refresh-Topology`: the server asks the client to fetch the database topology again.
    pub const REFRESH_TOPOLOGY: &str = "Refresh-Topology";
    /// `Topology-Etag`: the database topology etag the client knows.
    pub const TOPOLOGY_ETAG: &str = "Topology-Etag";
    /// `Cluster-Topology-Etag`: the cluster topology etag the client knows.
    pub const CLUSTER_TOPOLOGY_ETAG: &str = "Cluster-Topology-Etag";
    /// `Client-Configuration-Etag`: the client configuration etag the client knows.
    pub const CLIENT_CONFIGURATION_ETAG: &str = "Client-Configuration-Etag";
    /// `Known-Raft-Index`: the last cluster-transaction index the session saw.
    pub const LAST_KNOWN_CLUSTER_TRANSACTION_INDEX: &str = "Known-Raft-Index";
    /// `Database-Cluster-Tx-Id`.
    pub const DATABASE_CLUSTER_TRANSACTION_ID: &str = "Database-Cluster-Tx-Id";
    /// `Refresh-Client-Configuration`: the server asks the client to fetch its configuration.
    pub const REFRESH_CLIENT_CONFIGURATION: &str = "Refresh-Client-Configuration";
    /// `ETag`.
    pub const ETAG: &str = "ETag";
    /// `Raven-Client-Version`.
    pub const CLIENT_VERSION: &str = "Raven-Client-Version";
    /// `Raven-Server-Version`.
    pub const SERVER_VERSION: &str = "Raven-Server-Version";
    /// `Raven-Studio-Version`.
    pub const STUDIO_VERSION: &str = "Raven-Studio-Version";
    /// `If-Match`.
    pub const IF_MATCH: &str = "If-Match";
    /// `If-None-Match`.
    pub const IF_NONE_MATCH: &str = "If-None-Match";
    /// `Transfer-Encoding`.
    pub const TRANSFER_ENCODING: &str = "Transfer-Encoding";
    /// `Content-Encoding`.
    pub const CONTENT_ENCODING: &str = "Content-Encoding";
    /// `Accept-Encoding`.
    pub const ACCEPT_ENCODING: &str = "Accept-Encoding";
    /// `Content-Disposition`.
    pub const CONTENT_DISPOSITION: &str = "Content-Disposition";
    /// `Content-Type`.
    pub const CONTENT_TYPE: &str = "Content-Type";
    /// `Content-Length`.
    pub const CONTENT_LENGTH: &str = "Content-Length";
    /// `Origin`.
    pub const ORIGIN: &str = "Origin";
    /// `INC:`, the prefix of incremental time series names.
    pub const INCREMENTAL_TIME_SERIES_PREFIX: &str = "INC:";
    /// `Sharded`.
    pub(crate) const SHARDED: &str = "Sharded";
    /// `Attachment-Hash`.
    pub const ATTACHMENT_HASH: &str = "Attachment-Hash";
    /// `Attachment-Size`.
    pub const ATTACHMENT_SIZE: &str = "Attachment-Size";
    /// `Attachment-RemoteParameters-At`: when (UTC) the server uploads an attachment to remote
    /// storage.
    pub const ATTACHMENT_REMOTE_PARAMETERS_AT: &str = "Attachment-RemoteParameters-At";
    /// `Attachment-RemoteParameters-Flags`: the remote-attachment flags
    /// ([`RemoteAttachmentFlags`](crate::documents::attachments::RemoteAttachmentFlags)).
    pub const ATTACHMENT_REMOTE_PARAMETERS_FLAGS: &str = "Attachment-RemoteParameters-Flags";
    /// `Attachment-RemoteParameters-Identifier`: the remote storage destination an attachment
    /// is uploaded to.
    pub const ATTACHMENT_REMOTE_PARAMETERS_IDENTIFIER: &str =
        "Attachment-RemoteParameters-Identifier";
    /// `Database-Missing`: set by the server when the requested database doesn't exist.
    pub(crate) const DATABASE_MISSING: &str = "Database-Missing";
    /// `Command-Type`: the header of each attachment part of a multipart batch.
    pub(crate) const COMMAND_TYPE: &str = "Command-Type";
    /// `AttachmentStream`: the `Command-Type` of an attachment part.
    pub(crate) const ATTACHMENT_STREAM: &str = "AttachmentStream";

    /// `Constants.Headers.Encodings` (internal in C#). Brotli is not compiled into the C#
    /// client (`FEATURE_BROTLI_SUPPORT` is not defined), so it is not listed.
    pub(crate) mod encodings {
        pub(crate) const GZIP: &str = "gzip";
        pub(crate) const DEFLATE: &str = "deflate";
        pub(crate) const ZSTD: &str = "zstd";
    }
}

/// `Constants.Platform`.
pub mod platform {
    /// `Constants.Platform.Windows`.
    pub mod windows {
        /// `MaxPath` (`short.MaxValue`).
        pub const MAX_PATH: usize = 32767;
        /// File names Windows reserves (internal in C#).
        pub(crate) const RESERVED_FILE_NAMES: &[&str] = &[
            "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
            "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
            "clock$",
        ];
    }

    /// `Constants.Platform.Linux`.
    pub mod linux {
        /// `MaxPath`.
        pub const MAX_PATH: usize = 4096;
        /// `MaxFileNameLength`.
        pub const MAX_FILE_NAME_LENGTH: usize = 230;
    }
}

/// `Constants.Certificates`.
pub mod certificates {
    /// `certificates/`.
    pub const PREFIX: &str = "certificates/";
    /// `MaxNumberOfCertsWithSameHash`.
    pub const MAX_NUMBER_OF_CERTS_WITH_SAME_HASH: usize = 5;
    pub(crate) const SERVER_AUTHENTICATION_OID: &str = "1.3.6.1.5.5.7.3.1";
    pub(crate) const CLIENT_AUTHENTICATION_OID: &str = "1.3.6.1.5.5.7.3.2";
    pub(crate) const SERVER_CERT_EXTENSION_OID: &str = "1.3.6.1.4.1.45751.2.1";
    pub(crate) const SSO_USER_ID_EXTENSION_OID: &str = "1.3.6.1.4.1.45751.2.2";
}

/// `Constants.Network` (internal in C#).
pub(crate) mod network {
    pub(crate) const ANY_IP: &str = "0.0.0.0";
    pub(crate) const ZERO_VALUE: u16 = 0;
    pub(crate) const DEFAULT_SECURED_RAVENDB_HTTP_PORT: u16 = 443;
    pub(crate) const DEFAULT_SECURED_RAVENDB_TCP_PORT: u16 = 38888;
}

/// `Constants.DatabaseSettings` (internal in C#).
pub(crate) mod database_settings {
    pub(crate) const STUDIO_ID: &str = "DatabaseSettings/Studio";
}

/// `Constants.Configuration`.
pub mod configuration {
    /// `Constants.Configuration.Indexes` (internal in C#).
    pub(crate) mod indexes {
        pub(crate) const INDEXING_STATIC_SEARCH_ENGINE_TYPE: &str =
            "Indexing.Static.SearchEngineType";
    }

    /// `Configuration/Client`.
    pub const CLIENT_ID: &str = "Configuration/Client";
    /// `Configuration/Studio`.
    pub const STUDIO_ID: &str = "Configuration/Studio";
}

/// `Constants.Quill` (internal in C#).
pub(crate) mod quill {
    pub(crate) const CONFIG_DATABASE: &str = "quill-config";
    pub(crate) const APP_ID_PREFIX: &str = "apps/";
    pub(crate) const APPLICATION_DATABASE_PROPERTY_NAME: &str = "Database";
}

/// `Constants.Counters`.
pub mod counters {
    /// `@all_counters`.
    pub const ALL: &str = "@all_counters";
}

/// `Constants.TimeSeries`.
pub mod time_series {
    pub(crate) const SELECT_FIELD_NAME: &str = "timeseries";
    pub(crate) const QUERY_FUNCTION: &str = "__timeSeriesQueryFunction";
    /// `@all_timeseries`.
    pub const ALL: &str = "@all_timeseries";
}

/// `Constants.Documents`.
pub mod documents {
    /// `db/`.
    pub const PREFIX: &str = "db/";
    /// The longest allowed database name.
    pub const MAX_DATABASE_NAME_LENGTH: usize = 128;

    /// `Constants.Documents.Metadata`: keys of the `@metadata` object.
    pub mod metadata {
        /// `@edges`.
        pub const EDGES: &str = "@edges";
        /// `@collection`.
        pub const COLLECTION: &str = "@collection";
        /// `@projection`.
        pub const PROJECTION: &str = "@projection";
        /// `@metadata`.
        pub const KEY: &str = "@metadata";
        /// `@id`.
        pub const ID: &str = "@id";
        /// `@conflict`.
        pub const CONFLICT: &str = "@conflict";
        /// `Id`.
        pub const ID_PROPERTY: &str = "Id";
        /// `@flags`.
        pub const FLAGS: &str = "@flags";
        /// `@attachments`.
        pub const ATTACHMENTS: &str = "@attachments";
        /// `@counters`.
        pub const COUNTERS: &str = "@counters";
        /// `@timeseries`.
        pub const TIME_SERIES: &str = "@timeseries";
        /// `@timeseries-named-values`.
        pub const TIME_SERIES_NAMED_VALUES: &str = "@timeseries-named-values";
        /// `@counters-snapshot`.
        pub const REVISION_COUNTERS: &str = "@counters-snapshot";
        /// `@timeseries-snapshot`.
        pub const REVISION_TIME_SERIES: &str = "@timeseries-snapshot";
        /// `@legacy-attachment-metadata`.
        pub const LEGACY_ATTACHMENTS_METADATA: &str = "@legacy-attachment-metadata";
        /// `@index-score`.
        pub const INDEX_SCORE: &str = "@index-score";
        /// `@spatial`.
        pub const SPATIAL_RESULT: &str = "@spatial";
        /// `@last-modified`.
        pub const LAST_MODIFIED: &str = "@last-modified";
        /// `Raven-Clr-Type`: the .NET type name C# writes (ADR-0004).
        pub const RAVEN_CLR_TYPE: &str = "Raven-Clr-Type";
        /// `Raven-Rust-Type`: the Rust type name this client writes by default (ADR-0004).
        /// Not part of the C# constants.
        pub const RAVEN_RUST_TYPE: &str = "Raven-Rust-Type";
        /// `@change-vector`.
        pub const CHANGE_VECTOR: &str = "@change-vector";
        /// `@expires`.
        pub const EXPIRES: &str = "@expires";
        /// `@refresh`.
        pub const REFRESH: &str = "@refresh";
        /// `@archive-at`.
        pub const ARCHIVE_AT: &str = "@archive-at";
        /// `@archived`.
        pub const ARCHIVED: &str = "@archived";
        /// `HasValue`.
        pub const HAS_VALUE: &str = "HasValue";
        /// `@etag`.
        pub const ETAG: &str = "@etag";
        /// `@quantization`.
        pub const QUANTIZATION: &str = "@quantization";
        pub(crate) const GEN_AI_HASHES: &str = "@gen-ai-hashes";

        /// `Constants.Documents.Metadata.Sharding` (internal in C#).
        pub(crate) mod sharding {
            pub(crate) const SHARD_NUMBER: &str = "@shard-number";

            pub(crate) mod querying {
                pub(crate) const ORDER_BY_FIELDS: &str = "@order-by-fields";
                pub(crate) const SUGGESTIONS_POPULARITY_FIELDS: &str = "@suggestions-popularity";
                pub(crate) const RESULT_DATA_HASH: &str = "@data-hash";
            }

            pub(crate) mod subscription {
                pub(crate) const NON_PERSISTENT_FLAGS: &str = "@non-persistent-flags";
            }
        }
    }

    /// `Constants.Documents.Collections`.
    pub mod collections {
        /// `@all_docs`.
        pub const ALL_DOCUMENTS_COLLECTION: &str = "@all_docs";
        /// `@empty`.
        pub const EMPTY_COLLECTION: &str = "@empty";
        /// `@embeddings-cache`.
        pub const EMBEDDINGS_CACHE_COLLECTION: &str = "@embeddings-cache";
        /// `@conversations`: AI agent conversations.
        pub const AI_AGENT_CONVERSATION_COLLECTION: &str = "@conversations";
        /// `@conversations-history`.
        pub const AI_AGENT_CONVERSATION_HISTORY_COLLECTION: &str = "@conversations-history";
        /// `@conversations-debug`.
        pub const AI_AGENT_CONVERSATION_DEBUG_COLLECTION: &str = "@conversations-debug";
    }

    /// `Constants.Documents.Ai` (internal in C#).
    pub(crate) mod ai {
        pub(crate) const AI_AGENT_ID_PREFIX: &str = "Conversations";
    }

    /// `Constants.Documents.Indexing`.
    pub mod indexing {
        /// `ReplacementOf/`.
        pub const SIDE_BY_SIDE_INDEX_NAME_PREFIX: &str = "ReplacementOf/";

        /// `Constants.Documents.Indexing.Fields`.
        pub mod fields {
            /// `Count`.
            pub const COUNT_FIELD_NAME: &str = "Count";
            /// `id()`.
            pub const DOCUMENT_ID_FIELD_NAME: &str = "id()";
            /// `id`.
            pub const DOCUMENT_ID_METHOD_NAME: &str = "id";
            /// `sourceDocId()`.
            pub const SOURCE_DOCUMENT_ID_FIELD_NAME: &str = "sourceDocId()";
            /// `hash(key())`.
            pub const REDUCE_KEY_HASH_FIELD_NAME: &str = "hash(key())";
            /// `key()`.
            pub const REDUCE_KEY_VALUE_FIELD_NAME: &str = "key()";
            /// `value()`.
            pub const VALUE_FIELD_NAME: &str = "value()";
            /// `__all_fields`.
            pub const ALL_FIELDS: &str = "__all_fields";
            /// `__all_stored_fields`.
            pub const ALL_STORED_FIELDS: &str = "__all_stored_fields";
            /// `spatial(shape)`.
            pub const SPATIAL_SHAPE_FIELD_NAME: &str = "spatial(shape)";
            pub(crate) const RANGE_FIELD_SUFFIX: &str = "_Range";
            /// `_L_Range`.
            pub const RANGE_FIELD_SUFFIX_LONG: &str = "_L_Range";
            /// `_D_Range`.
            pub const RANGE_FIELD_SUFFIX_DOUBLE: &str = "_D_Range";
            pub(crate) const TIME_FIELD_SUFFIX: &str = "_Time";
            /// `NULL_VALUE`.
            pub const NULL_VALUE: &str = "NULL_VALUE";
            /// `EMPTY_STRING`.
            pub const EMPTY_STRING: &str = "EMPTY_STRING";

            /// `Constants.Documents.Indexing.Fields.JavaScript`.
            pub mod java_script {
                /// `$value`.
                pub const VALUE_PROPERTY_NAME: &str = "$value";
                /// `$options`.
                pub const OPTIONS_PROPERTY_NAME: &str = "$options";
                /// `$name`.
                pub const NAME_PROPERTY_NAME: &str = "$name";
                /// `$spatial`.
                pub const SPATIAL_PROPERTY_NAME: &str = "$spatial";
                /// `$boost`.
                pub const BOOST_PROPERTY_NAME: &str = "$boost";
                /// `$vector`.
                pub const VECTOR_PROPERTY_NAME: &str = "$vector";
                /// `$loadvector`.
                pub const LOAD_VECTOR_PROPERTY_NAME: &str = "$loadvector";
                pub(crate) const LOAD_VECTOR_EMBEDDING_SOURCE_DOCUMENT_ID: &str =
                    "$embeddingSourceDocumentId";
                pub(crate) const LOAD_VECTOR_EMBEDDING_SOURCE_DOCUMENT_COLLECTION_NAME: &str =
                    "$embeddingSourceDocumentCollectionName";
            }
        }

        /// `Constants.Documents.Indexing.Spatial`.
        pub mod spatial {
            /// `DefaultDistanceErrorPct`.
            pub const DEFAULT_DISTANCE_ERROR_PCT: f64 = 0.025;
            /// `EarthMeanRadiusKm`.
            pub const EARTH_MEAN_RADIUS_KM: f64 = 6371.0087714;
            /// `MilesToKm`.
            pub const MILES_TO_KM: f64 = 1.60934;
        }

        /// `Constants.Documents.Indexing.Analyzers` (internal in C#).
        pub(crate) mod analyzers {
            pub(crate) const DEFAULT: &str = "LowerCaseKeywordAnalyzer";
            pub(crate) const DEFAULT_EXACT: &str = "KeywordAnalyzer";
            pub(crate) const DEFAULT_SEARCH: &str = "RavenStandardAnalyzer";
        }
    }

    /// `Constants.Documents.Querying`.
    pub mod querying {
        /// `Constants.Documents.Querying.Facet`.
        pub mod facet {
            /// `@AllResults`.
            pub const ALL_RESULTS: &str = "@AllResults";
        }

        /// `Constants.Documents.Querying.Fields` (internal in C#).
        pub(crate) mod fields {
            pub(crate) const POWER_BI_JSON_FIELD_NAME: &str = "json()";
        }

        /// `Constants.Documents.Querying.Sharding`.
        pub mod sharding {
            pub(crate) const SHARD_CONTEXT_PARAMETER_NAME: &str = "__shardContext";
            pub(crate) const SHARD_CONTEXT_DOCUMENT_IDS: &str = "DocumentIds";
            pub(crate) const SHARD_CONTEXT_PREFIXES: &str = "Prefixes";
        }

        /// `Constants.Documents.Querying.Terms`.
        pub mod terms {
            pub(crate) const LEFT_NULL_VALUE_OF_BETWEEN_QUERY: &str = "*";
            pub(crate) const RIGHT_NULL_VALUE_OF_BETWEEN_QUERY: &str = "NULL";
        }
    }

    /// `Constants.Documents.PeriodicBackup`.
    pub mod periodic_backup {
        /// `.ravendb-full-backup`.
        pub const FULL_BACKUP_EXTENSION: &str = ".ravendb-full-backup";
        /// `.ravendb-snapshot`.
        pub const SNAPSHOT_EXTENSION: &str = ".ravendb-snapshot";
        /// `.ravendb-encrypted-full-backup`.
        pub const ENCRYPTED_FULL_BACKUP_EXTENSION: &str = ".ravendb-encrypted-full-backup";
        /// `.ravendb-encrypted-snapshot`.
        pub const ENCRYPTED_SNAPSHOT_EXTENSION: &str = ".ravendb-encrypted-snapshot";
        /// `.ravendb-incremental-backup`.
        pub const INCREMENTAL_BACKUP_EXTENSION: &str = ".ravendb-incremental-backup";
        /// `.ravendb-encrypted-incremental-backup`.
        pub const ENCRYPTED_INCREMENTAL_BACKUP_EXTENSION: &str =
            ".ravendb-encrypted-incremental-backup";

        /// `Constants.Documents.PeriodicBackup.Folders`.
        pub mod folders {
            /// `Indexes`.
            pub const INDEXES: &str = "Indexes";
            /// `Documents`.
            pub const DOCUMENTS: &str = "Documents";
            /// `Configuration`.
            pub const CONFIGURATION: &str = "Configuration";
        }
    }

    /// `Constants.Documents.Blob` (internal in C#).
    pub(crate) mod blob {
        pub(crate) const DOCUMENT: &str = "@raven-data";
        pub(crate) const SIZE: &str = "@raven-blob-size";
    }
}

/// `Constants.Identities` (internal in C#).
pub(crate) mod identities {
    pub(crate) const DEFAULT_SEPARATOR: char = '/';
}

/// `Constants.Smuggler` (internal in C#).
pub(crate) mod smuggler {
    pub(crate) const IMPORT_OPTIONS: &str = "importOptions";
    pub(crate) const CSV_IMPORT_OPTIONS: &str = "csvImportOptions";
}

/// `Constants.Operations` (internal in C#).
pub(crate) mod operations {
    pub(crate) const INVALID_OPERATION_ID: i64 = -1;
}

/// `Constants.CompareExchange` (internal in C#).
pub(crate) mod compare_exchange {
    pub(crate) const RVN_ATOMIC_PREFIX: &str = "rvn-atomic/";
    pub(crate) const OBJECT_FIELD_NAME: &str = "Object";
}

/// `Constants.Monitoring` (internal in C#).
pub(crate) mod monitoring {
    pub(crate) mod snmp {
        pub(crate) const DATABASES_MAPPING_KEY: &str = "monitoring/snmp/databases/mapping";
        pub(crate) const SNMP_ROOT_OID: &str = "1.3.6.1.4.1.45751.1.1";
    }
}

/// `Constants.DatabaseRecord` (internal in C#).
pub(crate) mod database_record {
    pub(crate) mod supported_features {
        pub(crate) const THROW_REVISION_KEY_TOO_BIG_FIX: &str = "ThrowRevisionKeyTooBigFix";
        pub(crate) const HASHED_REVISION_PK: &str = "HashedRevisionPk";
        pub(crate) const PULL_REPLICATION_COMPOSITE_CHANGE_VECTORS: &str =
            "PullReplicationCompositeChangeVectors";
        pub(crate) const THROW_CONTROL_CHARACTERS_IN_IDENTIFIER: &str =
            "ThrowControlCharactersInIdentifier";
    }
}

/// `Constants.VectorSearch` (internal in C#): the RQL method names of vector search.
pub(crate) mod vector_search {
    use crate::documents::indexes::vector::VectorEmbeddingType;
    use crate::exceptions::{Error, Result};

    pub(crate) const AI_TASK_METHOD_NAME: &str = "ai.task";
    pub(crate) const EMBEDDING_FOR_DOCUMENT: &str = "embedding.forDoc";
    pub(crate) const EMBEDDING_FOR_RAW: &str = "embedding.Raw";
    pub(crate) const EMBEDDING_TEXT: &str = "embedding.text";
    pub(crate) const EMBEDDING_TEXT_INT8: &str = "embedding.text_i8";
    pub(crate) const EMBEDDING_TEXT_INT1: &str = "embedding.text_i1";
    pub(crate) const EMBEDDING_SINGLE: &str = "embedding.f32";
    pub(crate) const EMBEDDING_SINGLE_INT8: &str = "embedding.f32_i8";
    pub(crate) const EMBEDDING_SINGLE_INT1: &str = "embedding.f32_i1";
    pub(crate) const EMBEDDING_INT8: &str = "embedding.i8";
    pub(crate) const EMBEDDING_INT1: &str = "embedding.i1";

    /// Port of `ConfigurationToMethodName`: the RQL method that converts an embedding of
    /// type `source` to `destination` (empty when none is needed).
    pub(crate) fn configuration_to_method_name(
        source: &VectorEmbeddingType,
        destination: &VectorEmbeddingType,
    ) -> Result<&'static str> {
        use VectorEmbeddingType::{Binary, Int8, Single, Text};
        Ok(match (source, destination) {
            (Single, Single) => "",
            (Single, Int8) => EMBEDDING_SINGLE_INT8,
            (Single, Binary) => EMBEDDING_SINGLE_INT1,
            (Text, Single) => EMBEDDING_TEXT,
            (Text, Int8) => EMBEDDING_TEXT_INT8,
            (Text, Binary) => EMBEDDING_TEXT_INT1,
            (Int8, Int8) => EMBEDDING_INT8,
            (Binary, Binary) => EMBEDDING_INT1,
            _ => {
                return Err(Error::invalid_operation(format!(
                    "Invalid embedding configuration. SourceEmbedding: {source}, DestinationEmbedding: {destination}"
                )));
            }
        })
    }

    pub(crate) const DEFAULT_EMBEDDING_TYPE: VectorEmbeddingType = VectorEmbeddingType::Single;
    pub(crate) const DEFAULT_IS_EXACT: bool = false;
}

/// `Constants.CompanyInformation` (internal in C#).
pub(crate) mod company_information {
    pub(crate) const COMPANY_OID: &str = "1.3.6.1.4.1.45751";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_method_names_match_csharp() {
        // helpers.json "vector_method_names": Constants.VectorSearch.ConfigurationToMethodName
        // for every pair of embedding types.
        let helpers: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/indexes/helpers.json")).unwrap();
        for case in helpers["vector_method_names"].as_array().unwrap() {
            let source = case["source"].as_str().unwrap().into();
            let destination = case["destination"].as_str().unwrap().into();
            let expected = case["method_name"].as_str().unwrap();
            match vector_search::configuration_to_method_name(&source, &destination) {
                Ok(name) => assert_eq!(name, expected),
                Err(error) => assert_eq!(format!("error: {error}"), expected),
            }
        }
        assert_eq!(
            vector_search::DEFAULT_EMBEDDING_TYPE.as_str(),
            helpers["vector_default_embedding_type"]
        );
    }

    #[test]
    fn composed_values_match_csharp() {
        // C# builds these from CompanyInformation.CompanyOid and the "embedding." prefix.
        let company = company_information::COMPANY_OID;
        assert_eq!(
            certificates::SERVER_CERT_EXTENSION_OID,
            format!("{company}.2.1")
        );
        assert_eq!(
            certificates::SSO_USER_ID_EXTENSION_OID,
            format!("{company}.2.2")
        );
        assert_eq!(monitoring::snmp::SNMP_ROOT_OID, format!("{company}.1.1"));
        for (name, suffix) in [
            (vector_search::EMBEDDING_FOR_DOCUMENT, "forDoc"),
            (vector_search::EMBEDDING_FOR_RAW, "Raw"),
            (vector_search::EMBEDDING_TEXT, "text"),
            (vector_search::EMBEDDING_TEXT_INT8, "text_i8"),
            (vector_search::EMBEDDING_TEXT_INT1, "text_i1"),
            (vector_search::EMBEDDING_SINGLE, "f32"),
            (vector_search::EMBEDDING_SINGLE_INT8, "f32_i8"),
            (vector_search::EMBEDDING_SINGLE_INT1, "f32_i1"),
            (vector_search::EMBEDDING_INT8, "i8"),
            (vector_search::EMBEDDING_INT1, "i1"),
        ] {
            assert_eq!(name, format!("embedding.{suffix}"));
        }
        assert_eq!(
            headers::ATTACHMENT_REMOTE_PARAMETERS_IDENTIFIER,
            "Attachment-RemoteParameters-Identifier"
        );
        assert_eq!(
            documents::collections::AI_AGENT_CONVERSATION_COLLECTION,
            "@conversations"
        );
    }
}
