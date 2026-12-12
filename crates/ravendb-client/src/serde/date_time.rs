//! `#[serde(with = "ravendb_client::serde::date_time")]` for a UTC date (`DateTime<Utc>`),
//! written as `2026-12-11T10:15:30.1234567Z`.
//!
//! Reading accepts any number of fractional digits; an offset is converted to UTC and a
//! missing suffix is read as UTC. Use [`option`] for `Option<DateTime<Utc>>` fields (with
//! `#[serde(default)]` so a missing field reads as `None`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serializer};

/// Serializes the date in RavenDB's wire format.
pub fn serialize<S: Serializer>(value: &DateTime<Utc>, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&super::format_date_time(value))
}

/// Deserializes the date from RavenDB's wire format.
pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<DateTime<Utc>, D::Error> {
    let text = String::deserialize(deserializer)?;
    super::parse_date_time(&text).map_err(serde::de::Error::custom)
}

/// The same format for `Option<DateTime<Utc>>`; `None` is written as `null`.
pub mod option {
    use chrono::{DateTime, Utc};
    use serde::{Deserialize, Deserializer, Serializer};

    /// Serializes `Some` in RavenDB's wire format and `None` as `null`.
    pub fn serialize<S: Serializer>(
        value: &Option<DateTime<Utc>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(value) => super::serialize(value, serializer),
            None => serializer.serialize_none(),
        }
    }

    /// Deserializes `null` as `None` and anything else from RavenDB's wire format.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<DateTime<Utc>>, D::Error> {
        match Option::<String>::deserialize(deserializer)? {
            Some(text) => crate::serde::parse_date_time(&text)
                .map(Some)
                .map_err(serde::de::Error::custom),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, TimeZone, Utc};
    use serde::{Deserialize, Serialize};

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Doc {
        #[serde(with = "super")]
        at: DateTime<Utc>,
        #[serde(with = "super::option", default)]
        maybe: Option<DateTime<Utc>>,
    }

    #[test]
    fn round_trips_through_json() {
        let doc = Doc {
            at: Utc.with_ymd_and_hms(2026, 12, 11, 10, 15, 30).unwrap(),
            maybe: None,
        };
        let json = serde_json::to_string(&doc).unwrap();
        assert_eq!(
            json,
            r#"{"at":"2026-12-11T10:15:30.0000000Z","maybe":null}"#
        );
        assert_eq!(serde_json::from_str::<Doc>(&json).unwrap(), doc);
        let missing: Doc = serde_json::from_str(r#"{"at":"2026-12-11T10:15:30Z"}"#).unwrap();
        assert_eq!(missing, doc);
        assert!(serde_json::from_str::<Doc>(r#"{"at":"nope"}"#).is_err());
    }
}
