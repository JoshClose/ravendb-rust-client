//! Port of `Raven.Client/Documents/Operations/Replication/PullReplicationPathFilterUtils.cs`:
//! the allowed-path lists of hub accesses and sinks are trimmed and checked before they are
//! sent.

use crate::exceptions::{Error, Result};

/// Port of `NormalizeAndValidate`.
pub(crate) fn normalize_and_validate(
    allowed_paths: Option<&[String]>,
    name: &str,
) -> Result<Option<Vec<String>>> {
    let normalized = normalize(allowed_paths);
    validate(normalized.as_deref(), name)?;
    Ok(normalized)
}

/// Port of `Normalize`: trims every path and drops the empty ones; `None` stays `None`.
pub(crate) fn normalize(allowed_paths: Option<&[String]>) -> Option<Vec<String>> {
    allowed_paths.map(|paths| {
        paths
            .iter()
            .map(|path| path.trim())
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect()
    })
}

/// Port of `Validate`: a path ending in `*` must have `/` or `-` before it.
fn validate(allowed_paths: Option<&[String]>, name: &str) -> Result<()> {
    for path in allowed_paths.unwrap_or_default() {
        let mut chars = path.chars().rev();
        if chars.next() != Some('*') {
            continue;
        }
        if let Some(previous) = chars.next()
            && previous != '/'
            && previous != '-'
        {
            return Err(Error::invalid_operation(format!(
                "When using '*' at the end of the allowed path, the previous character must be '/' or '-', but got: {path} for {name}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    // Ported from the Java client (MIT):
    // src/test/java/net/ravendb/client/documents/operations/replication/PullReplicationPathFilterUtilsTest.java
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn normalize_trims_and_drops_empty_entries() {
        let input = strings(&[" users/* ", "", "  ", "orders/"]);
        assert_eq!(
            normalize(Some(&input)),
            Some(strings(&["users/*", "orders/"]))
        );
    }

    #[test]
    fn normalize_returns_none_for_none() {
        assert_eq!(normalize(None), None);
    }

    #[test]
    fn normalize_returns_an_empty_list_when_all_entries_are_blank() {
        assert_eq!(normalize(Some(&strings(&[" ", ""]))), Some(Vec::new()));
    }

    #[test]
    fn accepts_a_wildcard_after_a_slash_or_a_dash() {
        let input = strings(&["users/*", "orders-*"]);
        assert_eq!(
            normalize_and_validate(Some(&input), "filter").unwrap(),
            Some(input.clone())
        );
    }

    #[test]
    fn rejects_a_wildcard_after_another_character() {
        let error = normalize_and_validate(Some(&strings(&["users*"])), "filter").unwrap_err();
        assert!(
            error
                .to_string()
                .contains("the previous character must be '/' or '-'"),
            "{error}"
        );
    }

    #[test]
    fn accepts_a_single_wildcard() {
        assert_eq!(
            normalize_and_validate(Some(&strings(&["*"])), "filter").unwrap(),
            Some(strings(&["*"]))
        );
    }
}
