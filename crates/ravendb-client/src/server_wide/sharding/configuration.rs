//! Port of `Raven.Client/ServerWide/Sharding/ShardingConfiguration.cs`,
//! `OrchestratorConfiguration.cs`, `ShardBucketRange.cs`, `ShardBucketMigration.cs`,
//! `MigrationStatus.cs` and `PrefixedShardingSetting.cs`, plus `OrchestratorTopology` from
//! `DatabaseTopology.cs`.

use super::shard_helper;
use crate::server_wide::DatabaseTopology;
use crate::server_wide::support::base64_encode;
use crate::util::macros::server_enum;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;
use std::ops::{Deref, DerefMut};

/// The sharding part of a [`DatabaseRecord`](crate::server_wide::DatabaseRecord) (C#'s
/// `ShardingConfiguration`): the shards and their nodes, the orchestrators, and how buckets
/// map to shards.
///
/// Shards and migrations are keyed by shard number and bucket and written in ascending order
/// (C# writes its dictionaries in insertion order, which is the same order when shards are
/// added in order).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ShardingConfiguration {
    /// Port of `Orchestrator`: the nodes that receive client requests and route them to shards.
    #[serde(default)]
    pub orchestrator: Option<OrchestratorConfiguration>,
    /// Port of `Shards`: the database group of each shard.
    #[serde(
        default,
        deserialize_with = "crate::server_wide::support::int_keys::deserialize"
    )]
    pub shards: Option<BTreeMap<i32, DatabaseTopology>>,
    /// Port of `BucketRanges`: the first bucket of each range and the shard that owns it,
    /// assigned by the server.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub bucket_ranges: Vec<ShardBucketRange>,
    /// Port of `Prefixed`: document id prefixes pinned to shards.
    #[serde(default)]
    pub prefixed: Option<Vec<PrefixedShardingSetting>>,
    /// Port of `BucketMigrations`: resharding in progress, by bucket.
    #[serde(
        default,
        deserialize_with = "crate::server_wide::support::int_keys::deserialize"
    )]
    pub bucket_migrations: Option<BTreeMap<i32, ShardBucketMigration>>,
    /// Port of `MigrationCutOffIndex`: change vectors with a `MOVE` element below this index
    /// are permanent.
    #[serde(default)]
    pub migration_cut_off_index: i64,
    /// Port of `DatabaseId`: the database id the `MOVE` change-vector element uses.
    #[serde(default)]
    pub database_id: Option<String>,
}

impl ShardingConfiguration {
    /// A configuration with no shards yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `ClientShardHelper.GetBucketFor`: the bucket of a document id (prefixed
    /// settings move ids that start with their prefix into the prefix's bucket range).
    pub fn bucket_for(&self, id: &str) -> i32 {
        shard_helper::bucket_for(self, id)
    }

    /// Port of `ClientShardHelper.GetShardNumberFor`: the shard that owns a document id, from
    /// the bucket ranges the server assigned. `None` when the configuration has no bucket
    /// ranges (a record built locally, before the server created the database).
    pub fn shard_number_for(&self, id: &str) -> Option<i32> {
        let bucket = self.bucket_for(id);
        shard_helper::find_bucket_shard(&self.bucket_ranges, bucket)
    }

    /// Port of the internal `DoesShardHaveBuckets`.
    pub fn does_shard_have_buckets(&self, shard_number: i32) -> bool {
        self.bucket_ranges
            .iter()
            .any(|range| range.shard_number == shard_number)
    }

    /// Port of the internal `DoesShardHavePrefixes`.
    pub fn does_shard_have_prefixes(&self, shard_number: i32) -> bool {
        self.prefixed.iter().flatten().any(|setting| {
            setting
                .shards
                .as_ref()
                .is_some_and(|shards| shards.contains(&shard_number))
        })
    }

    /// Port of the internal `HasActiveMigrations`.
    pub fn has_active_migrations(&self) -> bool {
        self.bucket_migrations
            .iter()
            .flat_map(BTreeMap::values)
            .any(ShardBucketMigration::is_active)
    }
}

