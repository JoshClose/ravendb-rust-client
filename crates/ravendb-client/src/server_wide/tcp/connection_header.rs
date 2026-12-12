//! Port of `Raven.Client/ServerWide/Tcp/TcpConnectionHeader.cs`: the header a client sends
//! when it opens a TCP connection, the protocol versions of each operation and the features
//! each version supports.
//!
//! `DetailedReplicationHubAccess` (pull replication) isn't modelled: only the server and
//! replication sinks send it, never this client.

use crate::documents::indexes::server_enum;
use crate::exceptions::{Error, Result};
use serde::{Deserialize, Serialize};

use super::LicensedFeatures;

server_enum! {
    /// Port of `TcpConnectionHeaderMessage.OperationTypes`: what a TCP connection is for.
    pub enum OperationTypes {
        /// `None`.
        None,
        /// `Drop`: asks the server to drop the connection.
        Drop,
        /// `Subscription`: a subscription worker.
        Subscription,
        /// `Replication`.
        Replication,
        /// `Cluster`.
        Cluster,
        /// `Heartbeats`.
        Heartbeats,
        /// `Ping`.
        Ping,
        /// `TestConnection`.
        TestConnection,
    }
}

server_enum! {
    /// Port of `TcpConnectionHeaderMessage.AuthorizationInfo.AuthorizeMethod`.
    pub enum AuthorizeMethod {
        /// `Server`.
        Server,
        /// `PullReplication`.
        PullReplication,
        /// `PushReplication`.
        PushReplication,
    }
}

/// Port of `TcpConnectionHeaderMessage.AuthorizationInfo`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AuthorizationInfo {
    /// Port of `AuthorizeAs`.
    pub authorize_as: AuthorizeMethod,
    /// Port of `AuthorizationFor`.
    #[serde(default)]
    pub authorization_for: Option<String>,
}

/// Port of `TcpConnectionHeaderMessage`: the header of a TCP connection, written as JSON
/// before anything else (C#'s `TcpNegotiation.SendTcpVersionInfoAsync` writes the fields
/// in this order).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TcpConnectionHeaderMessage {
    /// Port of `DatabaseName`.
    #[serde(default)]
    pub database_name: Option<String>,
    /// Port of `Operation`.
    pub operation: OperationTypes,
    /// Port of `SourceNodeTag`.
    #[serde(default)]
    pub source_node_tag: Option<String>,
    /// Port of `OperationVersion`.
    #[serde(default)]
    pub operation_version: i32,
    /// Port of `AuthorizeInfo`.
    #[serde(default)]
    pub authorize_info: Option<AuthorizationInfo>,
    /// Port of `ServerId`: the id of the server the client expects to reach.
    #[serde(default)]
    pub server_id: Option<String>,
    /// Port of `LicensedFeatures`: what the client may use.
    #[serde(default)]
    pub licensed_features: Option<LicensedFeatures>,
    /// Port of `Info`: a free-form description (the drop message sets it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info: Option<String>,
}

