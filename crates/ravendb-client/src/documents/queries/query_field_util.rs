//! Port of `Raven.Client/Documents/Queries/QueryFieldUtil.cs`.

use crate::constants::documents::indexing::fields;

/// Port of `QueryFieldUtil.EscapeIfNecessary`: quotes a field name that RQL can't take
/// as is (`'First Name'`). With `is_path`, each `.`-separated part is quoted on its own.
pub(crate) fn escape_if_necessary(name: &str, is_path: bool) -> String {
    if name.is_empty()
        || name == fields::DOCUMENT_ID_FIELD_NAME
        || name == fields::REDUCE_KEY_HASH_FIELD_NAME
        || name == fields::REDUCE_KEY_VALUE_FIELD_NAME
        || name == fields::VALUE_FIELD_NAME
        || name == fields::SPATIAL_SHAPE_FIELD_NAME
    {
        return name.to_owned();
    }
    if !should_escape(name, is_path) {
        return name.to_owned();
    }
    // C# indexes UTF-16 code units; working on chars gives the same result for the
    // character classes involved.
    let mut sb: Vec<char> = name.chars().collect();
    let mut need_end_quote = false;
    let mut last_term_start = 0;
    let mut i = 0;
    while i < sb.len() {
        let c = sb[i];
        if i == 0 && !c.is_alphabetic() && c != '_' && c != '@' {
            sb.insert(last_term_start, '\'');
            need_end_quote = true;
            i += 1;
            continue;
        }
        if is_path && c == '.' {
            if need_end_quote {
                need_end_quote = false;
                sb.insert(i, '\'');
                i += 1;
            }
            last_term_start = i + 1;
            i += 1;
            continue;
        }
        if !c.is_alphanumeric()
            && !matches!(c, '_' | '-' | '@' | '.' | '[' | ']')
            && !need_end_quote
        {
            sb.insert(last_term_start, '\'');
            need_end_quote = true;
            i += 1;
            continue;
        }
        i += 1;
    }
    if need_end_quote {
        sb.push('\'');
    }
    sb.into_iter().collect()
}

fn should_escape(s: &str, is_path: bool) -> bool {
    let mut escape = false;
    let mut inside_escaped = false;
    for (i, c) in s.chars().enumerate() {
        if c == '\'' || c == '"' {
            inside_escaped = !inside_escaped;
            continue;
        }
        if i == 0 {
            if !c.is_alphabetic() && c != '_' && c != '@' && !inside_escaped {
                escape = true;
                break;
            }
        } else {
            if !c.is_alphanumeric()
                && !matches!(c, '_' | '-' | '@' | '.' | '[' | ']')
                && !inside_escaped
            {
                escape = true;
                break;
            }
            if is_path && c == '.' && !inside_escaped {
                escape = true;
                break;
            }
        }
    }
    escape | inside_escaped
}

#[cfg(test)]
mod tests {
    use super::escape_if_necessary;

    #[test]
    fn escapes_like_csharp() {
        assert_eq!(escape_if_necessary("Name", false), "Name");
        assert_eq!(escape_if_necessary("id()", false), "id()");
        assert_eq!(escape_if_necessary("First Name", false), "'First Name'");
        assert_eq!(escape_if_necessary("1st", false), "'1st'");
        assert_eq!(escape_if_necessary("Address.City", false), "Address.City");
        assert_eq!(
            escape_if_necessary("Lines[].Product", false),
            "Lines[].Product"
        );
        assert_eq!(escape_if_necessary("Address.City", true), "Address.City");
        assert_eq!(
            escape_if_necessary("Ad dress.City", true),
            "'Ad dress'.City"
        );
        assert_eq!(
            escape_if_necessary("Address.Ci ty", true),
            "Address.'Ci ty'"
        );
        assert_eq!(escape_if_necessary("'quoted name'", false), "'quoted name'");
    }
}
