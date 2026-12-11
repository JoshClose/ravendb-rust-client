//! Port of `Raven.Client.Exceptions.Commercial`: what [`Error::LicenseLimit`] reports.
//!
//! The exceptions of this namespace (`LicenseActivationException`, `LicenseLimitException`,
//! `PortInUseException`) are variants of [`Error`].

#[cfg(doc)]
use super::Error;
use std::fmt;

macro_rules! limit_types {
    ($($(#[$doc:meta])* $variant:ident = $description:literal,)*) => {
        /// Port of `Raven.Client/Exceptions/Commercial/LimitType.cs`: the license limit a
        /// request hit.
        ///
        /// A name this version doesn't know becomes [`LimitType::Unknown`], so a newer server
        /// can't break error handling. (C# leaves such a value at `InvalidLicense`.)
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
        #[non_exhaustive]
        pub enum LimitType {
            $(
                $(#[$doc])*
                #[doc = concat!("`", stringify!($variant), "` (\"", $description, "\").")]
                $variant,
            )*
            /// A limit this version doesn't know, as the server named it.
            Unknown(String),
        }

        impl LimitType {
            /// The known limits in C#'s declaration order (their numeric values).
            const ALL: &'static [LimitType] = &[$(LimitType::$variant,)*];

            /// The name C# gives the limit (`ClusterSize`), which is what the server sends.
            pub fn name(&self) -> &str {
                match self {
                    $(LimitType::$variant => stringify!($variant),)*
                    LimitType::Unknown(name) => name,
                }
            }

            /// The text of the limit's `[Description]` attribute in C# (`Cluster Size`), or the
            /// name for [`LimitType::Unknown`].
            pub fn description(&self) -> &str {
                match self {
                    $(LimitType::$variant => $description,)*
                    LimitType::Unknown(name) => name,
                }
            }
        }
    };
}

limit_types! {
    #[default]
    InvalidLicense = "Invalid License",
    ForbiddenHost = "Forbidden Host",
    DynamicNodeDistribution = "Dynamic Nodes Distribution",
    ClusterSize = "Cluster Size",
    SnapshotBackup = "Snapshot Backup",
    CloudBackup = "Cloud Backup",
    Encryption = "Encryption",
    DocumentsCompression = "Documents Compression",
    RollingIndexes = "Rolling Indexes",
    ExternalReplication = "External Replication",
    RavenEtl = "Raven ETL",
    SqlEtl = "SQL ETL",
    OlapEtl = "OLAP ETL",
    ElasticSearchEtl = "ElasticSearch ETL",
    QueueEtl = "Queue ETL",
    SnowflakeEtl = "Snowflake ETL",
    EmbeddingsGeneration = "Embeddings Generation",
    GenAi = "Gen AI",
    AiAgent = "AI Agent",
    AiAssistant = "AI Assistant",
    Quill = "Quill",
    Cores = "Cores Limit",
    Snmp = "SNMP",
    PostgreSqlIntegration = "PostgreSql Integration",
    PowerBI = "Power BI",
    DelayedExternalReplication = "Delayed External Replication",
    HighlyAvailableTasks = "Highly Available Tasks",
    PullReplicationAsHub = "Pull Replication As Hub",
    PullReplicationAsSink = "Pull Replication As Sink",
    TimeSeriesRollupsAndRetention = "Time Series Rollups and Retention",
    EncryptedBackup = "Encrypted Backup",
    AdditionalAssembliesFromNuGet = "Additional Assemblies from NuGet",
    MonitoringEndpoints = "Monitoring Endpoints",
    ReadOnlyCertificates = "Read-only Certificates",
    ConcurrentSubscriptions = "Concurrent Subscriptions",
    TcpDataCompression = "TCP Data Compression",
    ServerWideBackups = "Server Wide Backups",
    ServerWideExternalReplications = "Server Wide External Replications",
    ServerWideCustomSorters = "Server Wide Custom Sorters",
    ServerWideAnalyzers = "Server Wide Analyzers",
    ServerWideConnectionStrings = "Server Wide Connection Strings",
    IndexCleanup = "Index Cleanup",
    PeriodicBackup = "Periodic Backup",
    ClientConfiguration = "Client Configuration",
    StudioConfiguration = "Studio Configuration",
    QueueSink = "Queue Sink",
    CdcSink = "CDC Sink",
    DataArchival = "Data Archival",
    Sharding = "Sharding",
    Subscriptions = "Subscriptions",
    RevisionsConfiguration = "Revisions Configuration",
    Expiration = "Expiration",
    Refresh = "Refresh",
    Indexes = "Indexes",
    CustomSorters = "Custom Sorters",
    CustomAnalyzers = "Custom Analyzers",
    RemoteAttachments = "Remote Attachments",
    SchemaValidation = "Schema Validation",
    Sso = "SSO",
}

impl LimitType {
    /// Port of the `Enum.TryParse(limitType, out LimitType type)` in
    /// `ExceptionDispatcher.FillException`: a case-sensitive name or a numeric value, with
    /// surrounding white space allowed. Anything else becomes [`LimitType::Unknown`].
    pub fn parse(value: &str) -> LimitType {
        let trimmed = value.trim();
        if let Some(known) = Self::ALL.iter().find(|t| t.name() == trimmed) {
            return known.clone();
        }
        if let Ok(number) = trimmed.parse::<usize>()
            && let Some(known) = Self::ALL.get(number)
        {
            return known.clone();
        }
        LimitType::Unknown(value.to_owned())
    }
}

impl fmt::Display for LimitType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_and_numbers_like_enum_try_parse() {
        assert_eq!(LimitType::parse("ClusterSize"), LimitType::ClusterSize);
        assert_eq!(LimitType::parse(" Sharding "), LimitType::Sharding);
        assert_eq!(LimitType::parse("4"), LimitType::SnapshotBackup);
        assert_eq!(LimitType::parse("0"), LimitType::InvalidLicense);
        // RavenDB 7.2 inserted limits in the middle, which moved the numbers.
        assert_eq!(LimitType::parse("15"), LimitType::SnowflakeEtl);
        assert_eq!(LimitType::parse("21"), LimitType::Cores);
        assert_eq!(LimitType::parse("55"), LimitType::CustomAnalyzers);
        assert_eq!(LimitType::parse("58"), LimitType::Sso);
        assert_eq!(LimitType::parse("59"), LimitType::Unknown("59".to_owned()));
        assert_eq!(
            LimitType::parse("clustersize"),
            LimitType::Unknown("clustersize".to_owned())
        );
        assert_eq!(LimitType::default(), LimitType::InvalidLicense);
    }

    #[test]
    fn names_and_descriptions() {
        assert_eq!(LimitType::PowerBI.name(), "PowerBI");
        assert_eq!(LimitType::PowerBI.description(), "Power BI");
        assert_eq!(LimitType::Cores.description(), "Cores Limit");
        assert_eq!(LimitType::Unknown("X".into()).to_string(), "X");
        assert_eq!(LimitType::Sso.description(), "SSO");
        assert_eq!(LimitType::GenAi.name(), "GenAi");
        assert_eq!(LimitType::ALL.len(), 59);
    }
}
