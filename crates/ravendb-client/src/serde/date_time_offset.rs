//! `#[serde(with = "ravendb_client::serde::date_time_offset")]` for a date with an offset
//! (`DateTime<FixedOffset>`, a .NET `DateTimeOffset`), written as
//! `2026-12-11T10:15:30.1234567+02:00`.
//!
//! Reading accepts any number of fractional digits; `Z` or a missing suffix means `+00:00`.
//! Use [`option`] for `Option<DateTime<FixedOffset>>` fields.

use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Deserializer, Serializer};

/// Serializes the date in RavenDB's wire format.
pub fn serialize<S: Serializer>(
    value: &DateTime<FixedOffset>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&super::format_date_time_offset(value))
}

/// Deserializes the date from RavenDB's wire format.
pub fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<DateTime<FixedOffset>, D::Error> {
    let text = String::deserialize(deserializer)?;
    super::parse_date_time_offset(&text).map_err(serde::de::Error::custom)
}

/// The same format for `Option<DateTime<FixedOffset>>`; `None` is written as `null`.
pub mod option {
    use chrono::{DateTime, FixedOffset};
    use serde::{Deserialize, Deserializer, Serializer};

    /// Serializes `Some` in RavenDB's wire format and `None` as `null`.
    pub fn serialize<S: Serializer>(
        value: &Option<DateTime<FixedOffset>>,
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
    ) -> Result<Option<DateTime<FixedOffset>>, D::Error> {
        match Option::<String>::deserialize(deserializer)? {
            Some(text) => crate::serde::parse_date_time_offset(&text)
                .map(Some)
                .map_err(serde::de::Error::custom),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, FixedOffset, TimeZone};
    use serde::{Deserialize, Serialize};

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Doc {
        #[serde(with = "super")]
        at: DateTime<FixedOffset>,
        #[serde(with = "super::option", default)]
        maybe: Option<DateTime<FixedOffset>>,
    }

    #[test]
    fn round_trips_through_json() {
        let at = FixedOffset::east_opt(2 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 12, 11, 10, 15, 30)
            .unwrap();
        let doc = Doc { at, maybe: None };
        let json = serde_json::to_string(&doc).unwrap();
        assert_eq!(
            json,
            r#"{"at":"2026-12-11T10:15:30.0000000+02:00","maybe":null}"#
        );
        assert_eq!(serde_json::from_str::<Doc>(&json).unwrap(), doc);
    }
}
