//! Port of `Raven.Client/Documents/Operations/CollectionRevisionsStatistics.cs` and
//! `GetCollectionRevisionsStatisticsOperation.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Port of `CollectionRevisionsStatistics`: how many revisions a database holds, in all and
/// per collection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CollectionRevisionsStatistics {
    /// Port of `CountOfRevisions`: the revisions of every collection.
    #[serde(default)]
    pub count_of_revisions: i64,
    /// Port of `Collections`: the number of revisions by collection.
    #[serde(default)]
    pub collections: HashMap<String, i64>,
}

/// Reads the number of revisions per collection.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::GetCollectionRevisionsStatisticsOperation;
///
/// let stats = store
///     .maintenance()
///     .send(GetCollectionRevisionsStatisticsOperation::new())
///     .await?;
/// println!("{} revisions", stats.count_of_revisions);
/// # Ok(()) }
/// ```
#[derive(Debug, Clone, Default)]
pub struct GetCollectionRevisionsStatisticsOperation;

impl GetCollectionRevisionsStatisticsOperation {
    /// Port of `GetCollectionRevisionsStatisticsOperation()`.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for GetCollectionRevisionsStatisticsOperation {
    type Command = GetCollectionRevisionsStatisticsCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<GetCollectionRevisionsStatisticsCommand> {
        Ok(GetCollectionRevisionsStatisticsCommand::new())
    }
}

/// `GET /databases/{db}/revisions/collections/stats`: the command of
/// [`GetCollectionRevisionsStatisticsOperation`].
#[derive(Debug, Clone, Default)]
pub struct GetCollectionRevisionsStatisticsCommand {
    result: Option<CollectionRevisionsStatistics>,
}

impl GetCollectionRevisionsStatisticsCommand {
    /// A new command.
    pub fn new() -> Self {
        Self::default()
    }
}

impl RavenCommand for GetCollectionRevisionsStatisticsCommand {
    type Result = CollectionRevisionsStatistics;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/revisions/collections/stats",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the collection revisions statistics", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> CollectionRevisionsStatistics {
        take_result(self.result, "GetCollectionRevisionsStatisticsCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_statistics() {
        let mut command = GetCollectionRevisionsStatisticsCommand::new();
        assert!(command.set_response(None, false).is_err());
        command
            .set_response(
                Some(br#"{"CountOfRevisions":10,"Collections":{"Users":4,"Companies":6}}"#),
                false,
            )
            .unwrap();
        let stats = command.into_result();
        assert_eq!(stats.count_of_revisions, 10);
        assert_eq!(stats.collections["Users"], 4);
        assert_eq!(stats.collections["Companies"], 6);
    }
}
