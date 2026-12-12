//! `#[serde(with = "ravendb_client::serde::time_span")]` for a duration (`Duration`, a .NET
//! `TimeSpan`), written in .NET's constant format `[d.]hh:mm:ss[.fffffff]`.
//!
//! Negative time spans can't be a `Duration`; reading one fails. Use [`option`] for
//! `Option<Duration>` fields (C#'s `TimeSpan?`).

use serde::{Deserialize, Deserializer, Serializer};
use std::time::Duration;

/// Serializes the duration in .NET's constant `TimeSpan` format.
pub fn serialize<S: Serializer>(value: &Duration, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&super::format_time_span(value))
}

/// Deserializes the duration from .NET's constant `TimeSpan` format.
pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
    let text = String::deserialize(deserializer)?;
    super::parse_time_span(&text).map_err(serde::de::Error::custom)
}

/// The same format for `Option<Duration>`; `None` is written as `null`.
pub mod option {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::time::Duration;

    /// Serializes `Some` in .NET's constant `TimeSpan` format and `None` as `null`.
    pub fn serialize<S: Serializer>(
        value: &Option<Duration>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(value) => super::serialize(value, serializer),
            None => serializer.serialize_none(),
        }
    }

    /// Deserializes `null` as `None` and anything else from .NET's constant format.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Duration>, D::Error> {
        match Option::<String>::deserialize(deserializer)? {
            Some(text) => crate::serde::parse_time_span(&text)
                .map(Some)
                .map_err(serde::de::Error::custom),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};
    use std::time::Duration;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Settings {
        #[serde(with = "super")]
        timeout: Duration,
        #[serde(with = "super::option", default)]
        wait: Option<Duration>,
    }

    #[test]
    fn round_trips_through_json() {
        let settings = Settings {
            timeout: Duration::from_secs(90_061),
            wait: Some(Duration::from_millis(250)),
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(
            json,
            r#"{"timeout":"1.01:01:01","wait":"00:00:00.2500000"}"#
        );
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
        let missing: Settings = serde_json::from_str(r#"{"timeout":"00:00:01"}"#).unwrap();
        assert_eq!(missing.wait, None);
        assert!(serde_json::from_str::<Settings>(r#"{"timeout":"-00:00:01"}"#).is_err());
    }
}
