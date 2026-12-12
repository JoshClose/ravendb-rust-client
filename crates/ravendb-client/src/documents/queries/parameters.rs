//! Query parameter values, with the .NET type each one stands for.
//!
//! C# keeps query parameters as boxed objects (`Parameters`, a `Dictionary<string, object>`),
//! and `HashCalculator` writes each one according to its runtime type: an `int` as 4 bytes,
//! a `long` as 8, a `double` as its round-trip string, and so on. A [`ParameterValue`] keeps
//! the same distinction for values that come from `impl Serialize`: serde tells the
//! serializer whether it got an `i32` or an `i64`, so the query hash matches C#'s for the
//! same values. The JSON sent to the server is the value's [`serde_json::Value`].

use crate::exceptions::{Error, Result};
use serde::Serialize;
use serde::ser;
use serde_json::Value;

/// A query parameter value and the .NET type it maps to.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ParameterValue {
    /// `null`.
    Null,
    /// `bool`.
    Bool(bool),
    /// `sbyte`.
    I8(i8),
    /// `short`.
    I16(i16),
    /// `int`.
    I32(i32),
    /// `long`.
    I64(i64),
    /// `byte`.
    U8(u8),
    /// `ushort`.
    U16(u16),
    /// `uint`.
    U32(u32),
    /// `ulong`.
    U64(u64),
    /// `float`.
    F32(f32),
    /// `double`.
    F64(f64),
    /// `decimal` (C#'s boost and fuzzy factors), held as a double.
    Decimal(f64),
    /// `char`.
    Char(char),
    /// `string`.
    String(String),
    /// An `IEnumerable` (arrays, lists, tuples).
    Seq(Vec<ParameterValue>),
    /// A `byte[]` (inside a vector search's embeddings): serialized as Base64, hashed as its
    /// bytes.
    Bytes(Vec<u8>),
    /// A `RavenVector<T>` (RavenDB 7.2): serialized as `{"@vector": [...]}`, hashed as the
    /// sequence of its values (it is an `IEnumerable<T>`).
    Vector(Vec<ParameterValue>),
    /// Anything else: an object C# serializes with the conventions (structs, maps, options).
    Complex(Value),
}

impl ParameterValue {
    /// The JSON the server receives.
    pub(crate) fn to_json(&self) -> Value {
        match self {
            ParameterValue::Null => Value::Null,
            ParameterValue::Bool(b) => Value::Bool(*b),
            ParameterValue::I8(n) => Value::from(*n),
            ParameterValue::I16(n) => Value::from(*n),
            ParameterValue::I32(n) => Value::from(*n),
            ParameterValue::I64(n) => Value::from(*n),
            ParameterValue::U8(n) => Value::from(*n),
            ParameterValue::U16(n) => Value::from(*n),
            ParameterValue::U32(n) => Value::from(*n),
            ParameterValue::U64(n) => Value::from(*n),
            ParameterValue::F32(n) => float_json(f64::from(*n)),
            ParameterValue::F64(n) | ParameterValue::Decimal(n) => float_json(*n),
            ParameterValue::Char(c) => Value::String(c.to_string()),
            ParameterValue::String(s) => Value::String(s.clone()),
            ParameterValue::Seq(items) => Value::Array(items.iter().map(Self::to_json).collect()),
            ParameterValue::Bytes(bytes) => {
                Value::String(crate::server_wide::support::base64_encode(bytes))
            }
            ParameterValue::Vector(items) => serde_json::json!({
                crate::documents::raven_vector::VECTOR_PROPERTY_NAME:
                    items.iter().map(Self::to_json).collect::<Vec<_>>()
            }),
            ParameterValue::Complex(value) => value.clone(),
        }
    }

    /// The value as it would be typed from JSON alone: integers that fit an `int` are
    /// `int`s, larger ones `long`s (used when a parameter was set as raw JSON).
    pub(crate) fn from_json(value: &Value) -> Self {
        match value {
            Value::Null => ParameterValue::Null,
            Value::Bool(b) => ParameterValue::Bool(*b),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    match i32::try_from(i) {
                        Ok(i) => ParameterValue::I32(i),
                        Err(_) => ParameterValue::I64(i),
                    }
                } else if let Some(u) = n.as_u64() {
                    ParameterValue::U64(u)
                } else {
                    ParameterValue::F64(n.as_f64().unwrap_or_default())
                }
            }
            Value::String(s) => ParameterValue::String(s.clone()),
            Value::Array(items) => ParameterValue::Seq(items.iter().map(Self::from_json).collect()),
            Value::Object(_) => ParameterValue::Complex(value.clone()),
        }
    }

    /// Whether this is `null` (C#'s `value == null`).
    pub(crate) fn is_null(&self) -> bool {
        matches!(self, ParameterValue::Null)
    }

    /// Port of `UnpackEnumerable`: nested sequences flattened (strings are not sequences).
    pub(crate) fn unpack(self, into: &mut Vec<ParameterValue>) {
        match self {
            ParameterValue::Seq(items) => {
                for item in items {
                    item.unpack(into);
                }
            }
            other => into.push(other),
        }
    }
}

