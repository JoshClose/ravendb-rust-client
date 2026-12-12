//! The serialized field names of a type, read from its `Deserialize` implementation: the
//! Rust stand-in for the reflection behind C#'s `SelectFields<TProjection>()`.

use serde::de::{self, Deserialize, Visitor};
use std::fmt;

#[derive(Debug)]
struct Stop;

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("field names collected")
    }
}

impl std::error::Error for Stop {}

impl de::Error for Stop {
    fn custom<T: fmt::Display>(_msg: T) -> Self {
        Stop
    }
}

struct FieldNames<'a>(&'a mut Option<&'static [&'static str]>);

impl<'de> de::Deserializer<'de> for FieldNames<'_> {
    type Error = Stop;

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Stop> {
        Err(Stop)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        _visitor: V,
    ) -> Result<V::Value, Stop> {
        *self.0 = Some(fields);
        Err(Stop)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map enum identifier ignored_any
    }
}

/// The serialized names of the fields of `T`, if it deserializes as a struct with named
/// fields (`#[derive(Deserialize)]` on a struct; `#[serde(flatten)]` hides them).
pub(crate) fn field_names_of<'de, T: Deserialize<'de>>() -> Option<&'static [&'static str]> {
    let mut fields = None;
    let _ = T::deserialize(FieldNames(&mut fields));
    fields.filter(|fields| !fields.is_empty())
}

#[cfg(test)]
mod tests {
    use super::field_names_of;
    use serde::Deserialize;

    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    #[allow(dead_code)]
    struct NameAndCity {
        name: String,
        #[serde(rename = "Town")]
        city: Option<String>,
    }

    #[test]
    fn reads_the_serialized_names() {
        assert_eq!(field_names_of::<NameAndCity>(), Some(&["Name", "Town"][..]));
        assert_eq!(field_names_of::<String>(), None);
        assert_eq!(field_names_of::<serde_json::Value>(), None);
    }
}
