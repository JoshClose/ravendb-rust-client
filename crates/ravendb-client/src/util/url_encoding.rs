//! URL encoders that match .NET byte for byte.
//!
//! C# commands build query strings with two different encoders, and the server sees the
//! difference, so both are ported:
//!
//! - [`url_encode`]: `System.Net.WebUtility.UrlEncode`, used through `RavenCommand.UrlEncode`
//!   (`Http/RavenCommand.cs`). Space becomes `+`; letters, digits and `-_.!*()` stay as
//!   they are; every other UTF-8 byte becomes `%XX` with uppercase hex.
//! - [`escape_data_string`]: `System.Uri.EscapeDataString` (RFC 3986). Letters, digits and
//!   `-._~` stay as they are; every other UTF-8 byte, space included, becomes `%XX` with
//!   uppercase hex.

use std::borrow::Cow;

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

/// Port of `System.Net.WebUtility.UrlEncode`, which `RavenCommand.UrlEncode` calls.
///
/// ```
/// use ravendb_client::util::url_encode;
///
/// assert_eq!(url_encode("users/1"), "users%2F1");
/// assert_eq!(url_encode("a b"), "a+b");
/// assert_eq!(url_encode("-_.!*()"), "-_.!*()");
/// ```
pub fn url_encode(value: &str) -> Cow<'_, str> {
    encode(
        value,
        |b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'!' | b'*' | b'(' | b')')
        },
        true,
    )
}

/// Port of `System.Uri.EscapeDataString` (RFC 3986 unreserved characters only).
///
/// ```
/// use ravendb_client::util::escape_data_string;
///
/// assert_eq!(escape_data_string("users/1"), "users%2F1");
/// assert_eq!(escape_data_string("a b"), "a%20b");
/// assert_eq!(escape_data_string("~!"), "~%21");
/// ```
pub fn escape_data_string(value: &str) -> Cow<'_, str> {
    encode(
        value,
        |b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'),
        false,
    )
}

fn encode(value: &str, is_safe: impl Fn(u8) -> bool, space_as_plus: bool) -> Cow<'_, str> {
    let needs_encoding = value.bytes().any(|b| !is_safe(b));
    if !needs_encoding {
        return Cow::Borrowed(value);
    }
    let mut out = String::with_capacity(value.len() * 3);
    for b in value.bytes() {
        if is_safe(b) {
            out.push(char::from(b));
        } else if b == b' ' && space_as_plus {
            out.push('+');
        } else {
            out.push('%');
            out.push(char::from(HEX_UPPER[usize::from(b >> 4)]));
            out.push(char::from(HEX_UPPER[usize::from(b & 0x0F)]));
        }
    }
    Cow::Owned(out)
}

/// Port of `System.Uri.UnescapeDataString`: decodes `%XX` sequences that form valid UTF-8 and
/// leaves everything else, `+` included, as it is.
pub fn unescape_data_string(value: &str) -> String {
    if !value.contains('%') {
        return value.to_owned();
    }
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2]))
        {
            decoded.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    match String::from_utf8(decoded) {
        Ok(text) => text,
        // .NET leaves sequences that don't form valid UTF-8 escaped.
        Err(_) => value.to_owned(),
    }
}

fn hex_value(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected values follow the documented behavior of WebUtility.UrlEncode and
    // Uri.EscapeDataString in .NET (Core) 6 and later.

    #[test]
    fn url_encode_keeps_safe_characters() {
        let safe = "abcxyzABCXYZ0123456789-_.!*()";
        assert!(matches!(url_encode(safe), Cow::Borrowed(_)));
        assert_eq!(url_encode(safe), safe);
    }

    #[test]
    fn url_encode_escapes_with_uppercase_hex_and_plus_for_space() {
        assert_eq!(url_encode("users/1-A"), "users%2F1-A");
        assert_eq!(url_encode("a b"), "a+b");
        assert_eq!(url_encode("a+b"), "a%2Bb");
        assert_eq!(url_encode("~'\"#&=?%"), "%7E%27%22%23%26%3D%3F%25");
        assert_eq!(url_encode("users|"), "users%7C");
        assert_eq!(
            url_encode(":;,@$[]{}<>\\^`"),
            "%3A%3B%2C%40%24%5B%5D%7B%7D%3C%3E%5C%5E%60"
        );
        assert_eq!(url_encode("\t\n"), "%09%0A");
    }

    #[test]
    fn url_encode_escapes_utf8_bytes() {
        assert_eq!(url_encode("é"), "%C3%A9");
        assert_eq!(url_encode("users/ü"), "users%2F%C3%BC");
        assert_eq!(url_encode("😀"), "%F0%9F%98%80");
        assert_eq!(url_encode(""), "");
    }

    #[test]
    fn escape_data_string_keeps_unreserved_characters() {
        let safe = "abcXYZ019-._~";
        assert!(matches!(escape_data_string(safe), Cow::Borrowed(_)));
        assert_eq!(escape_data_string(safe), safe);
    }

    #[test]
    fn escape_data_string_escapes_everything_else() {
        assert_eq!(escape_data_string("users/1"), "users%2F1");
        assert_eq!(escape_data_string("a b"), "a%20b");
        assert_eq!(escape_data_string("!*()'"), "%21%2A%28%29%27");
        assert_eq!(escape_data_string("a+b&c=d"), "a%2Bb%26c%3Dd");
        assert_eq!(escape_data_string("é😀"), "%C3%A9%F0%9F%98%80");
    }

    #[test]
    fn unescape_data_string_decodes_percent_sequences_only() {
        assert_eq!(unescape_data_string("db%2Fname"), "db/name");
        assert_eq!(unescape_data_string("a+b"), "a+b");
        assert_eq!(unescape_data_string("%C3%A9"), "é");
        assert_eq!(unescape_data_string("100%"), "100%");
        assert_eq!(unescape_data_string("%zz"), "%zz");
        assert_eq!(unescape_data_string("plain"), "plain");
    }
}
