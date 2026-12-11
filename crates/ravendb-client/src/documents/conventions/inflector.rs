//! Port of `Raven.Client/Documents/Conventions/Inflector.cs` (itself from the Castle Project,
//! Apache 2.0): the English pluralization behind default collection names.
//!
//! The rules are ported one for one, quirks included, because collection names are stored in
//! documents and other clients must agree on them:
//!
//! - Rules are tried from the last added to the first; the first that matches wins, and its
//!   regex replaces every match in the word.
//! - `(matr|vert|ind)ix|ex$` is two alternatives, so `MatrixHelper` becomes `MatricesHelper`
//!   and `Ex` becomes `ices`.
//! - `[m|l]` also matches `|`.
//! - Irregular words are added after the regular rules, so they win; they match at the end of
//!   any word (`Woman` → `Women`, `Human` → `Humen`).
//! - Uncountable words are compared whole, after lowercasing.
//!
//! C# compiles each rule with `RegexOptions.IgnoreCase`. .NET treats only the ASCII letters of
//! these rules as equal to their other case (not U+017F long s, U+212A Kelvin sign or the
//! dotted and dotless i), so the patterns here spell out both ASCII cases instead of using
//! `(?i)`, which follows Unicode case folding. One difference remains: .NET's `$` also matches
//! before a final `\n`, which type names can't contain.

use super::casing::{str_to_lower_invariant, to_upper_invariant};
use regex::Regex;
use std::sync::LazyLock;

struct Rule {
    regex: Regex,
    replacement: &'static str,
}

impl Rule {
    fn new(pattern: &str, replacement: &'static str) -> Rule {
        let pattern = ignore_ascii_case(pattern);
        Rule {
            // The patterns are fixed, so this only fails if one of them is mistyped, which the
            // unit tests catch.
            regex: Regex::new(&pattern).expect("inflector rules are valid regexes"),
            replacement,
        }
    }

    fn apply(&self, word: &str) -> Option<String> {
        self.regex
            .is_match(word)
            .then(|| self.regex.replace_all(word, self.replacement).into_owned())
    }
}

struct Rules {
    plurals: Vec<Rule>,
    singulars: Vec<Rule>,
    uncountables: Vec<&'static str>,
}

/// The rules of `Inflector`'s static constructor, in its order. Replacements use `${1}`
/// where C# writes `$1`, because the regex crate would read `$1ices` as a group named `1ices`.
static RULES: LazyLock<Rules> = LazyLock::new(|| {
    let mut plurals = Vec::new();
    let mut singulars = Vec::new();
    let mut plural = |pattern: &str, replacement| plurals.push(Rule::new(pattern, replacement));
    plural("$", "s");
    plural("s$", "s");
    plural("(ax|test)is$", "${1}es");
    plural("(octop|vir)us$", "${1}i");
    plural("(alias|status)$", "${1}es");
    plural("(bu)s$", "${1}ses");
    plural("(buffal|tomat)o$", "${1}oes");
    plural("([ti])um$", "${1}a");
    plural("sis$", "ses");
    plural("(?:([^f])fe|([lr])f)$", "${1}${2}ves");
    plural("(hive)$", "${1}s");
    plural("([^aeiouy]|qu)y$", "${1}ies");
    plural("(x|ch|ss|sh)$", "${1}es");
    plural("(matr|vert|ind)ix|ex$", "${1}ices");
    plural("([m|l])ouse$", "${1}ice");
    plural("^(ox)$", "${1}en");
    plural("(quiz)$", "${1}zes");

    let mut singular = |pattern: &str, replacement| singulars.push(Rule::new(pattern, replacement));
    singular("s$", "");
    singular("(n)ews$", "${1}ews");
    singular("([ti])a$", "${1}um");
    singular(
        "((a)naly|(b)a|(d)iagno|(p)arenthe|(p)rogno|(s)ynop|(t)he)ses$",
        "${1}${2}sis",
    );
    singular("(^analy)ses$", "${1}sis");
    singular("([^f])ves$", "${1}fe");
    singular("(hive)s$", "${1}");
    singular("(tive)s$", "${1}");
    singular("([lr])ves$", "${1}f");
    singular("([^aeiouy]|qu)ies$", "${1}y");
    singular("(s)eries$", "${1}eries");
    singular("(m)ovies$", "${1}ovie");
    singular("(x|ch|ss|sh)es$", "${1}");
    singular("([m|l])ice$", "${1}ouse");
    singular("(bus)es$", "${1}");
    singular("(o)es$", "${1}");
    singular("(shoe)s$", "${1}");
    singular("(cris|ax|test)es$", "${1}is");
    singular("(octop|vir)i$", "${1}us");
    singular("(alias|status)es$", "${1}");
    singular("^(ox)en", "${1}");
    singular("(vert|ind)ices$", "${1}ex");
    singular("(matr)ices$", "${1}ix");
    singular("(quiz)zes$", "${1}");

    // AddIrregular(singular, plural): "(p)erson$" -> "$1eople" and "(p)eople$" -> "$1erson".
    let irregulars = [
        ("(p)erson$", "${1}eople", "(p)eople$", "${1}erson"),
        ("(m)an$", "${1}en", "(m)en$", "${1}an"),
        ("(c)hild$", "${1}hildren", "(c)hildren$", "${1}hild"),
        ("(s)ex$", "${1}exes", "(s)exes$", "${1}ex"),
        ("(m)ove$", "${1}oves", "(m)oves$", "${1}ove"),
    ];
    for (singular_pattern, to_plural, plural_pattern, to_singular) in irregulars {
        plurals.push(Rule::new(singular_pattern, to_plural));
        singulars.push(Rule::new(plural_pattern, to_singular));
    }

    Rules {
        plurals,
        singulars,
        uncountables: vec![
            "equipment",
            "information",
            "rice",
            "money",
            "species",
            "series",
            "fish",
            "sheep",
        ],
    }
});

