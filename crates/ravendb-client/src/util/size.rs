//! Port of `Raven.Client/Util/Size.cs`.

use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};

const KB: f64 = 1024.0;
const MB: f64 = 1024.0 * 1024.0;
const GB: f64 = 1024.0 * 1024.0 * 1024.0;

/// A size in bytes, as the server reports sizes (`{"SizeInBytes":…,"HumaneSize":…}`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct Size {
    /// Port of `SizeInBytes`.
    #[serde(default)]
    pub size_in_bytes: i64,
}

impl Size {
    /// A size of `size_in_bytes`.
    pub fn new(size_in_bytes: i64) -> Self {
        Self { size_in_bytes }
    }

    /// Port of `HumaneSize`: `0 Bytes`, `1,000 Bytes`, `37.6 MBytes`, …
    pub fn humane_size(&self) -> String {
        Self::humane(self.size_in_bytes)
    }

    /// Port of `Size.Humane`.
    pub fn humane(size: i64) -> String {
        let abs = size.unsigned_abs() as f64;
        if size == 0 {
            return "0 Bytes".to_owned();
        }
        let value = size as f64;
        if abs > GB {
            return format!("{} GBytes", group_decimal(value / GB));
        }
        if abs > MB {
            return format!("{} MBytes", group_decimal(value / MB));
        }
        if abs > KB {
            return format!("{} KBytes", group_decimal(value / KB));
        }
        format!("{} Bytes", group_integer(size))
    }
}

/// .NET's `{0:#,#.##}`: thousands separators and at most two decimals.
fn group_decimal(value: f64) -> String {
    let text = format!("{:.2}", value.abs());
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let fraction = fraction.trim_end_matches('0');
    let whole: i64 = whole.parse().unwrap_or_default();
    let mut out = String::new();
    if value < 0.0 {
        out.push('-');
    }
    if whole != 0 {
        out.push_str(&group_integer(whole));
    }
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

/// .NET's `{0:#,#0}`.
fn group_integer(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    if value < 0 {
        out.push('-');
    }
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

impl Serialize for Size {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("Size", 2)?;
        state.serialize_field("SizeInBytes", &self.size_in_bytes)?;
        state.serialize_field("HumaneSize", &self.humane_size())?;
        state.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn humane_sizes_match_dotnet() {
        assert_eq!(Size::humane(0), "0 Bytes");
        assert_eq!(Size::humane(1000), "1,000 Bytes");
        assert_eq!(Size::humane(1024), "1,024 Bytes");
        assert_eq!(Size::humane(1536), "1.5 KBytes");
        // The values the server reported for the captured statistics.
        assert_eq!(Size::humane(39_428_096), "37.6 MBytes");
        assert_eq!(Size::humane(67_436_544), "64.31 MBytes");
        assert_eq!(Size::humane(5 * 1024 * 1024 * 1024), "5 GBytes");
        assert_eq!(Size::humane(-2048 * 1024), "-2 MBytes");
        let size: Size =
            serde_json::from_str(r#"{"HumaneSize":"37.6 MBytes","SizeInBytes":39428096}"#).unwrap();
        assert_eq!(size, Size::new(39_428_096));
        assert_eq!(
            serde_json::to_string(&size).unwrap(),
            r#"{"SizeInBytes":39428096,"HumaneSize":"37.6 MBytes"}"#
        );
    }
}
