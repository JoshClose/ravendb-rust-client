//! Port of `Raven.Client/Documents/Replication/ReplicationNode.cs`.
//!
//! C#'s abstract class becomes the [`ReplicationNode`] trait, implemented by the replication
//! destinations ([`ExternalReplication`](crate::documents::operations::replication::ExternalReplication),
//! [`PullReplicationAsSink`](crate::documents::operations::replication::PullReplicationAsSink),
//! [`InternalReplication`](crate::documents::operations::replication::InternalReplication)).
//! Each of them stores `Database`, `Url` and `Disabled` itself and writes its `Type`.
//!
//! Not ported: `IsEqualTo`, `Equals` and `GetHashCode` (the server compares destinations with
//! them).

use crate::util::macros::server_enum;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

server_enum! {
    /// Port of `ReplicationNode.ReplicationType`.
    pub enum ReplicationType {
        /// `External`: external replication.
        External,
        /// `PullAsSink`: the sink side of pull replication.
        PullAsSink,
        /// `PullAsHub`: the hub side of pull replication.
        PullAsHub,
        /// `Internal`: replication between the nodes of a database group.
        Internal,
        /// `Migration`.
        Migration,
    }
}

/// Port of `ReplicationNode`: a replication destination.
pub trait ReplicationNode {
    /// Port of `Database`: the destination database.
    fn database(&self) -> Option<&str>;

    /// Port of `Url`: the destination URL, without trailing slashes (C#'s setter trims them).
    fn url(&self) -> Option<&str>;

    /// Port of `Disabled`.
    fn disabled(&self) -> bool;

    /// Port of `Type` (`GetReplicationType`).
    fn replication_type(&self) -> ReplicationType;

    /// Port of `FromString`: `[database @ url]`.
    fn describe(&self) -> String {
        format!(
            "[{} @ {}]",
            self.database().unwrap_or_default(),
            self.url().unwrap_or_default()
        )
    }
}

/// C#'s `Url` setter: trailing slashes are dropped.
pub(crate) fn url_trimmed(url: &Option<String>) -> Option<&str> {
    url.as_deref().map(|u| u.trim_end_matches('/'))
}

/// `#[serde(with = …)]` for a `Url` field: written and read without trailing slashes, as C#'s
/// setter stores it.
pub(crate) mod url_serde {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(
        url: &Option<String>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        url_trimmed(url).serialize(serializer)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<String>, D::Error> {
        let url = Option::<String>::deserialize(deserializer)?;
        Ok(url.map(|u| u.trim_end_matches('/').to_owned()))
    }
}

/// The computed `Type` property of a destination: written as the type's name, ignored when
/// read (the struct decides its type).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct ReplicationTypeTag<const TYPE: u8>;

/// Values of [`ReplicationTypeTag`]'s parameter.
pub(crate) mod tag {
    pub(crate) const EXTERNAL: u8 = 0;
    pub(crate) const PULL_AS_SINK: u8 = 1;
    pub(crate) const INTERNAL: u8 = 3;
}

impl<const TYPE: u8> ReplicationTypeTag<TYPE> {
    pub(crate) fn replication_type(self) -> ReplicationType {
        match TYPE {
            0 => ReplicationType::External,
            1 => ReplicationType::PullAsSink,
            2 => ReplicationType::PullAsHub,
            3 => ReplicationType::Internal,
            _ => ReplicationType::Migration,
        }
    }
}

impl<const TYPE: u8> Serialize for ReplicationTypeTag<TYPE> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.replication_type().as_str())
    }
}

impl<'de, const TYPE: u8> Deserialize<'de> for ReplicationTypeTag<TYPE> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        serde::de::IgnoredAny::deserialize(deserializer)?;
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_lose_their_trailing_slashes() {
        assert_eq!(
            url_trimmed(&Some("http://a:8080//".into())),
            Some("http://a:8080")
        );
        assert_eq!(url_trimmed(&None), None);
    }

    #[test]
    fn type_tags_write_the_type_name() {
        let tag = ReplicationTypeTag::<{ tag::PULL_AS_SINK }>;
        assert_eq!(serde_json::to_string(&tag).unwrap(), "\"PullAsSink\"");
        let read: ReplicationTypeTag<{ tag::EXTERNAL }> =
            serde_json::from_str("\"Other\"").unwrap();
        assert_eq!(read.replication_type(), ReplicationType::External);
    }
}
