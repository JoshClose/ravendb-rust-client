//! Port of `Raven.Client/Documents/Operations/Replication/GetReplicationPerformanceStatisticsOperation.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::replication::ReplicationPerformance;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};

/// Reads the statistics of the database's recent replication batches (C#'s
/// `GetReplicationPerformanceStatisticsOperation`). Use
/// [`for_node`](crate::documents::operations::MaintenanceOperationExecutor::for_node) to read
/// another node's.
#[derive(Debug, Clone, Copy, Default)]
pub struct GetReplicationPerformanceStatisticsOperation;

impl GetReplicationPerformanceStatisticsOperation {
    /// The operation.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for GetReplicationPerformanceStatisticsOperation {
    type Command = GetReplicationPerformanceStatisticsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetReplicationPerformanceStatisticsCommand { result: None })
    }
}

/// `GET /databases/{database}/replication/performance` (C#'s internal
/// `GetReplicationPerformanceStatisticsOperation.GetReplicationPerformanceStatisticsCommand`).
#[derive(Debug, Clone, Default)]
pub struct GetReplicationPerformanceStatisticsCommand {
    result: Option<ReplicationPerformance>,
}

impl RavenCommand for GetReplicationPerformanceStatisticsCommand {
    type Result = ReplicationPerformance;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/replication/performance",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the replication performance", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> ReplicationPerformance {
        take_result(self.result, "GetReplicationPerformanceStatisticsCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::task_fixtures::maintenance;

    /// What a 6.2.24 server sent for the source of an external replication (one batch, its
    /// storage sub-steps trimmed).
    const SOURCE: &str = r#"{"Incoming":[],"Outgoing":[{"Destination":"http://127.0.0.1:60239/databases/target","Performance":[{"BatchSizeInBytes":81,"Completed":"2026-12-12T00:07:20.7759016Z","Details":{"DurationInMs":35.72,"Name":"Replication","Operations":[{"DurationInMs":1.29,"Name":"Storage/Read","Operations":[{"DurationInMs":0.08,"Name":"Storage/DocumentRead","Operations":[]}]},{"DurationInMs":34.23,"Name":"Network/Write","Operations":[]}]},"DurationInMs":35.72,"Errors":null,"Id":2,"LastAcceptedChangeVector":null,"Network":{"AttachmentOutputCount":0,"AttachmentOutputSizeInBytes":0,"AttachmentStreamOutputCount":0,"AttachmentStreamOutputSizeInBytes":0,"AttachmentTombstoneOutputCount":0,"AttachmentTombstoneOutputSizeInBytes":0,"CounterOutputCount":0,"CounterOutputSizeInBytes":0,"DocumentOutputCount":1,"DocumentOutputSizeInBytes":81,"DocumentTombstoneOutputCount":0,"DocumentTombstoneOutputSizeInBytes":0,"RevisionOutputCount":0,"RevisionOutputSizeInBytes":0,"RevisionTombstoneOutputCount":0,"RevisionTombstoneOutputSizeInBytes":0,"TimeSeriesDeletedRangeOutputCount":0,"TimeSeriesDeletedRangeOutputSizeInBytes":0,"TimeSeriesSegmentsOutputCount":0,"TimeSeriesSegmentsSizeInBytes":0},"SendLastEtag":1,"Started":"2026-12-12T00:07:20.7401962Z","Storage":{"ArtificialDocumentSkipCount":0,"ChangeVectorSkipCount":0,"InputCount":1,"SystemDocumentSkipCount":0}}]}]}"#;

    /// What the same server sent for the destination.
    const DESTINATION: &str = r#"{"Incoming":[{"Performance":[{"BatchSizeInBytes":81,"Completed":"2026-12-12T00:07:20.7749235Z","DatabaseChangeVector":"A:1-hGfIVeYCE06UE4g/98MPwg","Details":{"DurationInMs":32.32,"Name":"Replication","Operations":[{"DurationInMs":1.35,"Name":"Network/Read","Operations":[{"DurationInMs":0.43,"Name":"Network/DocumentRead","Operations":[]}]},{"DurationInMs":28.05,"Name":"Storage/Write","Operations":[]}]},"DurationInMs":32.32,"Errors":null,"Id":1,"Network":{"AttachmentReadCount":0,"AttachmentReadSizeInBytes":0,"AttachmentStreamReadCount":0,"AttachmentStreamReadSizeInBytes":0,"AttachmentTombstoneReadCount":0,"AttachmentTombstoneReadSizeInBytes":0,"CounterReadCount":0,"CounterReadSizeInBytes":0,"DocumentReadCount":1,"DocumentReadSizeInBytes":81,"DocumentTombstoneReadCount":0,"DocumentTombstoneReadSizeInBytes":0,"InputCount":1,"RevisionReadCount":0,"RevisionReadSizeInBytes":0,"RevisionTombstoneReadCount":0,"RevisionTombstoneReadSizeInBytes":0,"TimeSeriesDeletedRangeReadCount":0,"TimeSeriesDeletedRangeReadSizeInBytes":0,"TimeSeriesReadCount":0,"TimeSeriesReadSizeInBytes":0},"ReceivedLastEtag":1,"Started":"2026-12-12T00:07:20.7426011Z"}],"Source":"http://127.0.0.1:60239/databases/source (55c86784-02e6-4e13-9413-883ff7c30fc2)"}],"Outgoing":[{"Destination":"http://127.0.0.1:60239/databases/source","Performance":[]}]}"#;

    fn read(json: &str) -> ReplicationPerformance {
        let mut command = maintenance(GetReplicationPerformanceStatisticsOperation::new());
        command.set_response(Some(json.as_bytes()), false).unwrap();
        command.into_result()
    }

    #[test]
    fn reads_the_outgoing_statistics_of_a_server() {
        let stats = read(SOURCE);
        assert!(stats.incoming.unwrap().is_empty());
        let outgoing = stats.outgoing.unwrap();
        assert_eq!(
            outgoing[0].destination.as_deref(),
            Some("http://127.0.0.1:60239/databases/target")
        );
        let batch = &outgoing[0].performance.as_ref().unwrap()[0];
        assert_eq!(batch.id, 2);
        assert_eq!(batch.batch_size_in_bytes, Some(81));
        assert_eq!(batch.send_last_etag, 1);
        assert!(batch.completed.unwrap() > batch.started);
        assert_eq!(batch.duration_in_ms, 35.72);
        assert_eq!(batch.network.as_ref().unwrap().document_output_count, 1);
        assert_eq!(batch.storage.as_ref().unwrap().input_count, 1);
        let details = batch.details.as_ref().unwrap();
        assert_eq!(details.name.as_deref(), Some("Replication"));
        let operations = details.operations.as_ref().unwrap();
        assert_eq!(operations[0].name.as_deref(), Some("Storage/Read"));
        assert_eq!(operations[0].operations.as_ref().unwrap().len(), 1);
        assert!(batch.errors.is_none());
    }

    #[test]
    fn reads_the_incoming_statistics_of_a_server() {
        let stats = read(DESTINATION);
        let incoming = stats.incoming.unwrap();
        assert!(
            incoming[0]
                .source
                .as_deref()
                .unwrap()
                .contains("/databases/source")
        );
        let batch = &incoming[0].performance.as_ref().unwrap()[0];
        assert_eq!(batch.received_last_etag, 1);
        assert_eq!(
            batch.database_change_vector.as_deref(),
            Some("A:1-hGfIVeYCE06UE4g/98MPwg")
        );
        let network = batch.network.as_ref().unwrap();
        assert_eq!(network.input_count, 1);
        assert_eq!(network.document_read_size_in_bytes, 81);
        assert!(
            stats.outgoing.unwrap()[0]
                .performance
                .as_ref()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_missing_body_is_an_invalid_response() {
        let mut command = maintenance(GetReplicationPerformanceStatisticsOperation::new());
        assert!(command.set_response(None, false).is_err());
    }
}
