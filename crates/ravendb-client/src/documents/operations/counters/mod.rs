//! Port of `Raven.Client.Documents.Operations.Counters`.
//!
//! | C# | Rust |
//! |---|---|
//! | `CounterBatch`, `DocumentCountersOperation`, `CounterOperation`, `CounterOperationType` | [`CounterBatch`], [`DocumentCountersOperation`], [`CounterOperation`], [`CounterOperationType`] |
//! | `CounterBatchOperation` (`CounterBatchCommand`) | [`CounterBatchOperation`] ([`CounterBatchCommand`]) |
//! | `GetCountersOperation` (`GetCounterValuesCommand`) | [`GetCountersOperation`] ([`GetCounterValuesCommand`]) |
//! | `CountersDetail`, `CounterDetail` | [`CountersDetail`], [`CounterDetail`] |
//! | `CounterGroupDetail` | not ported: a server-side type (blittable values) |

mod counter_batch;
mod counter_batch_operation;
mod counters_detail;
#[cfg(test)]
mod fixture_tests;
mod get_counters;

pub use counter_batch::{
    CounterBatch, CounterOperation, CounterOperationType, DocumentCountersOperation,
};
pub use counter_batch_operation::{CounterBatchCommand, CounterBatchOperation};
pub use counters_detail::{CounterDetail, CountersDetail};
pub use get_counters::{GetCounterValuesCommand, GetCountersOperation};
