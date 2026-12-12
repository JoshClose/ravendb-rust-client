//! `#[serde(with = "ravendb_client::serde::naive_date_time")]` for a date without an offset
//! (`NaiveDateTime`, a .NET `DateTime` of kind `Unspecified`), written as
//! `2026-12-11T10:15:30.1234567`.
//!
//! Reading accepts any number of fractional digits and drops an offset if there is one. Use
//! [`option`] for `Option<NaiveDateTime>` fields.

use chrono::NaiveDateTime;
use serde::{Deserialize, Deserializer, Serializer};

/// Serializes the date in RavenDB's wire format.
pub fn serialize<S: Serializer>(value: &NaiveDateTime, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&super::format_naive_date_time(value))
}

/// Deserializes the date from RavenDB's wire format.
pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<NaiveDateTime, D::Error> {
    let text = String::deserialize(deserializer)?;
    super::parse_naive_date_time(&text).map_err(serde::de::Error::custom)
}

/// The same format for `Option<NaiveDateTime>`; `None` is written as `null`.
pub mod option {
    use chrono::NaiveDateTime;
    use serde::{Deserialize, Deserializer, Serializer};

    /// Serializes `Some` in RavenDB's wire format and `None` as `null`.
    pub fn serialize<S: Serializer>(
        value: &Option<NaiveDateTime>,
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
    ) -> Result<Option<NaiveDateTime>, D::Error> {
        match Option::<String>::deserialize(deserializer)? {
            Some(text) => crate::serde::parse_naive_date_time(&text)
                .map(Some)
                .map_err(serde::de::Error::custom),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveDate, NaiveDateTime};
    use serde::{Deserialize, Serialize};

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Doc {
        #[serde(with = "super")]
        at: NaiveDateTime,
        #[serde(with = "super::option", default)]
        maybe: Option<NaiveDateTime>,
    }

    #[test]
    fn round_trips_through_json() {
        let at = NaiveDate::from_ymd_opt(2026, 12, 11)
            .unwrap()
            .and_hms_milli_opt(10, 15, 30, 250)
            .unwrap();
        let doc = Doc {
            at,
            maybe: Some(at),
        };
        let json = serde_json::to_string(&doc).unwrap();
        assert_eq!(
            json,
            r#"{"at":"2026-12-11T10:15:30.2500000","maybe":"2026-12-11T10:15:30.2500000"}"#
        );
        assert_eq!(serde_json::from_str::<Doc>(&json).unwrap(), doc);
    }
}
