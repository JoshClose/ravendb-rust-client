//! Port of `Raven.Client.ServerWide`: the database record, cluster-level commands, server
//! operations and sharding.
//!
//! `Tcp` is in [`tcp`], the connection handshake data subscriptions use. Not ported:
//! `Helpers` and `SecurityClearanceAttribute` (internal).

pub mod commands;
mod compact_settings;
mod conflict_solver;
mod database_record;
#[cfg(test)]
mod fixture_tests;
pub mod operations;
mod rachis_state;
pub mod sharding;
pub(crate) mod support;
pub mod tcp;

pub use compact_settings::CompactSettings;
pub use conflict_solver::{ConflictSolver, ScriptResolver};
pub use database_record::{
    DatabaseLockMode, DatabasePromotionStatus, DatabaseRecord, DatabaseRecordWithEtag,
    DatabaseStateStatus, DatabaseTopology, DeletionInProgressStatus,
    DocumentsCompressionConfiguration, IndexHistoryEntry, LeaderStamp,
};
pub use rachis_state::RachisState;
