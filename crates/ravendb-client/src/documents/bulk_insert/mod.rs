//! Port of `Raven.Client.Documents.BulkInsert`: storing many documents, counters, time series
//! and attachments through one streaming request.
//!
//! Start with [`DocumentStore::bulk_insert`](crate::DocumentStore::bulk_insert) or
//! [`DocumentStore::bulk_insert_with`](crate::DocumentStore::bulk_insert_with); see
//! [`BulkInsertOperation`].
//!
//! | C# | Rust |
//! |---|---|
//! | `store.BulkInsert(database, options)` | [`DocumentStore::bulk_insert_with`](crate::DocumentStore::bulk_insert_with) |
//! | `BulkInsertOperation.StoreAsync(entity, id, metadata)` | [`BulkInsertOperation::store`] and its `store_with_*` variants |
//! | `CountersFor(id).IncrementAsync(name, delta)` | [`BulkInsertOperation::counters_for`], [`CountersBulkInsert::increment`] |
//! | `TimeSeriesFor(id, name).AppendAsync(...)` | [`BulkInsertOperation::time_series_for`], [`TimeSeriesBulkInsert::append`] |
//! | `TimeSeriesFor<TValues>(id, name).AppendAsync(...)` | [`BulkInsertOperation::typed_time_series_for`], [`TypedTimeSeriesBulkInsert::append`] |
//! | `AttachmentsFor(id).StoreAsync(name, stream, contentType)` | [`BulkInsertOperation::attachments_for`], [`AttachmentsBulkInsert::store`] |
//! | `AbortAsync()` | [`BulkInsertOperation::abort`] |
//! | `DisposeAsync()` | [`BulkInsertOperation::finish`] |
//! | `OnProgress` | [`BulkInsertOperation::on_progress`] |
//! | `BulkInsertOptions` | [`BulkInsertOptions`] |

mod command;
mod json;
mod operation;
mod options;
mod writer;

pub use operation::{
    AttachmentsBulkInsert, BulkInsertOperation, CountersBulkInsert, StoreAttachment,
    TimeSeriesBulkInsert, TypedTimeSeriesBulkInsert,
};
pub use options::{BulkInsertOptions, CompressionLevel};