/// Port of `TcpConnectionHeaderMessage.PingBaseLine`.
pub const PING_BASE_LINE: i32 = -1;
/// Port of `TcpConnectionHeaderMessage.NoneBaseLine`.
pub const NONE_BASE_LINE: i32 = -1;
/// Port of `TcpConnectionHeaderMessage.DropBaseLine`.
pub const DROP_BASE_LINE: i32 = -2;
/// Port of `TcpConnectionHeaderMessage.ClusterBaseLine`.
pub const CLUSTER_BASE_LINE: i32 = 10;
/// Port of `TcpConnectionHeaderMessage.ClusterWithMultiTree`.
pub const CLUSTER_WITH_MULTI_TREE: i32 = 52_000;
/// Port of `TcpConnectionHeaderMessage.ClusterWithTcpCompression`.
pub const CLUSTER_WITH_TCP_COMPRESSION: i32 = 54_000;
/// Port of `TcpConnectionHeaderMessage.HeartbeatsBaseLine`.
pub const HEARTBEATS_BASE_LINE: i32 = 20;
/// Port of `TcpConnectionHeaderMessage.Heartbeats41200`.
pub const HEARTBEATS_41200: i32 = 41_200;
/// Port of `TcpConnectionHeaderMessage.Heartbeats42000`.
pub const HEARTBEATS_42000: i32 = 42_000;
/// Port of `TcpConnectionHeaderMessage.HeartbeatsWithTcpCompression`.
pub const HEARTBEATS_WITH_TCP_COMPRESSION: i32 = 54_000;
/// Port of `TcpConnectionHeaderMessage.ReplicationBaseLine`.
pub const REPLICATION_BASE_LINE: i32 = 31;
/// Port of `TcpConnectionHeaderMessage.ReplicationAttachmentMissing`.
pub const REPLICATION_ATTACHMENT_MISSING: i32 = 40_300;
/// Port of `TcpConnectionHeaderMessage.ReplicationAttachmentMissingVersion41`.
pub const REPLICATION_ATTACHMENT_MISSING_VERSION_41: i32 = 41_300;
/// Port of `TcpConnectionHeaderMessage.ReplicationWithPullOption`.
pub const REPLICATION_WITH_PULL_OPTION: i32 = 42_300;
/// Port of `TcpConnectionHeaderMessage.ReplicationWithTimeSeries`.
pub const REPLICATION_WITH_TIME_SERIES: i32 = 50_000;
/// Port of `TcpConnectionHeaderMessage.ReplicationWithDeduplicatedAttachments`.
pub const REPLICATION_WITH_DEDUPLICATED_ATTACHMENTS: i32 = 53_001;
/// Port of `TcpConnectionHeaderMessage.ReplicationWithRevisionTombstones`.
pub const REPLICATION_WITH_REVISION_TOMBSTONES: i32 = 60_000;
/// Port of `TcpConnectionHeaderMessage.ReplicationWithRemoteAttachments` (RavenDB 7.2).
pub const REPLICATION_WITH_REMOTE_ATTACHMENTS: i32 = 72_000;
/// Port of `TcpConnectionHeaderMessage.ReplicationWithTimeSeriesDocumentChangeVector`
/// (RavenDB 7.2).
pub const REPLICATION_WITH_TIME_SERIES_DOCUMENT_CHANGE_VECTOR: i32 = 72_001;
/// Port of `TcpConnectionHeaderMessage.TcpConnectionsWithCompression`.
pub const TCP_CONNECTIONS_WITH_COMPRESSION: i32 = 53_000;
/// Port of `TcpConnectionHeaderMessage.SubscriptionBaseLine`.
pub const SUBSCRIPTION_BASE_LINE: i32 = 40;
/// Port of `TcpConnectionHeaderMessage.SubscriptionIncludes`.
pub const SUBSCRIPTION_INCLUDES: i32 = 41_400;
/// Port of `TcpConnectionHeaderMessage.SubscriptionCounterIncludes`.
pub const SUBSCRIPTION_COUNTER_INCLUDES: i32 = 50_000;
/// Port of `TcpConnectionHeaderMessage.SubscriptionTimeSeriesIncludes`.
pub const SUBSCRIPTION_TIME_SERIES_INCLUDES: i32 = 51_000;
/// Port of `TcpConnectionHeaderMessage.TestConnectionBaseLine`.
pub const TEST_CONNECTION_BASE_LINE: i32 = 50;

/// Port of `TcpConnectionHeaderMessage.ClusterTcpVersion`.
pub const CLUSTER_TCP_VERSION: i32 = CLUSTER_WITH_TCP_COMPRESSION;
/// Port of `TcpConnectionHeaderMessage.HeartbeatsTcpVersion`.
pub const HEARTBEATS_TCP_VERSION: i32 = HEARTBEATS_WITH_TCP_COMPRESSION;
/// Port of `TcpConnectionHeaderMessage.ReplicationTcpVersion`.
pub const REPLICATION_TCP_VERSION: i32 = REPLICATION_WITH_TIME_SERIES_DOCUMENT_CHANGE_VECTOR;
/// Port of `TcpConnectionHeaderMessage.SubscriptionTcpVersion`: the version a subscription
/// worker offers first.
pub const SUBSCRIPTION_TCP_VERSION: i32 = TCP_CONNECTIONS_WITH_COMPRESSION;
/// Port of `TcpConnectionHeaderMessage.TestConnectionTcpVersion`.
pub const TEST_CONNECTION_TCP_VERSION: i32 = TEST_CONNECTION_BASE_LINE;

