//! Port of `Sparrow/Utils/ClientChangeVectorUtils.cs`.

use crate::exceptions::{Error, Result};

/// Port of `ClientChangeVectorUtils.GetEtagById`: the etag of the entry for database `id` in
/// `change_vector` (`"A:5-abc,TRXN:12-xyz"` gives 12 for `xyz`), or 0 when there is none.
///
/// The session uses it to read the index of the cluster-wide transaction that last wrote a
/// document: the entry for the database's cluster transaction id (tagged `TRXN`).
pub(crate) fn etag_by_id(change_vector: Option<&str>, id: &str) -> Result<i64> {
    let Some(change_vector) = change_vector else {
        return Ok(0);
    };
    let Some(index) = change_vector.find(&format!("-{id}")) else {
        return Ok(0);
    };
    // C#: `end = index - 1; start = LastIndexOf(':', end) + 1`, then `long.Parse` of the
    // digits between them, which throws for anything else.
    let start = change_vector[..index]
        .rfind(':')
        .map_or(0, |colon| colon + 1);
    change_vector[start..index]
        .parse()
        .map_err(|e| Error::InvalidData {
            message: format!(
                "Could not read the etag of '{id}' in the change vector '{change_vector}'."
            ),
            source: Some(Box::new(e)),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_etag_of_a_database() {
        // As a 6.2 server writes them; older ones put a space after each comma.
        let cv =
            "A:5-dbAAAAAAAAAAAAAAAAAA,B:7-dbBBBBBBBBBBBBBBBBBBBB,TRXN:12-clusterTxIdXXXXXXXXXX";
        assert_eq!(etag_by_id(Some(cv), "clusterTxIdXXXXXXXXXX").unwrap(), 12);
        assert_eq!(etag_by_id(Some(cv), "dbAAAAAAAAAAAAAAAAAA").unwrap(), 5);
        assert_eq!(etag_by_id(Some(cv), "dbBBBBBBBBBBBBBBBBBBBB").unwrap(), 7);
        assert_eq!(
            etag_by_id(Some("A:1-y, TRXN:9223372036854775807-x"), "x").unwrap(),
            i64::MAX
        );
    }

    #[test]
    fn missing_entries_are_zero() {
        assert_eq!(etag_by_id(None, "x").unwrap(), 0);
        assert_eq!(etag_by_id(Some(""), "x").unwrap(), 0);
        assert_eq!(etag_by_id(Some("A:5-db1"), "db2").unwrap(), 0);
    }

    #[test]
    fn a_malformed_entry_fails_as_in_csharp() {
        assert!(matches!(
            etag_by_id(Some("A:x5-db1"), "db1"),
            Err(Error::InvalidData { .. })
        ));
        // Nothing before the id: C#'s `LastIndexOf(':', -1)` throws.
        assert!(etag_by_id(Some("-db1"), "db1").is_err());
    }
}
