//! Port of `Raven.Client/Documents/Commands/NextHiLoCommand.cs` (reserves the next HiLo
//! range).

use crate::documents::identity::HiLoResult;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::serde::{format_date_time, format_naive_date_time};
use crate::util::escape_data_string;
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};

/// When the previous range was reserved, as C#'s `DateTime?` passes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LastRangeAt {
    /// No date: the `lastRangeAt` parameter is left out.
    None,
    /// A `DateTime` of kind `Unspecified`, written without a `Z`. The C# generator's first
    /// request sends `DateTime.MinValue` this way.
    Unspecified(NaiveDateTime),
    /// A UTC date (what the server returns), written with a `Z`.
    Utc(DateTime<Utc>),
}

impl LastRangeAt {
    /// `DateTime.MinValue`, `0001-01-01T00:00:00.0000000`.
    pub(crate) fn min_value() -> LastRangeAt {
        NaiveDate::from_ymd_opt(1, 1, 1)
            .and_then(|date| date.and_hms_opt(0, 0, 0))
            .map_or(LastRangeAt::None, LastRangeAt::Unspecified)
    }
}

/// `GET /databases/{db}/hilo/next?tag=…`: reserves the next range of ids for a tag (a
/// collection's id prefix, such as `users`). The server keeps the highest reserved id in the
/// `Raven/Hilo/{tag}` document and sizes the range from how fast the previous one was used.
///
/// [`HiLoIdGenerator`](crate::documents::identity::HiLoIdGenerator) sends it when its range
/// runs out.
#[derive(Debug, Clone)]
pub struct NextHiLoCommand {
    tag: String,
    last_batch_size: i64,
    last_range_at: LastRangeAt,
    identity_parts_separator: char,
    last_range_max: i64,
    result: Option<HiLoResult>,
}

impl NextHiLoCommand {
    /// Port of `NextHiLoCommand(tag, lastBatchSize, lastRangeAt, identityPartsSeparator,
    /// lastRangeMax)`: the previous range's size, reservation time and highest id let the
    /// server size the next range.
    pub fn new(
        tag: impl Into<String>,
        last_batch_size: i64,
        last_range_at: Option<DateTime<Utc>>,
        identity_parts_separator: char,
        last_range_max: i64,
    ) -> Self {
        Self::with_last_range_at(
            tag,
            last_batch_size,
            last_range_at.map_or(LastRangeAt::None, LastRangeAt::Utc),
            identity_parts_separator,
            last_range_max,
        )
    }

    pub(crate) fn with_last_range_at(
        tag: impl Into<String>,
        last_batch_size: i64,
        last_range_at: LastRangeAt,
        identity_parts_separator: char,
        last_range_max: i64,
    ) -> Self {
        Self {
            tag: tag.into(),
            last_batch_size,
            last_range_at,
            identity_parts_separator,
            last_range_max,
            result: None,
        }
    }
}

impl RavenCommand for NextHiLoCommand {
    type Result = HiLoResult;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/hilo/next?tag={}&lastBatchSize={}",
            node.url,
            node.database,
            escape_data_string(&self.tag),
            self.last_batch_size
        );
        match &self.last_range_at {
            LastRangeAt::None => {}
            LastRangeAt::Unspecified(date) => {
                url.push_str("&lastRangeAt=");
                url.push_str(&format_naive_date_time(date));
            }
            LastRangeAt::Utc(date) => {
                url.push_str("&lastRangeAt=");
                url.push_str(&format_date_time(date));
            }
        }
        let mut separator = [0; 4];
        url.push_str("&identityPartsSeparator=");
        url.push_str(&escape_data_string(
            self.identity_parts_separator.encode_utf8(&mut separator),
        ));
        url.push_str("&lastMax=");
        url.push_str(&self.last_range_max.to_string());
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(body) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(body)
                .map_err(|e| Error::deserialization("the HiLo range", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> HiLoResult {
        take_result(self.result, "NextHiLoCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/conventions/hilo_commands.json"
        );
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// A .NET `DateTime` from its ticks (100 ns since 0001-01-01).
    fn from_ticks(ticks: i64) -> NaiveDateTime {
        let base = NaiveDate::from_ymd_opt(1, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        base + chrono::Duration::seconds(ticks / 10_000_000)
            + chrono::Duration::nanoseconds(ticks % 10_000_000 * 100)
    }

    // The URLs come from RavenDB.Client 6.2.24 (tools/fixture-generator).
    #[test]
    fn builds_the_url_like_csharp() {
        let fixture = fixture();
        let node = ServerNode::new(
            fixture["node_url"].as_str().unwrap(),
            fixture["database"].as_str().unwrap(),
        );
        let cases = fixture["next"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let last_range_at = match &case["last_range_at"] {
                Value::Null => LastRangeAt::None,
                date => {
                    let naive = from_ticks(date["ticks"].as_i64().unwrap());
                    if date["utc"].as_bool().unwrap() {
                        LastRangeAt::Utc(naive.and_utc())
                    } else {
                        LastRangeAt::Unspecified(naive)
                    }
                }
            };
            let command = NextHiLoCommand::with_last_range_at(
                case["tag"].as_str().unwrap(),
                case["last_batch_size"].as_i64().unwrap(),
                last_range_at,
                case["separator"].as_str().unwrap().chars().next().unwrap(),
                case["last_max"].as_i64().unwrap(),
            );
            assert!(command.is_read_request());
            let request = command.create_request(&node).unwrap();
            assert_eq!(request.method.as_str(), case["method"].as_str().unwrap());
            assert_eq!(request.url, case["url"].as_str().unwrap());
        }
    }

    #[test]
    fn the_first_request_sends_datetime_min_value() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let command =
            NextHiLoCommand::with_last_range_at("users", 0, LastRangeAt::min_value(), '/', 0);
        assert_eq!(
            command.create_request(&node).unwrap().url,
            "http://127.0.0.1:8080/databases/db/hilo/next?tag=users&lastBatchSize=0&lastRangeAt=0001-01-01T00:00:00.0000000&identityPartsSeparator=%2F&lastMax=0"
        );
        let public = NextHiLoCommand::new("users", 0, None, '/', 0);
        assert!(
            !public
                .create_request(&node)
                .unwrap()
                .url
                .contains("lastRangeAt")
        );
    }

    #[test]
    fn reads_the_range() {
        let mut command = NextHiLoCommand::new("users", 0, None, '/', 0);
        command
            .set_response(
                Some(br#"{"Prefix":"users/","Low":1,"High":32,"LastSize":32,"ServerTag":"A","LastRangeAt":"2026-12-11T22:23:37.3928178Z","Extra":1}"#),
                false,
            )
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.prefix.as_deref(), Some("users/"));
        assert_eq!((result.low, result.high, result.last_size), (1, 32, 32));
        assert_eq!(result.server_tag.as_deref(), Some("A"));
        assert_eq!(
            format_date_time(&result.last_range_at),
            "2026-12-11T22:23:37.3928178Z"
        );
        let mut empty = NextHiLoCommand::new("users", 0, None, '/', 0);
        assert!(matches!(
            empty.set_response(None, false),
            Err(Error::InvalidData { .. })
        ));
    }
}
