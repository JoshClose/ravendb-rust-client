//! Port of `Sparrow/Utils/ClientChangeVectorUtils.cs`.

use crate::exceptions::{Error, Result};

/// Port of `Separator`: what joins the change vectors of a sharded document (RavenDB 7.2).
const SEPARATOR: char = '|';

/// Port of `ClientChangeVectorUtils.GetEtagById`: the etag of the entry for database `id` in
/// `change_vector` (`"A:5-abc,TRXN:12-xyz"` gives 12 for `xyz`), or 0 when there is none.
///
/// The session uses it to read the index of the cluster-wide transaction that last wrote a
/// document: the entry for the database's cluster transaction id (tagged `TRXN`).
///
/// A change vector with a `|` (several joined, RavenDB 7.2) fails with
/// [`Error::InvalidArgument`], as in C#.
pub(crate) fn etag_by_id(change_vector: Option<&str>, id: &str) -> Result<i64> {
    let Some(change_vector) = change_vector else {
        return Ok(0);
    };
    if change_vector.contains(SEPARATOR) {
        return Err(Error::invalid_argument(format!(
            "Change vector contains '{SEPARATOR}', which is not supported for this operation. \
             (Parameter 'changeVector')"
        )));
    }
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

/// The part of C#'s `ActionsToRunOnSuccess.UpdateEntityDocumentInfo` that reads the index of
/// the cluster-wide transaction that last wrote document `document_id`: the etag of
/// `cluster_id` in the last of the (at most two) change vectors joined with `|`. More than
/// two fail with [`Error::InvalidOperation`], as in C#.
pub(crate) fn cluster_transaction_index(
    document_id: &str,
    change_vector: &str,
    cluster_id: &str,
) -> Result<i64> {
    let parts: Vec<&str> = change_vector.split(SEPARATOR).collect();
    if parts.len() > 2 {
        return Err(Error::invalid_operation(format!(
            "The document '{document_id}' has invalid change vector '{change_vector}'"
        )));
    }
    etag_by_id(parts.last().copied(), cluster_id)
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

    #[test]
    fn the_cluster_index_comes_from_the_last_joined_change_vector() {
        let cv = "A:5-db1,TRXN:3-tx";
        assert_eq!(cluster_transaction_index("users/1", cv, "tx").unwrap(), 3);
        let joined = "A:5-db1,TRXN:3-tx|B:8-db2,TRXN:9-tx";
        assert_eq!(
            cluster_transaction_index("users/1", joined, "tx").unwrap(),
            9
        );
        assert_eq!(
            cluster_transaction_index("users/1", "A:5-db1|B:8-db2", "tx").unwrap(),
            0
        );
        let error = cluster_transaction_index("users/1", "A:1-a|B:2-b|C:3-c", "tx").unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
        assert!(
            error
                .to_string()
                .contains("'users/1' has invalid change vector"),
            "{error}"
        );
    }

    #[test]
    fn joined_change_vectors_are_refused_as_in_csharp() {
        let error = etag_by_id(Some("A:5-db1|B:7-db2"), "db1").unwrap_err();
        assert!(matches!(error, Error::InvalidArgument { .. }), "{error}");
        assert!(error.to_string().contains("contains '|'"), "{error}");
    }
}
