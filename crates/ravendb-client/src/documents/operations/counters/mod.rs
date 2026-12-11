//! Port of `Raven.Client.Documents.Operations.Counters`. Phase 1 has the types batches use
//! ([`CounterOperation`], [`CounterOperationType`], [`DocumentCountersOperation`]);
//! `CounterBatchOperation`, `GetCountersOperation` and `CountersDetail` arrive with counters
//! (Phase 4).

mod counter_batch;

pub use counter_batch::{CounterOperation, CounterOperationType, DocumentCountersOperation};