/// Rewrites a pattern so each ASCII letter matches either case, as `RegexOptions.IgnoreCase`
/// does in .NET: `s` becomes `[sS]`, and a class such as `[^aeiouy]` gets the other case of
/// its letters (`[^aeiouyAEIOUY]`). The patterns have no escapes.
fn ignore_ascii_case(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() * 3);
    let mut in_class = false;
    let mut class_letters = String::new();
    for c in pattern.chars() {
        if in_class {
            if c == ']' {
                out.push_str(&class_letters);
                class_letters.clear();
                in_class = false;
            } else if c.is_ascii_alphabetic() {
                class_letters.push(swap_ascii_case(c));
            }
            out.push(c);
        } else if c == '[' {
            in_class = true;
            out.push(c);
        } else if c.is_ascii_alphabetic() {
            out.push('[');
            out.push(c);
            out.push(swap_ascii_case(c));
            out.push(']');
        } else {
            out.push(c);
        }
    }
    out
}

fn swap_ascii_case(c: char) -> char {
    if c.is_ascii_lowercase() {
        c.to_ascii_uppercase()
    } else {
        c.to_ascii_lowercase()
    }
}

/// Port of `ApplyRules`. Returns `None` when no rule matches (C# returns `null`), which only
/// happens for singulars: the plural rule `$` matches every word.
fn apply_rules(rules: &[Rule], word: &str) -> Option<String> {
    if RULES
        .uncountables
        .contains(&str_to_lower_invariant(word).as_str())
    {
        return Some(word.to_owned());
    }
    rules.iter().rev().find_map(|rule| rule.apply(word))
}

/// Port of `Inflector.Pluralize`: the plural of a word (`User` → `Users`, `Person` →
/// `People`).
pub(crate) fn pluralize(word: &str) -> String {
    apply_rules(&RULES.plurals, word).unwrap_or_else(|| word.to_owned())
}

/// Port of `Inflector.Singularize`: the singular of a word, or `None` when no rule applies.
#[allow(dead_code)] // C# doesn't use it either; kept for parity with `Inflector.cs`.
pub(crate) fn singularize(word: &str) -> Option<String> {
    apply_rules(&RULES.singulars, word)
}

/// Port of `Inflector.Capitalize`: the first UTF-16 code unit upper-cased and the rest
/// lower-cased, with .NET's invariant casing.
///
/// A character outside the Basic Multilingual Plane is a surrogate pair to C#, which upper-cases
/// neither half, so it stays as it is. C# throws for an empty word; this returns it.
#[allow(dead_code)] // C# doesn't use it either; kept for parity with `Inflector.cs`.
pub(crate) fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let first = if (first as u32) <= 0xFFFF {
        to_upper_invariant(first)
    } else {
        first
    };
    std::iter::once(first)
        .chain(str_to_lower_invariant(chars.as_str()).chars())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Case {
        word: String,
        plural: String,
        singular: Option<String>,
        capitalized: Option<String>,
    }

    /// `tests/fixtures/conventions/inflector.json` holds what RavenDB.Client 6.2.24 returns for
    /// each word (generated by `tools/fixture-generator`).
    #[test]
    fn matches_the_csharp_inflector() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/conventions/inflector.json"
        );
        let cases: Vec<Case> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(cases.len() > 200);
        for case in cases {
            let word = &case.word;
            assert_eq!(pluralize(word), case.plural, "plural of {word:?}");
            assert_eq!(singularize(word), case.singular, "singular of {word:?}");
            if let Some(capitalized) = case.capitalized {
                assert_eq!(capitalize(word), capitalized, "capitalized {word:?}");
            }
        }
    }

    // Port of InflectorTests.ts (ravendb-nodejs-client, MIT): pluralizing a plural is safe.
    #[test]
    fn can_use_pluralize_safely_on_maybe_already_pluralized_words() {
        for (word, expected) in [
            ("User", "Users"),
            ("Users", "Users"),
            ("tanimport", "tanimports"),
            ("tanimports", "tanimports"),
        ] {
            assert_eq!(pluralize(word), expected);
        }
    }

    #[test]
    fn patterns_spell_out_both_ascii_cases() {
        assert_eq!(ignore_ascii_case("s$"), "[sS]$");
        assert_eq!(
            ignore_ascii_case("([^aeiouy]|qu)y$"),
            "([^aeiouyAEIOUY]|[qQ][uU])[yY]$"
        );
        assert_eq!(ignore_ascii_case("([m|l])"), "([m|lML])");
        assert_eq!(ignore_ascii_case("(?:x)"), "(?:[xX])");
        assert_eq!(capitalize(""), "");
    }
}
