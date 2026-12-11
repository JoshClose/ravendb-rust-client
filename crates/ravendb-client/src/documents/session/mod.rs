//! Port of `Raven.Client.Documents.Session`. Phase 1 has only [`SessionInfo`], which the
//! request executor needs, and the enums raw commands and the conventions use
//! ([`TransactionMode`], [`ShardedBatchBehavior`], [`ForceRevisionStrategy`],
//! [`OptimisticConcurrencyMode`]); the session itself is Phase 2 (ADR-0001).

mod session_info;
mod session_options;

pub use session_info::SessionInfo;
pub use session_options::{
    ForceRevisionStrategy, OptimisticConcurrencyMode, ShardedBatchBehavior, TransactionMode,
};
