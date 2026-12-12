//! Port of `Raven.Client/Documents/Changes/ChangeNotification.cs` and `DatabaseChange.cs`:
//! the notifications the server pushes over the Changes API, and their change-type enums.
//!
//! C# reads each notification with `FromJson` (missing properties become `null` or `0`) and
//! parses the `Type` with `Enum.Parse(…, ignoreCase: true)`. Here every property is optional
//! on the wire and the change types are `#[non_exhaustive]` enums with an `Unknown` variant, so
//! a newer server can't break the client.
//!
//! Not ported: `ToJson` (only the server writes notifications), the internal
//! `TriggeredByReplicationThread` fields (never sent), `IndexRenameChange` (the client never
//! creates one: `IndexChange.FromJson` doesn't read `OldIndexName`) and the internal
//! `TrafficWatch*Change` classes (traffic watch is a server-side feed). The public
//! `TrafficWatchType` and `TrafficWatchChangeType` enums are here because the traffic-watch
//! configuration operations use them.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Declares a change-type enum (C# `[Flags]` enums sent by name) with an `Unknown(String)`
/// variant, parsed case-insensitively like C#'s `Enum.Parse(…, ignoreCase: true)`.
macro_rules! change_types {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $($(#[$vmeta:meta])* $variant:ident = $wire:literal,)*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
        #[non_exhaustive]
        pub enum $name {
            /// `None`: no change type (also what a notification without a `Type` reads as).
            #[default]
            None,
            $($(#[$vmeta])* $variant,)*
            /// A value this client version doesn't know, as the server sent it (including
            /// combinations of flags such as `"Put, Delete"`).
            Unknown(String),
        }

        impl $name {
            /// The name the server uses for the value.
            pub fn as_str(&self) -> &str {
                match self {
                    $name::None => "None",
                    $($name::$variant => $wire,)*
                    $name::Unknown(value) => value,
                }
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                let trimmed = value.trim();
                if trimmed.eq_ignore_ascii_case("None") {
                    return $name::None;
                }
                $(
                    if trimmed.eq_ignore_ascii_case($wire) {
                        return $name::$variant;
                    }
                )*
                $name::Unknown(value.to_owned())
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                $name::from(value.as_str())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = Option::<String>::deserialize(deserializer)?;
                Ok(value.map($name::from).unwrap_or_default())
            }
        }
    };
}

change_types! {
    /// Port of `DocumentChangeTypes`: what happened to a document.
    pub enum DocumentChangeTypes {
        /// `Put`: the document was created or updated.
        Put = "Put",
        /// `Delete`: the document was deleted.
        Delete = "Delete",
        /// `BulkInsertStarted`.
        BulkInsertStarted = "BulkInsertStarted",
        /// `BulkInsertEnded`.
        BulkInsertEnded = "BulkInsertEnded",
        /// `BulkInsertError`.
        BulkInsertError = "BulkInsertError",
        /// `DeleteOnTombstoneReplication`.
        DeleteOnTombstoneReplication = "DeleteOnTombstoneReplication",
        /// `Conflict`.
        Conflict = "Conflict",
        /// `Common`: `Put | Delete`.
        Common = "Common",
    }
}

change_types! {
    /// Port of `IndexChangeTypes`: what happened to an index.
    pub enum IndexChangeTypes {
        /// `BatchCompleted`: the index processed a batch of documents.
        BatchCompleted = "BatchCompleted",
        /// `IndexAdded`.
        IndexAdded = "IndexAdded",
        /// `IndexRemoved`.
        IndexRemoved = "IndexRemoved",
        /// `IndexDemotedToIdle`.
        IndexDemotedToIdle = "IndexDemotedToIdle",
        /// `IndexPromotedFromIdle`.
        IndexPromotedFromIdle = "IndexPromotedFromIdle",
        /// `IndexDemotedToDisabled`.
        IndexDemotedToDisabled = "IndexDemotedToDisabled",
        /// `IndexMarkedAsErrored`.
        IndexMarkedAsErrored = "IndexMarkedAsErrored",
        /// `SideBySideReplace`.
        SideBySideReplace = "SideBySideReplace",
        /// `Renamed`.
        Renamed = "Renamed",
        /// `IndexPaused`.
        IndexPaused = "IndexPaused",
        /// `LockModeChanged`.
        LockModeChanged = "LockModeChanged",
        /// `PriorityChanged`.
        PriorityChanged = "PriorityChanged",
        /// `RollingIndexChanged`.
        RollingIndexChanged = "RollingIndexChanged",
    }
}

change_types! {
    /// Port of `CounterChangeTypes`: what happened to a counter.
    pub enum CounterChangeTypes {
        /// `Put`: the counter was created or set.
        Put = "Put",
        /// `Delete`.
        Delete = "Delete",
        /// `Increment`.
        Increment = "Increment",
    }
}

change_types! {
    /// Port of `TimeSeriesChangeTypes`: what happened to a time series.
    pub enum TimeSeriesChangeTypes {
        /// `Put`: entries were appended.
        Put = "Put",
        /// `Delete`: entries were deleted.
        Delete = "Delete",
        /// `Mixed`: `Put | Delete`.
        Mixed = "Mixed",
    }
}

/// Port of `DocumentChange`: a document was put, deleted, …
///
/// Delivered by [`DatabaseChanges::for_document`](super::DatabaseChanges::for_document),
/// [`for_all_documents`](super::DatabaseChanges::for_all_documents),
/// [`for_documents_starting_with`](super::DatabaseChanges::for_documents_starting_with) and
/// [`for_documents_in_collection`](super::DatabaseChanges::for_documents_in_collection).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DocumentChange {
    /// Port of `Type`: what happened to the document.
    #[serde(rename = "Type", default)]
    pub change_type: DocumentChangeTypes,
    /// Port of `Id`: the document's id.
    #[serde(default)]
    pub id: Option<String>,
    /// Port of `CollectionName`: the document's collection.
    #[serde(default)]
    pub collection_name: Option<String>,
    /// Port of `ChangeVector`: the document's change vector after the change.
    #[serde(default)]
    pub change_vector: Option<String>,
}

impl fmt::Display for DocumentChange {
    /// C#'s `ToString`: `"{Type} on {Id}"`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} on {}",
            self.change_type,
            self.id.as_deref().unwrap_or_default()
        )
    }
}