fn float_json(value: f64) -> Value {
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}

impl From<&str> for ParameterValue {
    fn from(value: &str) -> Self {
        ParameterValue::String(value.to_owned())
    }
}

impl From<String> for ParameterValue {
    fn from(value: String) -> Self {
        ParameterValue::String(value)
    }
}

impl From<i64> for ParameterValue {
    fn from(value: i64) -> Self {
        ParameterValue::I64(value)
    }
}

impl From<f64> for ParameterValue {
    fn from(value: f64) -> Self {
        ParameterValue::F64(value)
    }
}

/// Serializes a value into a [`ParameterValue`].
pub(crate) fn to_parameter<V: Serialize + ?Sized>(value: &V) -> Result<ParameterValue> {
    value
        .serialize(ParameterSerializer)
        .map_err(|e| Error::serialization("a query parameter", e))
}

/// The serde serializer behind [`to_parameter`].
struct ParameterSerializer;

type JsonSer = serde_json::value::Serializer;

impl ser::Serializer for ParameterSerializer {
    type Ok = ParameterValue;
    type Error = serde_json::Error;
    type SerializeSeq = SeqCollector;
    type SerializeTuple = SeqCollector;
    type SerializeTupleStruct = SeqCollector;
    type SerializeTupleVariant = Complex<<JsonSer as ser::Serializer>::SerializeTupleVariant>;
    type SerializeMap = Complex<<JsonSer as ser::Serializer>::SerializeMap>;
    type SerializeStruct = Complex<<JsonSer as ser::Serializer>::SerializeStruct>;
    type SerializeStructVariant = Complex<<JsonSer as ser::Serializer>::SerializeStructVariant>;