/// Port of `TcpConnectionHeaderMessage.SupportedFeatures`: what a protocol version of an
/// operation supports. Only the features of the negotiated operation are set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SupportedFeatures {
    /// Port of `ProtocolVersion`.
    pub protocol_version: i32,
    /// Port of `Ping`.
    pub ping: Option<BaseLineFeatures>,
    /// Port of `None`.
    pub none: Option<BaseLineFeatures>,
    /// Port of `Drop`.
    pub drop: Option<BaseLineFeatures>,
    /// Port of `Subscription`.
    pub subscription: Option<SubscriptionFeatures>,
    /// Port of `Cluster`.
    pub cluster: Option<ClusterFeatures>,
    /// Port of `Heartbeats`.
    pub heartbeats: Option<HeartbeatsFeatures>,
    /// Port of `TestConnection`.
    pub test_connection: Option<BaseLineFeatures>,
    /// Port of `Replication`.
    pub replication: Option<ReplicationFeatures>,
    /// Port of `DataCompression`: the connection is compressed with zstd in both directions.
    pub data_compression: bool,
}

impl SupportedFeatures {
    fn new(protocol_version: i32) -> Self {
        Self {
            protocol_version,
            ..Self::default()
        }
    }
}

/// Port of `PingFeatures`, `NoneFeatures`, `DropFeatures` and `TestConnectionFeatures`: the
/// base line only.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct BaseLineFeatures {
    /// Port of `BaseLine`.
    pub base_line: bool,
}

impl Default for BaseLineFeatures {
    fn default() -> Self {
        Self { base_line: true }
    }
}

/// Port of `SubscriptionFeatures`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SubscriptionFeatures {
    /// Port of `BaseLine`.
    pub base_line: bool,
    /// Port of `Includes`: document includes.
    pub includes: bool,
    /// Port of `CounterIncludes`.
    pub counter_includes: bool,
    /// Port of `TimeSeriesIncludes`.
    pub time_series_includes: bool,
}

impl Default for SubscriptionFeatures {
    fn default() -> Self {
        Self {
            base_line: true,
            includes: false,
            counter_includes: false,
            time_series_includes: false,
        }
    }
}

/// Port of `ClusterFeatures`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClusterFeatures {
    /// Port of `BaseLine`.
    pub base_line: bool,
    /// Port of `MultiTree`.
    pub multi_tree: bool,
}

impl Default for ClusterFeatures {
    fn default() -> Self {
        Self {
            base_line: true,
            multi_tree: false,
        }
    }
}

/// Port of `HeartbeatsFeatures`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct HeartbeatsFeatures {
    /// Port of `BaseLine`.
    pub base_line: bool,
    /// Port of `SendChangesOnly`.
    pub send_changes_only: bool,
    /// Port of `IncludeServerInfo`.
    pub include_server_info: bool,
}

impl Default for HeartbeatsFeatures {
    fn default() -> Self {
        Self {
            base_line: true,
            send_changes_only: false,
            include_server_info: false,
        }
    }
}

/// Port of `ReplicationFeatures`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
#[allow(clippy::struct_excessive_bools)]
pub struct ReplicationFeatures {
    /// Port of `BaseLine`.
    pub base_line: bool,
    /// Port of `MissingAttachments`.
    pub missing_attachments: bool,
    /// Port of `Counters`.
    pub counters: bool,
    /// Port of `CountersBatch`.
    pub counters_batch: bool,
    /// Port of `CaseInsensitiveCounters`.
    pub case_insensitive_counters: bool,
    /// Port of `ClusterTransaction`.
    pub cluster_transaction: bool,
    /// Port of `PullReplication`.
    pub pull_replication: bool,
    /// Port of `TimeSeries`.
    pub time_series: bool,
    /// Port of `IncrementalTimeSeries`.
    pub incremental_time_series: bool,
    /// Port of `DeduplicatedAttachments`.
    pub deduplicated_attachments: bool,
    /// Port of `RevisionTombstonesWithId`.
    pub revision_tombstones_with_id: bool,
    /// Port of `RemoteAttachments` (RavenDB 7.2).
    pub remote_attachments: bool,
    /// Port of `TimeSeriesWithDocumentChangeVector` (RavenDB 7.2).
    pub time_series_with_document_change_vector: bool,
}

impl Default for ReplicationFeatures {
    fn default() -> Self {
        Self {
            base_line: true,
            missing_attachments: false,
            counters: false,
            counters_batch: false,
            case_insensitive_counters: false,
            cluster_transaction: false,
            pull_replication: false,
            time_series: false,
            incremental_time_series: false,
            deduplicated_attachments: false,
            revision_tombstones_with_id: false,
            remote_attachments: false,
            time_series_with_document_change_vector: false,
        }
    }
}