/// Port of `IndexChange`: an index was added, processed a batch, …
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexChange {
    /// Port of `Type`: what happened to the index.
    #[serde(rename = "Type", default)]
    pub change_type: IndexChangeTypes,
    /// Port of `Name`: the index's name.
    #[serde(default)]
    pub name: Option<String>,
}

impl fmt::Display for IndexChange {
    /// C#'s `ToString`: `"{Type} on {Name}"`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} on {}",
            self.change_type,
            self.name.as_deref().unwrap_or_default()
        )
    }
}

/// Port of `CounterChange`: a counter was incremented, put or deleted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CounterChange {
    /// Port of `Name`: the counter's name.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `Value`: the counter's value after the change.
    #[serde(default)]
    pub value: i64,
    /// Port of `DocumentId`: the document the counter belongs to.
    #[serde(default)]
    pub document_id: Option<String>,
    /// Port of `CollectionName`: the document's collection.
    #[serde(default)]
    pub collection_name: Option<String>,
    /// Port of `ChangeVector`: the counter's change vector.
    #[serde(default)]
    pub change_vector: Option<String>,
    /// Port of `Type`: what happened to the counter.
    #[serde(rename = "Type", default)]
    pub change_type: CounterChangeTypes,
}

/// Port of `TimeSeriesChange`: entries of a time series were appended or deleted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesChange {
    /// Port of `Name`: the time series' name.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `From`: the first timestamp the change covers. `None` where C# has
    /// `DateTime.MinValue` (the server sent no lower bound).
    #[serde(with = "crate::serde::date_time::option", default)]
    pub from: Option<chrono::DateTime<chrono::Utc>>,
    /// Port of `To`: the last timestamp the change covers. `None` where C# has
    /// `DateTime.MaxValue` (the server sent no upper bound).
    #[serde(with = "crate::serde::date_time::option", default)]
    pub to: Option<chrono::DateTime<chrono::Utc>>,
    /// Port of `DocumentId`: the document the time series belongs to.
    #[serde(default)]
    pub document_id: Option<String>,
    /// Port of `ChangeVector`: the time series' change vector.
    #[serde(default)]
    pub change_vector: Option<String>,
    /// Port of `Type`: what happened to the time series.
    #[serde(rename = "Type", default)]
    pub change_type: TimeSeriesChangeTypes,
    /// Port of `CollectionName`: the document's collection.
    #[serde(default)]
    pub collection_name: Option<String>,
}

/// Port of `TopologyChange`: the database group's topology changed. The client reacts by
/// refreshing its request executor's topology; it isn't delivered to subscriptions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TopologyChange {
    /// Port of `Url`: the node to ask for the new topology.
    #[serde(default)]
    pub url: Option<String>,
    /// Port of `Database`.
    #[serde(default)]
    pub database: Option<String>,
}

/// Port of the internal `AggressiveCacheChange`: something changed that may invalidate
/// aggressively cached responses. Only the cache invalidation (`EvictItemsFromCacheBasedOnChanges`)
/// subscribes to it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct AggressiveCacheChange;

