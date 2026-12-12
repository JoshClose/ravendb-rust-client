//! Small helpers shared by the commands of the `server_wide` module.

use crate::exceptions::{Error, Result};
use serde::de::DeserializeOwned;

/// Reads a JSON response that must be present (C#'s `if (response == null)
/// ThrowInvalidResponse(); Result = …`).
pub(crate) fn parse<T: DeserializeOwned>(response: Option<&[u8]>, what: &str) -> Result<T> {
    let Some(response) = response else {
        return Err(Error::invalid_response());
    };
    serde_json::from_slice(response).map_err(|e| Error::deserialization(what, e))
}

/// Reads a JSON response that may be missing (C#'s `if (response == null) return;`).
pub(crate) fn parse_optional<T: DeserializeOwned>(
    response: Option<&[u8]>,
    what: &str,
) -> Result<Option<T>> {
    response
        .map(|response| {
            serde_json::from_slice(response).map_err(|e| Error::deserialization(what, e))
        })
        .transpose()
}

/// C#'s `bool.ToString()` in URLs: `True` or `False`.
pub(crate) fn dotnet_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

/// Port of `Convert.ToBase64String`: standard alphabet, with padding.
pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> shift) & 0x3f) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Serializes a list of pairs as a JSON object in list order, as C# writes a
/// `Dictionary<string, T>` (in insertion order).
pub(crate) mod ordered_map {
    use serde::ser::SerializeMap;
    use serde::{Serialize, Serializer};

    pub(crate) fn serialize<S, V>(pairs: &[(String, V)], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
        V: Serialize,
    {
        let mut map = serializer.serialize_map(Some(pairs.len()))?;
        for (key, value) in pairs {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

/// Reads an optional JSON object with integer keys (`Dictionary<int, T>` in C#) into a
/// `BTreeMap<i32, V>`. serde_json parses integer keys itself, but not when the object is
/// buffered first (inside a `#[serde(flatten)]` struct such as `DatabaseRecordWithEtag`).
pub(crate) mod int_keys {
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer};
    use std::collections::BTreeMap;

    pub(crate) fn deserialize<'de, D, V>(
        deserializer: D,
    ) -> Result<Option<BTreeMap<i32, V>>, D::Error>
    where
        D: Deserializer<'de>,
        V: Deserialize<'de>,
    {
        let Some(map) = Option::<BTreeMap<String, V>>::deserialize(deserializer)? else {
            return Ok(None);
        };
        map.into_iter()
            .map(|(key, value)| {
                key.parse::<i32>()
                    .map(|key| (key, value))
                    .map_err(|_| D::Error::custom(format!("invalid integer key '{key}'")))
            })
            .collect::<Result<_, _>>()
            .map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_base64_like_dotnet() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(&[1, 2, 3, 250]), "AQID+g==");
        assert_eq!(base64_encode(&[9]), "CQ==");
        assert_eq!(base64_encode(b"users/"), "dXNlcnMv");
        assert_eq!(base64_encode(b"ab"), "YWI=");
        assert_eq!(base64_encode(b"abc"), "YWJj");
    }

    #[test]
    fn reads_integer_keys_inside_flattened_structs() {
        #[derive(serde::Deserialize)]
        struct Inner {
            #[serde(default, deserialize_with = "int_keys::deserialize")]
            map: Option<std::collections::BTreeMap<i32, String>>,
        }
        #[derive(serde::Deserialize)]
        struct Outer {
            #[serde(flatten)]
            inner: Inner,
        }
        let outer: Outer = serde_json::from_str(r#"{"map":{"2":"b","10":"a"}}"#).unwrap();
        let map = outer.inner.map.unwrap();
        assert_eq!(map.keys().copied().collect::<Vec<_>>(), [2, 10]);
        let outer: Outer = serde_json::from_str(r#"{"map":null}"#).unwrap();
        assert!(outer.inner.map.is_none());
        assert!(serde_json::from_str::<Outer>(r#"{"map":{"x":"a"}}"#).is_err());
    }

    #[test]
    fn ordered_maps_keep_their_order() {
        #[derive(serde::Serialize)]
        struct Holder {
            #[serde(with = "ordered_map")]
            map: Vec<(String, i32)>,
        }
        let holder = Holder {
            map: vec![("b".to_owned(), 1), ("a".to_owned(), 2)],
        };
        let json = serde_json::to_string(&holder).unwrap();
        assert_eq!(json, r#"{"map":{"b":1,"a":2}}"#);
    }

    #[test]
    fn parses_responses() {
        assert!(parse::<i32>(None, "x").is_err());
        assert_eq!(parse::<i32>(Some(b"5"), "x").unwrap(), 5);
        assert_eq!(parse_optional::<i32>(None, "x").unwrap(), None);
        assert!(parse_optional::<i32>(Some(b"{"), "x").is_err());
        assert_eq!(dotnet_bool(true), "True");
    }
}
