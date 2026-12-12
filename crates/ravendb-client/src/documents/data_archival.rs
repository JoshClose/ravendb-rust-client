//! Port of `Raven.Client.Documents.DataArchival`: `ArchivedDataProcessingBehavior.cs`.
//!
//! The data archival configuration and its operation are in
//! [`documents::operations::data_archival`](crate::documents::operations::data_archival).

use crate::util::macros::server_enum;

server_enum! {
    /// Port of `ArchivedDataProcessingBehavior`: whether an index or a subscription
    /// processes archived documents.
    pub enum ArchivedDataProcessingBehavior {
        /// `ExcludeArchived`: archived documents are skipped.
        ExcludeArchived,
        /// `IncludeArchived`: archived documents are processed with the others.
        IncludeArchived,
        /// `ArchivedOnly`: only archived documents are processed.
        ArchivedOnly,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_names() {
        assert_eq!(
            serde_json::to_string(&ArchivedDataProcessingBehavior::ArchivedOnly).unwrap(),
            r#""ArchivedOnly""#
        );
        assert_eq!(
            serde_json::from_str::<ArchivedDataProcessingBehavior>(r#""IncludeArchived""#).unwrap(),
            ArchivedDataProcessingBehavior::IncludeArchived
        );
    }
}