impl AggressiveCacheChange {
    /// Port of `ShouldUpdateAggressiveCache(DocumentChange)`.
    pub(crate) fn should_update_for_document(change: &DocumentChange) -> bool {
        matches!(
            change.change_type,
            DocumentChangeTypes::Put | DocumentChangeTypes::Delete
        )
    }

    /// Port of `ShouldUpdateAggressiveCache(IndexChange)`.
    pub(crate) fn should_update_for_index(change: &IndexChange) -> bool {
        matches!(
            change.change_type,
            IndexChangeTypes::BatchCompleted | IndexChangeTypes::IndexRemoved
        )
    }
}

/// Port of the internal `ChangesSupportedFeatures`: what the server announces in the first
/// message of a connection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct ChangesSupportedFeatures {
    #[serde(default)]
    pub(crate) topology_change: bool,
    #[serde(default)]
    pub(crate) aggressive_caching_change: bool,
}

/// Port of `TrafficWatchType`: the kind of traffic a traffic-watch entry records.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TrafficWatchType {
    /// `Http`.
    Http,
    /// `Tcp`.
    Tcp,
    /// `Postgres`.
    Postgres,
    /// A value this client version doesn't know.
    Unknown(String),
}

impl TrafficWatchType {
    /// The name the server uses for the value.
    pub fn as_str(&self) -> &str {
        match self {
            TrafficWatchType::Http => "Http",
            TrafficWatchType::Tcp => "Tcp",
            TrafficWatchType::Postgres => "Postgres",
            TrafficWatchType::Unknown(value) => value,
        }
    }
}

impl From<String> for TrafficWatchType {
    fn from(value: String) -> Self {
        match value.as_str() {
            "Http" => TrafficWatchType::Http,
            "Tcp" => TrafficWatchType::Tcp,
            "Postgres" => TrafficWatchType::Postgres,
            _ => TrafficWatchType::Unknown(value),
        }
    }
}

impl Serialize for TrafficWatchType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TrafficWatchType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(TrafficWatchType::from)
    }
}

/// Port of `TrafficWatchChangeType`: the kind of request a traffic-watch entry records, also
/// used to filter what traffic watch logs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TrafficWatchChangeType {
    /// `None`.
    None,
    /// `Queries`.
    Queries,
    /// `Operations`.
    Operations,
    /// `MultiGet`.
    MultiGet,
    /// `BulkDocs`.
    BulkDocs,
    /// `Index`.
    Index,
    /// `Counters`.
    Counters,
    /// `Hilo`.
    Hilo,
    /// `Subscriptions`.
    Subscriptions,
    /// `Streams`.
    Streams,
    /// `Documents`.
    Documents,
    /// `TimeSeries`.
    TimeSeries,
    /// `Notifications`.
    Notifications,
    /// `ClusterCommands`.
    ClusterCommands,
    /// A value this client version doesn't know.
    Unknown(String),
}

