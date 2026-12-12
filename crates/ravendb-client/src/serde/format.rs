//! Formatting and parsing of .NET date and time-span strings (ADR-0006).

use crate::exceptions::{Error, Result};
use chrono::{DateTime, FixedOffset, NaiveDateTime, Offset, TimeZone, Timelike, Utc};
use std::time::Duration;

const NANOS_PER_TICK: u32 = 100;
const MAX_TICK_FRACTION: u32 = 9_999_999;

/// `yyyy-MM-ddTHH:mm:ss.fffffff`, the part shared by every .NET round-trip format.
fn format_naive(value: &NaiveDateTime) -> String {
    // A leap second carries more than 1e9 nanoseconds; .NET has no leap seconds, so clamp.
    let ticks = (value.nanosecond() / NANOS_PER_TICK).min(MAX_TICK_FRACTION);
    format!("{}.{ticks:07}", value.format("%Y-%m-%dT%H:%M:%S"))
}

/// Formats a UTC date as .NET's round-trip format: `2026-12-11T10:15:30.1234567Z`.
///
/// This is what C# writes for a `DateTime` of kind `Utc` (`GetDefaultRavenFormat` with
/// `isUtc`). Sub-100-nanosecond precision is truncated, as .NET's ticks are 100 ns.
pub fn format_date_time(value: &DateTime<Utc>) -> String {
    let mut text = format_naive(&value.naive_utc());
    text.push('Z');
    text
}

/// Formats a date without an offset: `2026-12-11T10:15:30.1234567` (a .NET `DateTime` of
/// kind `Unspecified`).
pub fn format_naive_date_time(value: &NaiveDateTime) -> String {
    format_naive(value)
}

/// Formats a date with its offset: `2026-12-11T10:15:30.1234567+02:00` (a .NET
/// `DateTimeOffset`; a zero offset is written `+00:00`, as .NET does).
pub fn format_date_time_offset(value: &DateTime<FixedOffset>) -> String {
    let mut text = format_naive(&value.naive_local());
    let seconds = value.offset().fix().local_minus_utc();
    let sign = if seconds < 0 { '-' } else { '+' };
    let minutes = seconds.unsigned_abs() / 60;
    text.push_str(&format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60));
    text
}

/// What follows the time in a .NET date string.
enum Zone {
    Utc,
    Offset(FixedOffset),
    None,
}

/// Splits `text` into its local date-time part and its zone suffix.
fn split_zone(text: &str) -> Result<(&str, Zone)> {
    if let Some(local) = text.strip_suffix('Z').or_else(|| text.strip_suffix('z')) {
        return Ok((local, Zone::Utc));
    }
    let bytes = text.as_bytes();
    if bytes.len() > 6 {
        let sign_at = bytes.len() - 6;
        let sign = bytes[sign_at];
        if (sign == b'+' || sign == b'-') && bytes[bytes.len() - 3] == b':' {
            let offset_text = &text[sign_at + 1..];
            let (hours, minutes) = offset_text
                .split_once(':')
                .and_then(|(h, m)| Some((h.parse::<i32>().ok()?, m.parse::<i32>().ok()?)))
                .ok_or_else(|| invalid_date(text))?;
            let seconds = (hours * 3600 + minutes * 60) * if sign == b'-' { -1 } else { 1 };
            let offset = FixedOffset::east_opt(seconds).ok_or_else(|| invalid_date(text))?;
            return Ok((&text[..sign_at], Zone::Offset(offset)));
        }
    }
    Ok((text, Zone::None))
}

fn parse_local(text: &str, original: &str) -> Result<NaiveDateTime> {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f").map_err(|_| invalid_date(original))
}

fn invalid_date(text: &str) -> Error {
    Error::InvalidArgument {
        message: format!("'{text}' is not a date in .NET's round-trip format"),
    }
}

/// Parses a .NET date string into UTC. Accepts any number of fractional digits and a `Z`
/// suffix, an offset (converted to UTC), or no suffix (read as UTC).
pub fn parse_date_time(text: &str) -> Result<DateTime<Utc>> {
    let (local, zone) = split_zone(text)?;
    let naive = parse_local(local, text)?;
    Ok(match zone {
        Zone::Utc | Zone::None => Utc.from_utc_datetime(&naive),
        Zone::Offset(offset) => offset
            .from_local_datetime(&naive)
            .single()
            .ok_or_else(|| invalid_date(text))?
            .with_timezone(&Utc),
    })
}

