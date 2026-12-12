//! .NET's invariant-culture casing, which collection names and document-id prefixes depend on.
//!
//! .NET maps case one UTF-16 code unit (or surrogate pair) at a time and never changes a
//! string's length, while Rust's `char::to_lowercase` and `to_uppercase` may return several
//! characters. These helpers keep a character whenever .NET would, so the conventions build
//! the same names as the C# client. `tests/fixtures/conventions/` holds the C# results they
//! are checked against.

/// .NET's `char.ToLowerInvariant`, applied to a whole character.
///
/// The only character whose Unicode lowercase is longer than one character is U+0130 (capital
/// I with dot above); .NET leaves it as it is.
pub(crate) fn to_lower_invariant(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(lower), None) => lower,
        _ => c,
    }
}

/// .NET's `string.ToLowerInvariant`.
pub(crate) fn str_to_lower_invariant(s: &str) -> String {
    s.chars().map(to_lower_invariant).collect()
}

/// .NET's `char.ToUpperInvariant` for a character of the Basic Multilingual Plane.
///
/// .NET uses the simple uppercase mapping and leaves U+0131 (dotless i) alone. Rust returns the
/// full mapping, which differs from the simple one only where it is longer than one character:
/// .NET keeps the character then, except for the Greek letters with ypogegrammeni, whose simple
/// uppercase is the matching letter with prosgegrammeni.
pub(crate) fn to_upper_invariant(c: char) -> char {
    match c {
        '\u{0131}' => c,
        '\u{1F80}'..='\u{1F87}' | '\u{1F90}'..='\u{1F97}' | '\u{1FA0}'..='\u{1FA7}' => {
            char::from_u32(c as u32 + 8).unwrap_or(c)
        }
        '\u{1FB3}' => '\u{1FBC}',
        '\u{1FC3}' => '\u{1FCC}',
        '\u{1FF3}' => '\u{1FFC}',
        _ => {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(upper), None) => upper,
                _ => c,
            }
        }
    }
}

/// .NET's `char.IsUpper` over the UTF-16 code units of a character: true only for letters of
/// the general category `Lu` in the Basic Multilingual Plane.
///
/// Rust's `is_uppercase` also counts `Other_Uppercase` (Roman numerals and circled letters),
/// which are not letters; a character outside the BMP is a surrogate pair to .NET, and neither
/// surrogate is upper case.
pub(crate) fn is_upper(c: char) -> bool {
    c.is_uppercase()
        && (c as u32) <= 0xFFFF
        && !matches!(c, '\u{2160}'..='\u{216F}' | '\u{24B6}'..='\u{24CF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowercasing_keeps_the_length() {
        assert_eq!(to_lower_invariant('A'), 'a');
        assert_eq!(to_lower_invariant('\u{0130}'), '\u{0130}');
        assert_eq!(to_lower_invariant('\u{212A}'), 'k');
        assert_eq!(to_lower_invariant('\u{03A3}'), '\u{03C3}');
        assert_eq!(to_lower_invariant('\u{10400}'), '\u{10428}');
        assert_eq!(str_to_lower_invariant("X\u{1E9E}"), "x\u{DF}");
    }

    #[test]
    fn uppercasing_uses_the_simple_mapping() {
        assert_eq!(to_upper_invariant('a'), 'A');
        assert_eq!(to_upper_invariant('\u{0131}'), '\u{0131}');
        assert_eq!(to_upper_invariant('\u{017F}'), 'S');
        assert_eq!(to_upper_invariant('\u{DF}'), '\u{DF}');
        assert_eq!(to_upper_invariant('\u{1F80}'), '\u{1F88}');
        assert_eq!(to_upper_invariant('\u{1F88}'), '\u{1F88}');
        assert_eq!(to_upper_invariant('\u{1FB3}'), '\u{1FBC}');
        assert_eq!(to_upper_invariant('\u{01C5}'), '\u{01C4}');
    }

    #[test]
    fn only_bmp_capital_letters_are_upper() {
        assert!(is_upper('A'));
        assert!(is_upper('\u{0130}'));
        assert!(!is_upper('\u{01C5}'));
        assert!(!is_upper('\u{2163}'));
        assert!(!is_upper('\u{24B6}'));
        assert!(!is_upper('\u{1D400}'));
        assert!(!is_upper('\u{10400}'));
    }
}