/// Port of `OrchestratorConfiguration`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OrchestratorConfiguration {
    /// Port of `Topology`: the orchestrator nodes.
    #[serde(default)]
    pub topology: Option<OrchestratorTopology>,
}

impl OrchestratorConfiguration {
    /// A configuration with the given orchestrator topology.
    pub fn new(topology: OrchestratorTopology) -> Self {
        Self {
            topology: Some(topology),
        }
    }
}

/// The nodes that orchestrate a sharded database (C#'s `OrchestratorTopology`, a
/// [`DatabaseTopology`] subclass with no fields of its own). Derefs to the topology.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
#[non_exhaustive]
pub struct OrchestratorTopology {
    /// The topology.
    pub topology: DatabaseTopology,
}

impl OrchestratorTopology {
    /// An empty orchestrator topology.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `Update`: copies the nodes and settings of `topology` (not its ids).
    pub fn update(&mut self, topology: &DatabaseTopology) {
        let ids = (
            self.topology.database_topology_id_base64.take(),
            self.topology.cluster_transaction_id_base64.take(),
        );
        self.topology = topology.clone();
        (
            self.topology.database_topology_id_base64,
            self.topology.cluster_transaction_id_base64,
        ) = ids;
    }
}

impl From<DatabaseTopology> for OrchestratorTopology {
    fn from(topology: DatabaseTopology) -> Self {
        Self { topology }
    }
}

impl Deref for OrchestratorTopology {
    type Target = DatabaseTopology;

    fn deref(&self) -> &DatabaseTopology {
        &self.topology
    }
}

impl DerefMut for OrchestratorTopology {
    fn deref_mut(&mut self) -> &mut DatabaseTopology {
        &mut self.topology
    }
}

/// Port of `ShardBucketRange`: buckets from `bucket_range_start` up to the next range's start
/// belong to `shard_number`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ShardBucketRange {
    /// Port of `BucketRangeStart`.
    #[serde(default)]
    pub bucket_range_start: i32,
    /// Port of `ShardNumber`.
    #[serde(default)]
    pub shard_number: i32,
}

impl ShardBucketRange {
    /// A range starting at `bucket_range_start`, owned by `shard_number`.
    pub fn new(bucket_range_start: i32, shard_number: i32) -> Self {
        Self {
            bucket_range_start,
            shard_number,
        }
    }
}

server_enum! {
    /// Port of `MigrationStatus`: the stage of a bucket migration.
    pub enum MigrationStatus {
        /// `Pending`.
        Pending,
        /// `Moving`: the source shard is sending the bucket.
        Moving,
        /// `Moved`: the source sent everything; the destination's members confirm it. Writes
        /// still go to the source.
        Moved,
        /// `OwnershipTransferred`: every member confirmed; traffic goes to the destination and
        /// the source cleans up.
        OwnershipTransferred,
    }
}

/// Port of `ShardBucketMigration`: a bucket moving between shards.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ShardBucketMigration {
    /// Port of `Status`.
    #[serde(default)]
    pub status: MigrationStatus,
    /// Port of `Bucket`.
    #[serde(default)]
    pub bucket: i32,
    /// Port of `SourceShard`.
    #[serde(default)]
    pub source_shard: i32,
    /// Port of `DestinationShard`.
    #[serde(default)]
    pub destination_shard: i32,
    /// Port of `MigrationIndex`.
    #[serde(default)]
    pub migration_index: i64,
    /// Port of `ConfirmationIndex`.
    #[serde(default)]
    pub confirmation_index: Option<i64>,
    /// Port of `LastSourceChangeVector`.
    #[serde(default)]
    pub last_source_change_vector: Option<String>,
    /// Port of `ConfirmedDestinations`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub confirmed_destinations: Vec<String>,
    /// Port of `ConfirmedSourceCleanup`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub confirmed_source_cleanup: Vec<String>,
    /// Port of `MentorNode`.
    #[serde(default)]
    pub mentor_node: Option<String>,
}