/// Parses a .NET date string without converting it: the offset, if any, is dropped.
pub fn parse_naive_date_time(text: &str) -> Result<NaiveDateTime> {
    let (local, _) = split_zone(text)?;
    parse_local(local, text)
}

/// Parses a .NET date string with its offset. `Z` and a missing suffix both mean `+00:00`.
pub fn parse_date_time_offset(text: &str) -> Result<DateTime<FixedOffset>> {
    let (local, zone) = split_zone(text)?;
    let naive = parse_local(local, text)?;
    let offset = match zone {
        Zone::Offset(offset) => offset,
        Zone::Utc | Zone::None => Utc.fix(),
    };
    offset
        .from_local_datetime(&naive)
        .single()
        .ok_or_else(|| invalid_date(text))
}

/// Formats a duration as .NET's constant `TimeSpan` format (`"c"`), which Newtonsoft writes:
/// `[d.]hh:mm:ss[.fffffff]`. The fraction is written only when it isn't zero.
pub fn format_time_span(value: &Duration) -> String {
    let total_seconds = value.as_secs();
    let days = total_seconds / 86_400;
    let hours = (total_seconds / 3_600) % 24;
    let minutes = (total_seconds / 60) % 60;
    let seconds = total_seconds % 60;
    let ticks = value.subsec_nanos() / NANOS_PER_TICK;
    let mut text = String::new();
    if days > 0 {
        text.push_str(&format!("{days}."));
    }
    text.push_str(&format!("{hours:02}:{minutes:02}:{seconds:02}"));
    if ticks > 0 {
        text.push_str(&format!(".{ticks:07}"));
    }
    text
}

