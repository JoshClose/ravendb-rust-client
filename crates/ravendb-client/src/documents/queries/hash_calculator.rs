//! Port of `Raven.Client/Documents/Queries/HashCalculator.cs`: the `queryHash` a query
//! sends, which keys the HTTP cache.

use super::parameters::{ParameterValue, dotnet_double, dotnet_single};
use xxhash_rust::xxh64::xxh64;

/// Port of `HashCalculator`: writes values to a buffer the way C# does (UTF-16 strings,
/// little-endian integers, `1`/`2` for booleans), then hashes it with XXHash64.
#[derive(Debug, Default)]
pub(crate) struct HashCalculator {
    buffer: Vec<u8>,
}

impl HashCalculator {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Port of `GetHash`.
    pub(crate) fn hash(&self) -> u64 {
        xxh64(&self.buffer, 0)
    }

    /// Port of `Write(string)`: UTF-16 code units, little-endian.
    pub(crate) fn write_str(&mut self, s: &str) {
        for unit in s.encode_utf16() {
            self.buffer.extend_from_slice(&unit.to_le_bytes());
        }
    }

    /// Port of `Write(bool)`.
    pub(crate) fn write_bool(&mut self, b: bool) {
        self.buffer.push(if b { 1 } else { 2 });
    }

    /// Port of `Write(int)`.
    pub(crate) fn write_i32(&mut self, i: i32) {
        self.buffer.extend_from_slice(&i.to_le_bytes());
    }

    /// Port of `Write(long)`.
    pub(crate) fn write_i64(&mut self, l: i64) {
        self.buffer.extend_from_slice(&l.to_le_bytes());
    }

    /// Port of `Write(long?)`.
    pub(crate) fn write_opt_i64(&mut self, l: Option<i64>) {
        match l {
            Some(l) => self.write_i64(l),
            None => self.write_str("null-long"),
        }
    }

    /// Port of `Write(Parameters, …)`.
    pub(crate) fn write_parameters<'a, I>(&mut self, parameters: Option<I>)
    where
        I: ExactSizeIterator<Item = (&'a str, ParameterValue)>,
    {
        let Some(parameters) = parameters else {
            self.write_str("null-params");
            return;
        };
        self.write_i32(i32::try_from(parameters.len()).unwrap_or(i32::MAX));
        for (name, value) in parameters {
            self.write_str(name);
            self.write_parameter_value(&value);
        }
    }

    /// Port of `WriteParameterValue`.
    ///
    /// A complex value (an object C# serializes with the conventions) is hashed from its
    /// JSON text, where C# hashes its blittable bytes, so its hash differs from C#'s. The
    /// hash only keys the HTTP cache, so this has no other effect.
    fn write_parameter_value(&mut self, value: &ParameterValue) {
        match value {
            ParameterValue::String(s) => self.write_str(s),
            ParameterValue::Char(c) => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    self.buffer.extend_from_slice(&unit.to_le_bytes());
                }
            }
            ParameterValue::I64(l) => self.write_i64(*l),
            ParameterValue::U64(ul) => self.buffer.extend_from_slice(&ul.to_le_bytes()),
            ParameterValue::I32(i) => self.write_i32(*i),
            ParameterValue::U32(ui) => self.buffer.extend_from_slice(&ui.to_le_bytes()),
            ParameterValue::I16(sh) => self.buffer.extend_from_slice(&sh.to_le_bytes()),
            ParameterValue::U16(ush) => self.buffer.extend_from_slice(&ush.to_le_bytes()),
            ParameterValue::Bool(b) => self.write_bool(*b),
            ParameterValue::F64(d) => self.write_str(&dotnet_double(*d)),
            ParameterValue::F32(f) => self.write_str(&dotnet_single(*f)),
            ParameterValue::Decimal(d) => self.write_str(&dotnet_decimal(*d)),
            ParameterValue::Null => self.buffer.push(0),
            ParameterValue::U8(b) => self.buffer.push(*b),
            ParameterValue::I8(sb) => self.buffer.extend_from_slice(&sb.to_le_bytes()),
            ParameterValue::Seq(items) | ParameterValue::Vector(items) => {
                for item in items {
                    self.write_parameter_value(item);
                    if let ParameterValue::String(s) = item {
                        self.write_i32(i32::try_from(s.encode_utf16().count()).unwrap_or(i32::MAX));
                    }
                }
                if items.is_empty() {
                    self.write_str("empty-enumerator");
                } else {
                    self.write_i32(i32::try_from(items.len()).unwrap_or(i32::MAX));
                }
            }
            ParameterValue::Bytes(bytes) => {
                // An `IEnumerable` of bytes.
                self.buffer.extend_from_slice(bytes);
                if bytes.is_empty() {
                    self.write_str("empty-enumerator");
                } else {
                    self.write_i32(i32::try_from(bytes.len()).unwrap_or(i32::MAX));
                }
            }
            ParameterValue::Complex(value) => {
                let text = serde_json::json!({ "Value": value }).to_string();
                self.buffer.extend_from_slice(text.as_bytes());
            }
        }
    }
}

/// Formats a number as C#'s `decimal.ToString()` would for the same value: fixed
/// notation, no trailing zeros.
pub(crate) fn dotnet_decimal(value: f64) -> String {
    let text = format!("{value}");
    if text == "-0" { "0".to_owned() } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_values_like_csharp() {
        let mut hasher = HashCalculator::new();
        hasher.write_str("ab");
        hasher.write_bool(true);
        hasher.write_bool(false);
        hasher.write_opt_i64(None);
        assert_eq!(&hasher.buffer[..4], &[b'a', 0, b'b', 0]);
        assert_eq!(&hasher.buffer[4..6], &[1, 2]);
        assert_eq!(hasher.buffer.len(), 6 + "null-long".len() * 2);
        assert_eq!(dotnet_decimal(2.0), "2");
        assert_eq!(dotnet_decimal(0.5), "0.5");
    }
}