impl ShardBucketMigration {
    /// Port of `IsActive`: the bucket is moving or moved (not yet transferred).
    pub fn is_active(&self) -> bool {
        matches!(
            self.status,
            MigrationStatus::Moved | MigrationStatus::Moving
        )
    }

    /// Port of `GetTaskName` (and `GetDefaultTaskName`).
    pub fn task_name(&self) -> String {
        format!(
            "Bucket '{}' migration from '{}' to '{}' @ {}",
            self.bucket, self.source_shard, self.destination_shard, self.migration_index
        )
    }

    /// Port of `GetMentorNode`.
    pub fn mentor_node(&self) -> Option<&str> {
        self.mentor_node.as_deref()
    }
}

/// C# serializes the get-only `IsActive` property too.
impl Serialize for ShardBucketMigration {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("ShardBucketMigration", 11)?;
        s.serialize_field("Status", &self.status)?;
        s.serialize_field("Bucket", &self.bucket)?;
        s.serialize_field("SourceShard", &self.source_shard)?;
        s.serialize_field("DestinationShard", &self.destination_shard)?;
        s.serialize_field("MigrationIndex", &self.migration_index)?;
        s.serialize_field("ConfirmationIndex", &self.confirmation_index)?;
        s.serialize_field("LastSourceChangeVector", &self.last_source_change_vector)?;
        s.serialize_field("ConfirmedDestinations", &self.confirmed_destinations)?;
        s.serialize_field("ConfirmedSourceCleanup", &self.confirmed_source_cleanup)?;
        s.serialize_field("MentorNode", &self.mentor_node)?;
        s.serialize_field("IsActive", &self.is_active())?;
        s.end()
    }
}

/// Port of `ToString`.
impl fmt::Display for ShardBucketMigration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Bucket '{}' is migrating from '{}' to '{}'. current status: '{}'.",
            self.bucket, self.source_shard, self.destination_shard, self.status
        )?;
        if matches!(
            self.status,
            MigrationStatus::Moved | MigrationStatus::OwnershipTransferred
        ) {
            // C#'s StringBuilder.AppendLine writes Environment.NewLine.
            let newline = if cfg!(windows) { "\r\n" } else { "\n" };
            write!(
                f,
                "Migrations index '{}', Last change vector from source '{}',{newline}",
                self.migration_index,
                self.last_source_change_vector
                    .as_deref()
                    .unwrap_or_default()
            )?;
            write!(
                f,
                "Propagated to {} and confirmed at {}, Cleaned up at {}{newline}",
                self.confirmed_destinations.join(", "),
                self.confirmation_index
                    .map(|i| i.to_string())
                    .unwrap_or_default(),
                self.confirmed_source_cleanup.join(", ")
            )?;
        }
        Ok(())
    }
}

/// Port of `PrefixedShardingSetting`: document ids that start with `prefix` go to the given
/// shards (prefixed sharding).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PrefixedShardingSetting {
    /// Port of `Prefix`: the id prefix, such as `users/`. RavenDB requires it to end with `/`
    /// or `-`.
    #[serde(default)]
    pub prefix: String,
    /// Port of `Shards`: the shards the prefix's documents are spread over.
    #[serde(default)]
    pub shards: Option<Vec<i32>>,
    /// Port of the internal `BucketRangeStart`, assigned by the server.
    #[serde(default)]
    pub(crate) bucket_range_start: i32,
}

impl PrefixedShardingSetting {
    /// Port of `PrefixedShardingSetting(prefix)`, with the shards to use.
    pub fn new<I>(prefix: impl Into<String>, shards: I) -> Self
    where
        I: IntoIterator<Item = i32>,
    {
        Self {
            prefix: prefix.into(),
            shards: Some(shards.into_iter().collect()),
            bucket_range_start: 0,
        }
    }