/// Parses .NET's constant `TimeSpan` format: `[-][d.]hh:mm:ss[.f…]`, with up to seven
/// fractional digits. Negative values can't be a [`Duration`] and are rejected.
pub fn parse_time_span(text: &str) -> Result<Duration> {
    let invalid = || Error::InvalidArgument {
        message: format!("'{text}' is not a TimeSpan in .NET's constant format"),
    };
    let trimmed = text.trim();
    if trimmed.starts_with('-') {
        return Err(Error::InvalidArgument {
            message: format!("'{text}' is a negative TimeSpan, which a Duration can't hold"),
        });
    }
    let (days, rest) = match trimmed.find(['.', ':']) {
        Some(at) if trimmed.as_bytes()[at] == b'.' => {
            let days: u64 = trimmed[..at].parse().map_err(|_| invalid())?;
            (days, &trimmed[at + 1..])
        }
        _ => (0, trimmed),
    };
    let (clock, fraction) = match rest.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (rest, None),
    };
    let mut parts = clock.split(':');
    let mut next = || -> Result<u64> {
        parts
            .next()
            .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|p| p.parse().ok())
            .ok_or_else(invalid)
    };
    let hours = next()?;
    let minutes = next()?;
    let seconds = next()?;
    if parts.next().is_some() || hours > 23 || minutes > 59 || seconds > 59 {
        return Err(invalid());
    }
    let nanos = match fraction {
        None => 0,
        Some(digits)
            if !digits.is_empty()
                && digits.len() <= 7
                && digits.bytes().all(|b| b.is_ascii_digit()) =>
        {
            let ticks: u32 = format!("{digits:0<7}").parse().map_err(|_| invalid())?;
            ticks * NANOS_PER_TICK
        }
        Some(_) => return Err(invalid()),
    };
    let total = days
        .checked_mul(86_400)
        .and_then(|s| s.checked_add(hours * 3_600 + minutes * 60 + seconds))
        .ok_or_else(invalid)?;
    Ok(Duration::new(total, nanos))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn naive(nanos: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 11)
            .unwrap()
            .and_hms_nano_opt(10, 15, 30, nanos)
            .unwrap()
    }

    #[test]
    fn formats_all_three_dotnet_kinds_with_seven_digits() {
        let utc = Utc.from_utc_datetime(&naive(123_456_700));
        assert_eq!(format_date_time(&utc), "2026-12-11T10:15:30.1234567Z");
        assert_eq!(
            format_naive_date_time(&naive(0)),
            "2026-12-11T10:15:30.0000000"
        );
        let plus_two = FixedOffset::east_opt(2 * 3600).unwrap();
        let offset = plus_two.from_local_datetime(&naive(500_000_000)).unwrap();
        assert_eq!(
            format_date_time_offset(&offset),
            "2026-12-11T10:15:30.5000000+02:00"
        );
        let minus = FixedOffset::west_opt(5 * 3600 + 30 * 60).unwrap();
        let offset = minus.from_local_datetime(&naive(1)).unwrap();
        assert_eq!(
            format_date_time_offset(&offset),
            "2026-12-11T10:15:30.0000000-05:30"
        );
        let zero = Utc.fix().from_local_datetime(&naive(0)).unwrap();
        assert_eq!(
            format_date_time_offset(&zero),
            "2026-12-11T10:15:30.0000000+00:00"
        );
    }

    #[test]
    fn truncates_below_one_tick() {
        let utc = Utc.from_utc_datetime(&naive(123_456_789));
        assert_eq!(format_date_time(&utc), "2026-12-11T10:15:30.1234567Z");
    }

    #[test]
    fn parses_any_number_of_fractional_digits() {
        let expected = Utc.from_utc_datetime(&naive(500_000_000));
        for text in [
            "2026-12-11T10:15:30.5Z",
            "2026-12-11T10:15:30.50Z",
            "2026-12-11T10:15:30.5000000Z",
            "2026-12-11T10:15:30.500000000Z",
            "2026-12-11T12:15:30.5+02:00",
            "2026-12-11T10:15:30.5",
        ] {
            assert_eq!(parse_date_time(text).unwrap(), expected, "{text}");
        }
        assert_eq!(
            parse_date_time("2026-12-11T10:15:30Z").unwrap(),
            Utc.from_utc_datetime(&naive(0))
        );
    }

    #[test]
    fn round_trips_all_three_kinds() {
        let utc = Utc.from_utc_datetime(&naive(123_456_700));
        assert_eq!(parse_date_time(&format_date_time(&utc)).unwrap(), utc);

        let local = naive(100);
        assert_eq!(
            parse_naive_date_time(&format_naive_date_time(&local)).unwrap(),
            local
        );

        let offset = FixedOffset::west_opt(3 * 3600)
            .unwrap()
            .from_local_datetime(&naive(987_654_300))
            .unwrap();
        let parsed = parse_date_time_offset(&format_date_time_offset(&offset)).unwrap();
        assert_eq!(parsed, offset);
        assert_eq!(parsed.offset(), offset.offset());
    }

    #[test]
    fn rejects_garbage_dates() {
        for text in [
            "",
            "yesterday",
            "2026-13-11T10:15:30Z",
            "2026-12-11 10:15:30",
        ] {
            assert!(parse_date_time(text).is_err(), "{text}");
        }
    }

    #[test]
    fn formats_time_spans_like_newtonsoft() {
        assert_eq!(format_time_span(&Duration::ZERO), "00:00:00");
        assert_eq!(format_time_span(&Duration::from_secs(15)), "00:00:15");
        assert_eq!(format_time_span(&Duration::from_secs(3_723)), "01:02:03");
        assert_eq!(format_time_span(&Duration::from_secs(90_000)), "1.01:00:00");
        assert_eq!(
            format_time_span(&Duration::from_millis(1_500)),
            "00:00:01.5000000"
        );
        assert_eq!(
            format_time_span(&Duration::new(2 * 86_400 + 5, 123_456_700)),
            "2.00:00:05.1234567"
        );
    }

    #[test]
    fn parses_time_spans_with_days_and_fractions() {
        assert_eq!(
            parse_time_span("00:00:15").unwrap(),
            Duration::from_secs(15)
        );
        assert_eq!(
            parse_time_span("1.01:00:00").unwrap(),
            Duration::from_secs(90_000)
        );
        assert_eq!(
            parse_time_span("00:00:01.5").unwrap(),
            Duration::from_millis(1_500)
        );
        assert_eq!(
            parse_time_span("2.00:00:05.1234567").unwrap(),
            Duration::new(2 * 86_400 + 5, 123_456_700)
        );
        for text in [
            "",
            "1:2",
            "00:60:00",
            "24:00:00",
            "00:00:00.12345678",
            "x.00:00:00",
        ] {
            assert!(parse_time_span(text).is_err(), "{text}");
        }
        assert!(matches!(
            parse_time_span("-00:00:01"),
            Err(Error::InvalidArgument { message, .. }) if message.contains("negative")
        ));
    }
}