/// Port of `TcpConnectionHeaderMessage.SupportedStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SupportedStatus {
    /// `OutOfRange`: older than every version this client knows.
    OutOfRange,
    /// `NotSupported`: not a version this client knows; the answer holds the next lower one.
    NotSupported,
    /// `Supported`.
    Supported,
}

/// Port of `TcpConnectionHeaderMessage.NegotiationResponse`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct NegotiationResponse {
    /// Port of `Version`: the version the server answered with.
    pub version: i32,
    /// Port of `LicensedFeatures`: what the server's license allows.
    pub licensed_features: Option<LicensedFeatures>,
}

impl NegotiationResponse {
    /// A response with the given version and licensed features.
    pub fn new(version: i32, licensed_features: Option<LicensedFeatures>) -> Self {
        Self {
            version,
            licensed_features,
        }
    }
}

/// Port of `OperationsToSupportedProtocolVersions`: the versions of each operation, newest
/// first.
pub fn supported_protocol_versions(operation: &OperationTypes) -> Option<&'static [i32]> {
    Some(match operation {
        OperationTypes::Ping => &[PING_BASE_LINE],
        OperationTypes::None => &[NONE_BASE_LINE],
        OperationTypes::Drop => &[DROP_BASE_LINE],
        OperationTypes::Subscription => &[
            TCP_CONNECTIONS_WITH_COMPRESSION,
            SUBSCRIPTION_TIME_SERIES_INCLUDES,
            SUBSCRIPTION_COUNTER_INCLUDES,
            SUBSCRIPTION_INCLUDES,
            SUBSCRIPTION_BASE_LINE,
        ],
        OperationTypes::Replication => &[
            REPLICATION_WITH_TIME_SERIES_DOCUMENT_CHANGE_VECTOR,
            REPLICATION_WITH_REMOTE_ATTACHMENTS,
            REPLICATION_WITH_REVISION_TOMBSTONES,
            REPLICATION_WITH_DEDUPLICATED_ATTACHMENTS,
            TCP_CONNECTIONS_WITH_COMPRESSION,
            REPLICATION_WITH_TIME_SERIES,
            REPLICATION_WITH_PULL_OPTION,
            REPLICATION_ATTACHMENT_MISSING_VERSION_41,
            REPLICATION_ATTACHMENT_MISSING,
            REPLICATION_BASE_LINE,
        ],
        OperationTypes::Cluster => &[
            CLUSTER_WITH_TCP_COMPRESSION,
            CLUSTER_WITH_MULTI_TREE,
            CLUSTER_BASE_LINE,
        ],
        OperationTypes::Heartbeats => &[
            HEARTBEATS_WITH_TCP_COMPRESSION,
            HEARTBEATS_42000,
            HEARTBEATS_41200,
            HEARTBEATS_BASE_LINE,
        ],
        OperationTypes::TestConnection => &[TEST_CONNECTION_BASE_LINE],
        OperationTypes::Unknown(_) => return None,
    })
}

/// Port of `OperationVersionSupported`: whether `version` of `operation` is supported, and
/// the version to try next (`current`, C#'s `out` parameter).
pub fn operation_version_supported(
    operation: &OperationTypes,
    version: i32,
) -> Result<(SupportedStatus, i32)> {
    let supported = supported_protocol_versions(operation).ok_or_else(|| {
        Error::invalid_argument(format!(
            "This is a bug. Probably you forgot to add '{operation}' operation to the 'OperationsToSupportedProtocolVersions' dictionary."
        ))
    })?;
    let mut current = -1;
    for &candidate in supported {
        current = candidate;
        if candidate == version {
            return Ok((SupportedStatus::Supported, current));
        }
        if candidate < version {
            return Ok((SupportedStatus::NotSupported, current));
        }
    }
    Ok((SupportedStatus::OutOfRange, current))
}

/// Port of `GetOperationTcpVersion`: the version at `index` in the list of `operation`
/// (`None` past its end).
pub fn operation_tcp_version(operation: &OperationTypes, index: usize) -> Option<i32> {
    match operation {
        OperationTypes::Ping | OperationTypes::None => Some(-1),
        OperationTypes::Drop => Some(-2),
        _ => supported_protocol_versions(operation)?.get(index).copied(),
    }
}

