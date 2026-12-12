//! The text a bulk insert writes by hand, as C#'s `BulkInsertOperation` writes it: strings
//! (`WriteString`), .NET ticks and doubles in .NET's round-trip format (`ToString("R")`).

use chrono::{DateTime, Utc};

/// Port of `BulkInsertOperation.WriteString`: writes `input`, escaping a `"` that isn't
/// already preceded by a backslash. Nothing else is escaped, exactly as in C#.
pub(crate) fn write_string(buffer: &mut Vec<u8>, input: &str) {
    let bytes = input.as_bytes();
    for (i, &c) in bytes.iter().enumerate() {
        // `"` and `\` are ASCII, so comparing UTF-8 bytes matches C#'s char comparison.
        if c == b'"' && (i == 0 || bytes[i - 1] != b'\\') {
            buffer.push(b'\\');
        }
        buffer.push(c);
    }
}

/// Seconds between `0001-01-01T00:00:00Z` (the .NET epoch) and the Unix epoch.
const DOTNET_EPOCH_OFFSET_SECONDS: i64 = 62_135_596_800;

/// Port of `DateTime.Ticks` for a UTC timestamp: 100-nanosecond intervals since
/// `0001-01-01T00:00:00Z`.
pub(crate) fn dotnet_ticks(timestamp: &DateTime<Utc>) -> i64 {
    (timestamp.timestamp() + DOTNET_EPOCH_OFFSET_SECONDS) * 10_000_000
        + i64::from(timestamp.timestamp_subsec_nanos() / 100)
}

/// Port of `double.ToString("R", CultureInfo.InvariantCulture)` (.NET Core 3.0 and later):
/// the shortest digits that round-trip, in fixed notation when the decimal exponent is
/// between -5 and 15 (exclusive) and as `d.dddE+XX` otherwise.
pub(crate) fn format_double(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }
    // Rust's `{:e}` prints the shortest round-trip digits: `-1.2345e-7`, `1e20`.
    let scientific = format!("{value:e}");
    let (mantissa, exponent) = scientific
        .split_once('e')
        .unwrap_or((scientific.as_str(), "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let (negative, mantissa) = match mantissa.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, mantissa),
    };
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();

    let mut out = String::with_capacity(digits.len() + 8);
    if negative {
        out.push('-');
    }
    if !(-5 < exponent && exponent < 15) {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('E');
        out.push(if exponent < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", exponent.unsigned_abs()));
    } else if exponent >= 0 {
        let integer_digits = exponent as usize + 1;
        if digits.len() <= integer_digits {
            out.push_str(&digits);
            out.extend(std::iter::repeat_n('0', integer_digits - digits.len()));
        } else {
            out.push_str(&digits[..integer_digits]);
            out.push('.');
            out.push_str(&digits[integer_digits..]);
        }
    } else {
        out.push_str("0.");
        out.extend(std::iter::repeat_n(
            '0',
            exponent.unsigned_abs() as usize - 1,
        ));
        out.push_str(&digits);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn string(input: &str) -> String {
        let mut buffer = Vec::new();
        write_string(&mut buffer, input);
        String::from_utf8(buffer).unwrap()
    }

    #[test]
    fn strings_escape_unescaped_quotes_only() {
        assert_eq!(string("users/1"), "users/1");
        assert_eq!(string(r#"a"b"#), r#"a\"b"#);
        assert_eq!(string(r#""start"#), r#"\"start"#);
        assert_eq!(string(r#"already\"escaped"#), r#"already\"escaped"#);
        assert_eq!(string("naïve/€"), "naïve/€");
    }

    #[test]
    fn ticks_count_from_the_dotnet_epoch() {
        let epoch = Utc.with_ymd_and_hms(1970, 1, 1, 0, 0, 0).unwrap();
        assert_eq!(dotnet_ticks(&epoch), 621_355_968_000_000_000);
        let timestamp = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap()
            + chrono::Duration::nanoseconds(1_234_567_891);
        // new DateTime(2026, 1, 1, 0, 0, 0, DateTimeKind.Utc).Ticks + 12_345_678
        assert_eq!(
            dotnet_ticks(&timestamp),
            639_028_224_000_000_000 + 12_345_678
        );
    }

    #[test]
    fn doubles_use_the_dotnet_round_trip_format() {
        for (value, expected) in [
            (59.0, "59"),
            (0.1, "0.1"),
            (-1.5, "-1.5"),
            (123.456, "123.456"),
            (1e14, "100000000000000"),
            (123_456_789_012_345.0, "123456789012345"),
            (1e15, "1E+15"),
            (1_234_567_890_123_456.0, "1.234567890123456E+15"),
            (1e20, "1E+20"),
            (1.7976931348623157e308, "1.7976931348623157E+308"),
            (0.0001, "0.0001"),
            (0.00012, "0.00012"),
            (0.00001, "1E-05"),
            (1.5e-7, "1.5E-07"),
            (5e-324, "5E-324"),
            (0.0, "0"),
            (-0.0, "-0"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
        ] {
            assert_eq!(format_double(value), expected, "{value:e}");
        }
    }
}