    fn serialize_bool(self, v: bool) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::Bool(v))
    }

    fn serialize_i8(self, v: i8) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::I8(v))
    }

    fn serialize_i16(self, v: i16) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::I16(v))
    }

    fn serialize_i32(self, v: i32) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::I32(v))
    }

    fn serialize_i64(self, v: i64) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::I64(v))
    }

    fn serialize_u8(self, v: u8) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::U8(v))
    }

    fn serialize_u16(self, v: u16) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::U16(v))
    }

    fn serialize_u32(self, v: u32) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::U32(v))
    }

    fn serialize_u64(self, v: u64) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::U64(v))
    }

    fn serialize_f32(self, v: f32) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::F32(v))
    }

    fn serialize_f64(self, v: f64) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::F64(v))
    }

    fn serialize_char(self, v: char) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::Char(v))
    }

    fn serialize_str(self, v: &str) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::String(v.to_owned()))
    }

    fn serialize_bytes(self, v: &[u8]) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::Seq(
            v.iter().map(|b| ParameterValue::U8(*b)).collect(),
        ))
    }

    fn serialize_none(self) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::Null)
    }

    fn serialize_some<T: ?Sized + Serialize>(
        self,
        value: &T,
    ) -> std::result::Result<ParameterValue, Self::Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::Null)
    }

    fn serialize_unit_struct(
        self,
        _name: &'static str,
    ) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::Null)
    }

    /// C# writes an enum's name (`Enum.ToString()`), as serde does for unit variants.
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::String(variant.to_owned()))
    }

    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        value: &T,
    ) -> std::result::Result<ParameterValue, Self::Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        value: &T,
    ) -> std::result::Result<ParameterValue, Self::Error> {
        ser::Serializer::serialize_newtype_variant(
            serde_json::value::Serializer,
            name,
            variant_index,
            variant,
            value,
        )
        .map(ParameterValue::Complex)
    }

    fn serialize_seq(self, len: Option<usize>) -> std::result::Result<SeqCollector, Self::Error> {
        Ok(SeqCollector(Vec::with_capacity(len.unwrap_or_default())))
    }

    fn serialize_tuple(self, len: usize) -> std::result::Result<SeqCollector, Self::Error> {
        Ok(SeqCollector(Vec::with_capacity(len)))
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> std::result::Result<SeqCollector, Self::Error> {
        Ok(SeqCollector(Vec::with_capacity(len)))
    }

    fn serialize_tuple_variant(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> std::result::Result<Self::SerializeTupleVariant, Self::Error> {
        ser::Serializer::serialize_tuple_variant(
            serde_json::value::Serializer,
            name,
            variant_index,
            variant,
            len,
        )
        .map(Complex)
    }

    fn serialize_map(
        self,
        len: Option<usize>,
    ) -> std::result::Result<Self::SerializeMap, Self::Error> {
        ser::Serializer::serialize_map(serde_json::value::Serializer, len).map(Complex)
    }

    fn serialize_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> std::result::Result<Self::SerializeStruct, Self::Error> {
        ser::Serializer::serialize_struct(serde_json::value::Serializer, name, len).map(Complex)
    }

    fn serialize_struct_variant(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> std::result::Result<Self::SerializeStructVariant, Self::Error> {
        ser::Serializer::serialize_struct_variant(
            serde_json::value::Serializer,
            name,
            variant_index,
            variant,
            len,
        )
        .map(Complex)
    }
}

/// Collects the items of a sequence.
struct SeqCollector(Vec<ParameterValue>);

impl ser::SerializeSeq for SeqCollector {
    type Ok = ParameterValue;
    type Error = serde_json::Error;

    fn serialize_element<T: ?Sized + Serialize>(
        &mut self,
        value: &T,
    ) -> std::result::Result<(), Self::Error> {
        self.0.push(value.serialize(ParameterSerializer)?);
        Ok(())
    }

    fn end(self) -> std::result::Result<ParameterValue, Self::Error> {
        Ok(ParameterValue::Seq(self.0))
    }
}

impl ser::SerializeTuple for SeqCollector {
    type Ok = ParameterValue;
    type Error = serde_json::Error;

    fn serialize_element<T: ?Sized + Serialize>(
        &mut self,
        value: &T,
    ) -> std::result::Result<(), Self::Error> {
        ser::SerializeSeq::serialize_element(self, value)
    }

    fn end(self) -> std::result::Result<ParameterValue, Self::Error> {
        ser::SerializeSeq::end(self)
    }
}

impl ser::SerializeTupleStruct for SeqCollector {
    type Ok = ParameterValue;
    type Error = serde_json::Error;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        value: &T,
    ) -> std::result::Result<(), Self::Error> {
        ser::SerializeSeq::serialize_element(self, value)
    }

    fn end(self) -> std::result::Result<ParameterValue, Self::Error> {
        ser::SerializeSeq::end(self)
    }
}

/// serde_json's serializer for a complex value, wrapped to return a [`ParameterValue`].
struct Complex<S>(S);

impl<S: ser::SerializeTupleVariant<Ok = Value, Error = serde_json::Error>>
    ser::SerializeTupleVariant for Complex<S>
{
    type Ok = ParameterValue;
    type Error = serde_json::Error;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        value: &T,
    ) -> std::result::Result<(), Self::Error> {
        self.0.serialize_field(value)
    }

    fn end(self) -> std::result::Result<ParameterValue, Self::Error> {
        self.0.end().map(ParameterValue::Complex)
    }
}

impl<S: ser::SerializeMap<Ok = Value, Error = serde_json::Error>> ser::SerializeMap for Complex<S> {
    type Ok = ParameterValue;
    type Error = serde_json::Error;

    fn serialize_key<T: ?Sized + Serialize>(
        &mut self,
        key: &T,
    ) -> std::result::Result<(), Self::Error> {
        self.0.serialize_key(key)
    }

    fn serialize_value<T: ?Sized + Serialize>(
        &mut self,
        value: &T,
    ) -> std::result::Result<(), Self::Error> {
        self.0.serialize_value(value)
    }

    fn end(self) -> std::result::Result<ParameterValue, Self::Error> {
        self.0.end().map(ParameterValue::Complex)
    }
}

impl<S: ser::SerializeStruct<Ok = Value, Error = serde_json::Error>> ser::SerializeStruct
    for Complex<S>
{
    type Ok = ParameterValue;
    type Error = serde_json::Error;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> std::result::Result<(), Self::Error> {
        self.0.serialize_field(key, value)
    }

    fn end(self) -> std::result::Result<ParameterValue, Self::Error> {
        self.0.end().map(ParameterValue::Complex)
    }
}

impl<S: ser::SerializeStructVariant<Ok = Value, Error = serde_json::Error>>
    ser::SerializeStructVariant for Complex<S>
{
    type Ok = ParameterValue;
    type Error = serde_json::Error;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> std::result::Result<(), Self::Error> {
        self.0.serialize_field(key, value)
    }

    fn end(self) -> std::result::Result<ParameterValue, Self::Error> {
        self.0.end().map(ParameterValue::Complex)
    }
}