    /// A setting with only a prefix (as the delete operation sends).
    pub fn with_prefix(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
            shards: None,
            bucket_range_start: 0,
        }
    }

    /// Port of the internal `BucketRangeStart`: the first bucket of the prefix's range, set by
    /// the server.
    pub fn bucket_range_start(&self) -> i32 {
        self.bucket_range_start
    }

    /// Port of the internal `PrefixBytesLowerCase`: the UTF-8 bytes of the lowercase prefix.
    pub(crate) fn prefix_bytes_lower_case(&self) -> Vec<u8> {
        self.prefix.to_lowercase().into_bytes()
    }
}

/// C# serializes the internal `PrefixBytesLowerCase` (as base64) and `BucketRangeStart`.
impl Serialize for PrefixedShardingSetting {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("PrefixedShardingSetting", 4)?;
        s.serialize_field("Prefix", &self.prefix)?;
        s.serialize_field(
            "PrefixBytesLowerCase",
            &base64_encode(&self.prefix_bytes_lower_case()),
        )?;
        s.serialize_field("Shards", &self.shards)?;
        s.serialize_field("BucketRangeStart", &self.bucket_range_start)?;
        s.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_prefixed_settings_like_csharp() {
        assert_eq!(
            serde_json::to_string(&PrefixedShardingSetting::new("Users/", [0, 2])).unwrap(),
            r#"{"Prefix":"Users/","PrefixBytesLowerCase":"dXNlcnMv","Shards":[0,2],"BucketRangeStart":0}"#
        );
        let read: PrefixedShardingSetting = serde_json::from_str(
            r#"{"Prefix":"users/","PrefixBytesLowerCase":"dXNlcnMv","Shards":[1],"BucketRangeStart":1048576}"#,
        )
        .unwrap();
        assert_eq!(read.bucket_range_start(), 1_048_576);
        assert_eq!(read.shards, Some(vec![1]));
    }

    #[test]
    fn migrations() {
        let mut migration = ShardBucketMigration {
            bucket: 5,
            source_shard: 0,
            destination_shard: 1,
            migration_index: 9,
            status: MigrationStatus::Moving,
            ..Default::default()
        };
        assert!(migration.is_active());
        assert_eq!(
            migration.to_string(),
            "Bucket '5' is migrating from '0' to '1'. current status: 'Moving'."
        );
        assert_eq!(
            migration.task_name(),
            "Bucket '5' migration from '0' to '1' @ 9"
        );
        migration.status = MigrationStatus::OwnershipTransferred;
        assert!(!migration.is_active());
        assert!(migration.to_string().contains("Propagated to "));
        let json = serde_json::to_string(&migration).unwrap();
        assert!(
            json.ends_with(r#""MentorNode":null,"IsActive":false}"#),
            "{json}"
        );
        let read: ShardBucketMigration = serde_json::from_str(&json).unwrap();
        assert_eq!(read, migration);
    }

    #[test]
    fn configuration_helpers() {
        let mut configuration = ShardingConfiguration::new();
        configuration.bucket_ranges =
            vec![ShardBucketRange::new(0, 0), ShardBucketRange::new(1, 2)];
        configuration.prefixed = Some(vec![PrefixedShardingSetting::new("users/", [1])]);
        assert!(configuration.does_shard_have_buckets(2));
        assert!(!configuration.does_shard_have_buckets(1));
        assert!(configuration.does_shard_have_prefixes(1));
        assert!(!configuration.does_shard_have_prefixes(0));
        assert!(!configuration.has_active_migrations());

        let mut orchestrator = OrchestratorTopology::new();
        orchestrator.database_topology_id_base64 = Some("id".into());
        let mut topology = DatabaseTopology::new();
        topology.members = vec!["A".into()];
        topology.database_topology_id_base64 = Some("other".into());
        orchestrator.update(&topology);
        assert_eq!(orchestrator.members, ["A"]);
        assert_eq!(
            orchestrator.database_topology_id_base64.as_deref(),
            Some("id")
        );
    }
}
