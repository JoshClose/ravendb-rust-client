//! Port of `Raven.Client.Documents.Operations.TimeSeries`. Phase 1 has the types batches use
//! ([`TimeSeriesOperation`] with [`AppendOperation`], [`IncrementOperation`] and
//! [`DeleteOperation`]); the time-series operations themselves arrive in Phase 4.

mod time_series_operation;

pub use time_series_operation::{
    AppendOperation, DeleteOperation, IncrementOperation, TimeSeriesOperation,
};