/// Formats a double as .NET's `double.ToString("R")` (and `ToString()` since .NET Core 3.0):
/// the shortest string that round-trips, in fixed notation for decimal exponents from -5 to
/// 14 and as `1.5E+15` otherwise.
pub(crate) fn dotnet_double(value: f64) -> String {
    dotnet_float(value, 15)
}

/// Formats a float as .NET's `float.ToString("R")`: like [`dotnet_double`], switching to
/// exponent notation from 1E+07.
pub(crate) fn dotnet_single(value: f32) -> String {
    if value.is_nan() || value.is_infinite() {
        return dotnet_float(f64::from(value), 7);
    }
    // The shortest digits of the f32 itself, not of its f64 widening.
    let scientific = format!("{value:e}");
    format_scientific(&scientific, 7)
}

fn dotnet_float(value: f64, precision: i32) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 {
            "Infinity".to_owned()
        } else {
            "-Infinity".to_owned()
        };
    }
    format_scientific(&format!("{value:e}"), precision)
}

/// Turns Rust's shortest scientific form (`-1.25e-7`) into .NET's general format.
fn format_scientific(scientific: &str, precision: i32) -> String {
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or_default();
    let (negative, mantissa) = match mantissa.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, mantissa),
    };
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    if digits == "0" {
        out.push('0');
        return out;
    }
    if exponent >= precision || exponent <= -5 {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('E');
        out.push(if exponent < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", exponent.unsigned_abs()));
    } else if exponent < 0 {
        out.push_str("0.");
        for _ in 0..(-exponent - 1) {
            out.push('0');
        }
        out.push_str(digits);
    } else {
        let integer_len = usize::try_from(exponent).unwrap_or_default() + 1;
        if digits.len() <= integer_len {
            out.push_str(digits);
            for _ in digits.len()..integer_len {
                out.push('0');
            }
        } else {
            out.push_str(&digits[..integer_len]);
            out.push('.');
            out.push_str(&digits[integer_len..]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Serialize)]
    enum Status {
        Active,
    }

    #[derive(Serialize)]
    struct Point {
        x: i32,
    }

    #[test]
    fn values_keep_their_dotnet_types() {
        assert_eq!(to_parameter(&5i32).unwrap(), ParameterValue::I32(5));
        assert_eq!(to_parameter(&5i64).unwrap(), ParameterValue::I64(5));
        assert_eq!(to_parameter(&5u8).unwrap(), ParameterValue::U8(5));
        assert_eq!(
            to_parameter("a").unwrap(),
            ParameterValue::String("a".into())
        );
        assert_eq!(to_parameter(&None::<i32>).unwrap(), ParameterValue::Null);
        assert_eq!(to_parameter(&Some(1.5)).unwrap(), ParameterValue::F64(1.5));
        assert_eq!(
            to_parameter(&Status::Active).unwrap(),
            ParameterValue::String("Active".into())
        );
        assert_eq!(
            to_parameter(&vec![1, 2]).unwrap(),
            ParameterValue::Seq(vec![ParameterValue::I32(1), ParameterValue::I32(2)])
        );
        assert_eq!(
            to_parameter(&Point { x: 1 }).unwrap(),
            ParameterValue::Complex(json!({ "x": 1 }))
        );
        assert_eq!(
            to_parameter(&Point { x: 1 }).unwrap().to_json(),
            json!({ "x": 1 })
        );
        assert_eq!(ParameterValue::from_json(&json!(3)), ParameterValue::I32(3));
        assert_eq!(
            ParameterValue::from_json(&json!(3_000_000_000_i64)),
            ParameterValue::I64(3_000_000_000)
        );
    }

    #[test]
    fn doubles_format_like_dotnet() {
        assert_eq!(dotnet_double(1.0), "1");
        assert_eq!(dotnet_double(1.5), "1.5");
        assert_eq!(dotnet_double(-0.25), "-0.25");
        assert_eq!(dotnet_double(0.0001), "0.0001");
        assert_eq!(dotnet_double(0.00001), "1E-05");
        assert_eq!(dotnet_double(1e14), "100000000000000");
        assert_eq!(dotnet_double(1e15), "1E+15");
        assert_eq!(
            dotnet_double(123456789012345678.0),
            "1.2345678901234568E+17"
        );
        assert_eq!(dotnet_double(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(dotnet_double(0.0), "0");
        assert_eq!(dotnet_double(f64::NAN), "NaN");
        assert_eq!(dotnet_single(1.5), "1.5");
        assert_eq!(dotnet_single(1e7), "1E+07");
        assert_eq!(dotnet_single(0.1), "0.1");
    }
}