/// Port of `GetSupportedFeaturesFor` (with `SupportedFeaturesByProtocol`): what `protocol_version`
/// of `operation` supports.
pub fn supported_features_for(
    operation: &OperationTypes,
    protocol_version: i32,
) -> Result<SupportedFeatures> {
    let not_found = || {
        Error::invalid_argument(format!(
            "{operation} in protocol {protocol_version} was not found in the features set."
        ))
    };
    let features = match operation {
        OperationTypes::Ping if protocol_version == PING_BASE_LINE => SupportedFeatures {
            ping: Some(BaseLineFeatures::default()),
            ..SupportedFeatures::new(PING_BASE_LINE)
        },
        OperationTypes::None if protocol_version == NONE_BASE_LINE => SupportedFeatures {
            none: Some(BaseLineFeatures::default()),
            ..SupportedFeatures::new(NONE_BASE_LINE)
        },
        OperationTypes::Drop if protocol_version == DROP_BASE_LINE => SupportedFeatures {
            drop: Some(BaseLineFeatures::default()),
            ..SupportedFeatures::new(DROP_BASE_LINE)
        },
        OperationTypes::TestConnection if protocol_version == TEST_CONNECTION_BASE_LINE => {
            SupportedFeatures {
                test_connection: Some(BaseLineFeatures::default()),
                ..SupportedFeatures::new(TEST_CONNECTION_BASE_LINE)
            }
        }
        OperationTypes::Subscription => {
            subscription_features(protocol_version).ok_or_else(not_found)?
        }
        OperationTypes::Replication => {
            replication_features(protocol_version).ok_or_else(not_found)?
        }
        OperationTypes::Cluster => {
            let cluster = match protocol_version {
                CLUSTER_WITH_TCP_COMPRESSION | CLUSTER_WITH_MULTI_TREE => ClusterFeatures {
                    multi_tree: true,
                    ..ClusterFeatures::default()
                },
                CLUSTER_BASE_LINE => ClusterFeatures::default(),
                _ => return Err(not_found()),
            };
            SupportedFeatures {
                cluster: Some(cluster),
                data_compression: protocol_version == CLUSTER_WITH_TCP_COMPRESSION,
                ..SupportedFeatures::new(protocol_version)
            }
        }
        OperationTypes::Heartbeats => {
            let heartbeats = match protocol_version {
                HEARTBEATS_WITH_TCP_COMPRESSION | HEARTBEATS_42000 => HeartbeatsFeatures {
                    include_server_info: true,
                    send_changes_only: true,
                    ..HeartbeatsFeatures::default()
                },
                HEARTBEATS_41200 => HeartbeatsFeatures {
                    send_changes_only: true,
                    ..HeartbeatsFeatures::default()
                },
                HEARTBEATS_BASE_LINE => HeartbeatsFeatures::default(),
                _ => return Err(not_found()),
            };
            SupportedFeatures {
                heartbeats: Some(heartbeats),
                data_compression: protocol_version == HEARTBEATS_WITH_TCP_COMPRESSION,
                ..SupportedFeatures::new(protocol_version)
            }
        }
        _ => return Err(not_found()),
    };
    Ok(features)
}

fn subscription_features(protocol_version: i32) -> Option<SupportedFeatures> {
    let all = SubscriptionFeatures {
        time_series_includes: true,
        counter_includes: true,
        includes: true,
        ..SubscriptionFeatures::default()
    };
    Some(match protocol_version {
        TCP_CONNECTIONS_WITH_COMPRESSION => SupportedFeatures {
            data_compression: true,
            subscription: Some(all),
            ..SupportedFeatures::new(TCP_CONNECTIONS_WITH_COMPRESSION)
        },
        // C# registers this entry with `new SupportedFeatures(SubscriptionCounterIncludes)`, so
        // its protocol version reads 50000, not 51000.
        SUBSCRIPTION_TIME_SERIES_INCLUDES => SupportedFeatures {
            subscription: Some(all),
            ..SupportedFeatures::new(SUBSCRIPTION_COUNTER_INCLUDES)
        },
        SUBSCRIPTION_COUNTER_INCLUDES => SupportedFeatures {
            subscription: Some(SubscriptionFeatures {
                counter_includes: true,
                includes: true,
                ..SubscriptionFeatures::default()
            }),
            ..SupportedFeatures::new(SUBSCRIPTION_COUNTER_INCLUDES)
        },
        SUBSCRIPTION_INCLUDES => SupportedFeatures {
            subscription: Some(SubscriptionFeatures {
                includes: true,
                ..SubscriptionFeatures::default()
            }),
            ..SupportedFeatures::new(SUBSCRIPTION_INCLUDES)
        },
        SUBSCRIPTION_BASE_LINE => SupportedFeatures {
            subscription: Some(SubscriptionFeatures::default()),
            ..SupportedFeatures::new(SUBSCRIPTION_BASE_LINE)
        },
        _ => return None,
    })
}