impl TrafficWatchChangeType {
    const NAMES: [(&'static str, TrafficWatchChangeType); 14] = [
        ("None", TrafficWatchChangeType::None),
        ("Queries", TrafficWatchChangeType::Queries),
        ("Operations", TrafficWatchChangeType::Operations),
        ("MultiGet", TrafficWatchChangeType::MultiGet),
        ("BulkDocs", TrafficWatchChangeType::BulkDocs),
        ("Index", TrafficWatchChangeType::Index),
        ("Counters", TrafficWatchChangeType::Counters),
        ("Hilo", TrafficWatchChangeType::Hilo),
        ("Subscriptions", TrafficWatchChangeType::Subscriptions),
        ("Streams", TrafficWatchChangeType::Streams),
        ("Documents", TrafficWatchChangeType::Documents),
        ("TimeSeries", TrafficWatchChangeType::TimeSeries),
        ("Notifications", TrafficWatchChangeType::Notifications),
        ("ClusterCommands", TrafficWatchChangeType::ClusterCommands),
    ];

    /// The name the server uses for the value.
    pub fn as_str(&self) -> &str {
        if let TrafficWatchChangeType::Unknown(value) = self {
            return value;
        }
        Self::NAMES
            .iter()
            .find(|(_, known)| known == self)
            .map_or("", |(name, _)| name)
    }
}

impl From<String> for TrafficWatchChangeType {
    fn from(value: String) -> Self {
        Self::NAMES
            .iter()
            .find(|(name, _)| *name == value)
            .map_or(TrafficWatchChangeType::Unknown(value), |(_, known)| {
                known.clone()
            })
    }
}

impl Serialize for TrafficWatchChangeType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TrafficWatchChangeType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(TrafficWatchChangeType::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_document_changes() {
        let change: DocumentChange = serde_json::from_value(json!({
            "Type": "Put",
            "Id": "users/1",
            "CollectionName": "Users",
            "ChangeVector": "A:1-abc",
            "IsNewDocument": true
        }))
        .unwrap();
        assert_eq!(change.change_type, DocumentChangeTypes::Put);
        assert_eq!(change.id.as_deref(), Some("users/1"));
        assert_eq!(change.collection_name.as_deref(), Some("Users"));
        assert_eq!(change.change_vector.as_deref(), Some("A:1-abc"));
        assert_eq!(change.to_string(), "Put on users/1");
    }

    #[test]
    fn change_types_parse_like_enum_parse_with_ignore_case() {
        assert_eq!(
            DocumentChangeTypes::from("delete"),
            DocumentChangeTypes::Delete
        );
        assert_eq!(DocumentChangeTypes::from("NONE"), DocumentChangeTypes::None);
        assert_eq!(
            DocumentChangeTypes::from("Put, Delete"),
            DocumentChangeTypes::Unknown("Put, Delete".to_owned())
        );
        assert_eq!(
            IndexChangeTypes::from("RollingIndexChanged"),
            IndexChangeTypes::RollingIndexChanged
        );
        assert_eq!(CounterChangeTypes::from("increment").as_str(), "Increment");
        assert_eq!(TimeSeriesChangeTypes::Mixed.to_string(), "Mixed");
        // Missing or null types read as None, like C#'s default.
        let change: IndexChange =
            serde_json::from_value(json!({ "Name": "Users", "Type": null })).unwrap();
        assert_eq!(change.change_type, IndexChangeTypes::None);
        assert_eq!(change.to_string(), "None on Users");
        assert_eq!(
            serde_json::to_value(IndexChangeTypes::BatchCompleted).unwrap(),
            json!("BatchCompleted")
        );
    }

    #[test]
    fn reads_counter_and_time_series_changes() {
        let counter: CounterChange = serde_json::from_value(json!({
            "Name": "Likes",
            "Value": 5,
            "DocumentId": "users/1",
            "CollectionName": "Users",
            "ChangeVector": "A:3-abc",
            "Type": "Increment"
        }))
        .unwrap();
        assert_eq!(counter.value, 5);
        assert_eq!(counter.change_type, CounterChangeTypes::Increment);
        assert_eq!(counter.document_id.as_deref(), Some("users/1"));

        let series: TimeSeriesChange = serde_json::from_value(json!({
            "Name": "HeartRate",
            "From": "2026-12-11T10:00:00.0000000Z",
            "To": null,
            "DocumentId": "users/1",
            "ChangeVector": "A:4-abc",
            "Type": "Put",
            "CollectionName": "Users"
        }))
        .unwrap();
        assert_eq!(series.change_type, TimeSeriesChangeTypes::Put);
        assert_eq!(series.from, Some("2026-12-11T10:00:00Z".parse().unwrap()));
        assert_eq!(series.to, None);
    }

    #[test]
    fn reads_topology_changes_and_supported_features() {
        let topology: TopologyChange = serde_json::from_value(json!({
            "Url": "http://a:8080",
            "Database": "db"
        }))
        .unwrap();
        assert_eq!(topology.url.as_deref(), Some("http://a:8080"));
        let features: ChangesSupportedFeatures = serde_json::from_value(json!({
            "TopologyChange": true,
            "AggressiveCachingChange": true
        }))
        .unwrap();
        assert!(features.topology_change && features.aggressive_caching_change);
    }

    #[test]
    fn aggressive_cache_rules_match_csharp() {
        let mut change = DocumentChange {
            change_type: DocumentChangeTypes::Put,
            ..Default::default()
        };
        assert!(AggressiveCacheChange::should_update_for_document(&change));
        change.change_type = DocumentChangeTypes::Conflict;
        assert!(!AggressiveCacheChange::should_update_for_document(&change));
        let mut index = IndexChange {
            change_type: IndexChangeTypes::IndexRemoved,
            ..Default::default()
        };
        assert!(AggressiveCacheChange::should_update_for_index(&index));
        index.change_type = IndexChangeTypes::IndexAdded;
        assert!(!AggressiveCacheChange::should_update_for_index(&index));
    }

    #[test]
    fn traffic_watch_enums_round_trip() {
        for name in ["Http", "Tcp", "Postgres", "Grpc"] {
            let value = TrafficWatchType::from(name.to_owned());
            assert_eq!(serde_json::to_value(&value).unwrap(), json!(name));
        }
        for name in ["None", "Queries", "ClusterCommands", "Future"] {
            let value: TrafficWatchChangeType = serde_json::from_value(json!(name)).unwrap();
            assert_eq!(value.as_str(), name);
        }
        assert_eq!(
            TrafficWatchChangeType::from("Hilo".to_owned()),
            TrafficWatchChangeType::Hilo
        );
    }
}
