//! Serde helpers for RavenDB's wire formats of dates and time spans (ADR-0006).
//!
//! RavenDB stores dates as strings in .NET's round-trip format with seven fractional digits,
//! and range queries and sorting compare those strings, so the client always writes all seven
//! digits. Reading accepts any number of fractional digits.
//!
//! | .NET type | Rust type | Wire form | Helper |
//! |---|---|---|---|
//! | `DateTime` (UTC) | `chrono::DateTime<Utc>` | `2026-12-11T10:15:30.1234567Z` | [`date_time`] |
//! | `DateTime` (Unspecified) | `chrono::NaiveDateTime` | `2026-12-11T10:15:30.1234567` | [`naive_date_time`] |
//! | `DateTimeOffset` | `chrono::DateTime<FixedOffset>` | `2026-12-11T10:15:30.1234567+02:00` | [`date_time_offset`] |
//! | `TimeSpan` | `std::time::Duration` | `[d.]hh:mm:ss[.fffffff]` | [`time_span`] |
//!
//! Each helper is a module for `#[serde(with = "…")]`, with an `option` submodule for
//! `Option<T>` fields:
//!
//! ```
//! use chrono::{DateTime, Utc};
//! use serde::{Deserialize, Serialize};
//! use std::time::Duration;
//!
//! #[derive(Serialize, Deserialize)]
//! #[serde(rename_all = "PascalCase")]
//! struct Order {
//!     #[serde(with = "ravendb_client::serde::date_time")]
//!     ordered_at: DateTime<Utc>,
//!     #[serde(with = "ravendb_client::serde::time_span::option", default)]
//!     shipping_time: Option<Duration>,
//! }
//!
//! let order = Order {
//!     ordered_at: "2026-12-11T10:15:30.5Z".parse().unwrap(),
//!     shipping_time: Some(Duration::from_secs(90_000)),
//! };
//! let json = serde_json::to_string(&order).unwrap();
//! assert_eq!(
//!     json,
//!     r#"{"OrderedAt":"2026-12-11T10:15:30.5000000Z","ShippingTime":"1.01:00:00"}"#
//! );
//! ```
//!
//! The formatting functions ([`format_date_time`] and friends) produce the same strings for
//! query strings and RQL parameters (C#'s `GetDefaultRavenFormat`).

pub mod date_time;
pub mod date_time_offset;
mod format;
pub mod naive_date_time;
pub mod time_span;

pub use format::{
    format_date_time, format_date_time_offset, format_naive_date_time, format_time_span,
    parse_date_time, parse_date_time_offset, parse_naive_date_time, parse_time_span,
};

/// The current UTC time at the precision of C#'s `DateTime.UtcNow`: 100 ns ticks.
///
/// For the times the client stamps itself (a definition's `LastModifiedTime`). The platform
/// clock can be finer (nanoseconds on Linux), and the seven-digit wire format would drop the
/// rest, so a value read back would no longer equal the one sent.
pub(crate) fn utc_now() -> chrono::DateTime<chrono::Utc> {
    use chrono::SubsecRound;
    chrono::Utc::now().trunc_subsecs(7)
}

#[cfg(test)]
mod tests {
    #[test]
    fn utc_now_survives_the_wire_format() {
        let now = super::utc_now();
        assert_eq!(now.timestamp_subsec_nanos() % 100, 0);
        assert_eq!(
            super::parse_date_time(&super::format_date_time(&now)).unwrap(),
            now
        );
    }
}