fn replication_features(protocol_version: i32) -> Option<SupportedFeatures> {
    let base = ReplicationFeatures::default();
    let (replication, data_compression) = match protocol_version {
        REPLICATION_WITH_TIME_SERIES_DOCUMENT_CHANGE_VECTOR => (
            ReplicationFeatures {
                time_series_with_document_change_vector: true,
                remote_attachments: true,
                revision_tombstones_with_id: true,
                deduplicated_attachments: true,
                missing_attachments: true,
                counters_batch: true,
                pull_replication: true,
                time_series: true,
                case_insensitive_counters: true,
                cluster_transaction: true,
                incremental_time_series: true,
                ..base
            },
            true,
        ),
        REPLICATION_WITH_REMOTE_ATTACHMENTS => (
            ReplicationFeatures {
                remote_attachments: true,
                revision_tombstones_with_id: true,
                deduplicated_attachments: true,
                missing_attachments: true,
                counters_batch: true,
                pull_replication: true,
                time_series: true,
                case_insensitive_counters: true,
                cluster_transaction: true,
                incremental_time_series: true,
                ..base
            },
            true,
        ),
        REPLICATION_WITH_REVISION_TOMBSTONES => (
            ReplicationFeatures {
                revision_tombstones_with_id: true,
                deduplicated_attachments: true,
                missing_attachments: true,
                counters_batch: true,
                pull_replication: true,
                time_series: true,
                case_insensitive_counters: true,
                cluster_transaction: true,
                incremental_time_series: true,
                ..base
            },
            true,
        ),
        REPLICATION_WITH_DEDUPLICATED_ATTACHMENTS => (
            ReplicationFeatures {
                deduplicated_attachments: true,
                missing_attachments: true,
                counters_batch: true,
                pull_replication: true,
                time_series: true,
                case_insensitive_counters: true,
                cluster_transaction: true,
                incremental_time_series: true,
                ..base
            },
            true,
        ),
        TCP_CONNECTIONS_WITH_COMPRESSION => (
            ReplicationFeatures {
                missing_attachments: true,
                counters_batch: true,
                pull_replication: true,
                time_series: true,
                case_insensitive_counters: true,
                cluster_transaction: true,
                incremental_time_series: true,
                ..base
            },
            true,
        ),
        REPLICATION_WITH_TIME_SERIES => (
            ReplicationFeatures {
                time_series: true,
                counters_batch: true,
                cluster_transaction: true,
                missing_attachments: true,
                pull_replication: true,
                case_insensitive_counters: true,
                ..base
            },
            false,
        ),
        REPLICATION_WITH_PULL_OPTION => (
            ReplicationFeatures {
                counters_batch: true,
                cluster_transaction: true,
                missing_attachments: true,
                pull_replication: true,
                ..base
            },
            false,
        ),
        REPLICATION_ATTACHMENT_MISSING_VERSION_41 => (
            ReplicationFeatures {
                counters: true,
                cluster_transaction: true,
                missing_attachments: true,
                time_series: false,
                ..base
            },
            false,
        ),
        REPLICATION_ATTACHMENT_MISSING => (
            ReplicationFeatures {
                missing_attachments: true,
                ..base
            },
            false,
        ),
        REPLICATION_BASE_LINE => (base, false),
        _ => return None,
    };
    Some(SupportedFeatures {
        replication: Some(replication),
        data_compression,
        ..SupportedFeatures::new(protocol_version)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [OperationTypes; 8] = [
        OperationTypes::Cluster,
        OperationTypes::Drop,
        OperationTypes::Heartbeats,
        OperationTypes::None,
        OperationTypes::Ping,
        OperationTypes::Replication,
        OperationTypes::Subscription,
        OperationTypes::TestConnection,
    ];

    /// The checks of C#'s static constructor: every listed version has features, and the first
    /// version is the operation's current one.
    #[test]
    fn every_version_has_features_and_the_first_is_current() {
        for operation in &ALL {
            let versions = supported_protocol_versions(operation).unwrap();
            for &version in versions {
                supported_features_for(operation, version).unwrap();
            }
            let expected = match operation {
                OperationTypes::None => NONE_BASE_LINE,
                OperationTypes::Drop => DROP_BASE_LINE,
                OperationTypes::Subscription => SUBSCRIPTION_TCP_VERSION,
                OperationTypes::Replication => REPLICATION_TCP_VERSION,
                OperationTypes::Cluster => CLUSTER_TCP_VERSION,
                OperationTypes::Heartbeats => HEARTBEATS_TCP_VERSION,
                OperationTypes::Ping => PING_BASE_LINE,
                OperationTypes::TestConnection => TEST_CONNECTION_TCP_VERSION,
                OperationTypes::Unknown(_) => unreachable!(),
            };
            assert_eq!(versions[0], expected, "{operation}");
            assert_eq!(operation_tcp_version(operation, 0), Some(expected));
        }
    }

    #[test]
    fn version_support_walks_down_the_list() {
        let subscription = OperationTypes::Subscription;
        assert_eq!(
            operation_version_supported(&subscription, 53_000).unwrap(),
            (SupportedStatus::Supported, 53_000)
        );
        // A newer server version: try our newest.
        assert_eq!(
            operation_version_supported(&subscription, 60_000).unwrap(),
            (SupportedStatus::NotSupported, 53_000)
        );
        // Between two of ours: the next lower one.
        assert_eq!(
            operation_version_supported(&subscription, 45_000).unwrap(),
            (SupportedStatus::NotSupported, 41_400)
        );
        assert_eq!(
            operation_version_supported(&subscription, 1).unwrap(),
            (SupportedStatus::OutOfRange, 40)
        );
        assert!(operation_version_supported(&OperationTypes::Unknown("X".into()), 1).is_err());
    }

    #[test]
    fn subscription_features_follow_csharp() {
        let current = supported_features_for(&OperationTypes::Subscription, 53_000).unwrap();
        assert!(current.data_compression);
        let features = current.subscription.unwrap();
        assert!(features.includes && features.counter_includes && features.time_series_includes);

        let time_series = supported_features_for(&OperationTypes::Subscription, 51_000).unwrap();
        assert_eq!(time_series.protocol_version, 50_000);
        assert!(!time_series.data_compression);

        let base = supported_features_for(&OperationTypes::Subscription, 40).unwrap();
        assert!(!base.subscription.unwrap().includes);
        assert!(supported_features_for(&OperationTypes::Subscription, 41).is_err());
        assert_eq!(
            operation_tcp_version(&OperationTypes::Subscription, 5),
            None
        );
    }

    #[test]
    fn replication_features_follow_csharp_7_2() {
        let replication = OperationTypes::Replication;
        assert_eq!(REPLICATION_TCP_VERSION, 72_001);
        let current = supported_features_for(&replication, 72_001).unwrap();
        assert!(current.data_compression);
        let features = current.replication.unwrap();
        assert!(features.time_series_with_document_change_vector && features.remote_attachments);
        assert!(features.revision_tombstones_with_id);

        let remote = supported_features_for(&replication, 72_000)
            .unwrap()
            .replication
            .unwrap();
        assert!(remote.remote_attachments && !remote.time_series_with_document_change_vector);
        let older = supported_features_for(&replication, 60_000)
            .unwrap()
            .replication
            .unwrap();
        assert!(!older.remote_attachments);
        assert_eq!(
            operation_version_supported(&replication, 71_000).unwrap(),
            (SupportedStatus::NotSupported, 60_000)
        );
    }

    #[test]
    fn headers_are_written_in_the_csharp_order() {
        let header = TcpConnectionHeaderMessage {
            database_name: Some("db".into()),
            operation: OperationTypes::Subscription,
            source_node_tag: None,
            operation_version: 53_000,
            authorize_info: None,
            server_id: Some("abc".into()),
            licensed_features: Some(LicensedFeatures {
                data_compression: true,
            }),
            info: None,
        };
        assert_eq!(
            serde_json::to_string(&header).unwrap(),
            r#"{"DatabaseName":"db","Operation":"Subscription","SourceNodeTag":null,"OperationVersion":53000,"AuthorizeInfo":null,"ServerId":"abc","LicensedFeatures":{"DataCompression":true}}"#
        );
    }
}
