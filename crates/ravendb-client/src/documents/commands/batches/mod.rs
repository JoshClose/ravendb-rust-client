//! Port of `Raven.Client.Documents.Commands.Batches`: [`SingleNodeBatchCommand`] and the
//! commands a batch is made of ([`CommandData`]).
//!
//! | C# | Rust |
//! |---|---|
//! | `SingleNodeBatchCommand`, `BatchCommandResult` | [`SingleNodeBatchCommand`], [`BatchCommandResult`] |
//! | `ClusterWideBatchCommand` (internal) | `SingleNodeBatchCommand::cluster_wide` (crate-private) |
//! | `BatchOptions`, `IndexBatchOptions`, `ReplicationBatchOptions`, `ShardedBatchOptions` | [`BatchOptions`], [`IndexBatchOptions`], [`ReplicationBatchOptions`], [`ShardedBatchOptions`] |
//! | `ICommandData`, `CommandType` | [`CommandData`], [`CommandType`] |
//! | `BatchTrackChangesCommandData` (internal) | `BatchTrackChangesCommandData` (crate-private) |
//! | `PutCommandData` | [`PutCommandData`] |
//! | `DeleteCommandData`, `DeletePrefixedCommandData` | [`DeleteCommandData`], [`DeletePrefixedCommandData`] |
//! | `PatchCommandData`, `BatchPatchCommandData` | [`PatchCommandData`], [`BatchPatchCommandData`] |
//! | `PutAttachmentCommandData`, `DeleteAttachmentCommandData`, `CopyAttachmentCommandData`, `MoveAttachmentCommandData` | [`PutAttachmentCommandData`], [`DeleteAttachmentCommandData`], [`CopyAttachmentCommandData`], [`MoveAttachmentCommandData`] |
//! | `PutAttachmentCommandHelper` (internal) | the stream checks of [`PutAttachmentCommandData`] and [`SingleNodeBatchCommand`] (a stream is read once, where C# rewinds a seekable one) |
//! | `CountersBatchCommandData` | [`CountersBatchCommandData`] |
//! | `TimeSeriesBatchCommandData`, `IncrementalTimeSeriesBatchCommandData` | [`TimeSeriesBatchCommandData`], [`IncrementalTimeSeriesBatchCommandData`] |
//! | `PutCompareExchangeCommandData`, `DeleteCompareExchangeCommandData` | [`PutCompareExchangeCommandData`], [`DeleteCompareExchangeCommandData`] |
//! | `ForceRevisionCommandData` | [`ForceRevisionCommandData`] |
//! | `JsonPatchCommandData` | [`JsonPatchCommandData`] (with [`JsonPatchDocument`]) |
//! | `PutResult` | [`PutResult`] |

mod attachments;
mod batch_command;
mod batch_options;
mod batch_track_changes;
mod command_data;
mod compare_exchange;
mod counters;
mod delete;
mod force_revision;
mod json_patch;
mod patch;
mod put;
mod put_result;
mod time_series;

pub use attachments::{
    CopyAttachmentCommandData, DeleteAttachmentCommandData, MoveAttachmentCommandData,
    PutAttachmentCommandData,
};
#[cfg(test)]
pub(crate) mod test_multipart;

#[cfg(test)]
pub(crate) use batch_command::multipart;
pub use batch_command::{BatchCommandResult, SingleNodeBatchCommand};
pub(crate) use batch_command::{
    StreamFailure, multipart_body, stream_failure_error, validate_attachment_streams,
};
pub use batch_options::{
    BatchOptions, IndexBatchOptions, ReplicationBatchOptions, ShardedBatchOptions,
};
#[allow(unused_imports)] // Used by the session's SaveChanges (Phase 2).
pub(crate) use batch_track_changes::BatchTrackChangesCommandData;
pub use command_data::{CommandData, CommandType};
pub use compare_exchange::{DeleteCompareExchangeCommandData, PutCompareExchangeCommandData};
pub use counters::CountersBatchCommandData;
pub use delete::{DeleteCommandData, DeletePrefixedCommandData};
pub use force_revision::ForceRevisionCommandData;
pub use json_patch::{
    JsonPatchCommandData, JsonPatchDocument, JsonPatchOperation, JsonPatchOperationType,
};
pub use patch::{BatchPatchCommandData, PatchCommandData};
pub use put::PutCommandData;
pub use put_result::PutResult;
#[allow(unused_imports)] // Internal and unused in C# too; checked against its fixture.
pub(crate) use time_series::CopyTimeSeriesCommandData;
pub use time_series::{IncrementalTimeSeriesBatchCommandData, TimeSeriesBatchCommandData};
