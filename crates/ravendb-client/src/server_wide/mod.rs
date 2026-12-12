//! Port of `Raven.Client.ServerWide`: the database record, cluster-level commands and server
//! operations.

#[macro_use]
mod macros;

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

pub use compact_settings::CompactSettings;
pub use conflict_solver::{ConflictSolver, ScriptResolver};
pub use database_record::{
    DatabaseLockMode, DatabasePromotionStatus, DatabaseRecord, DatabaseRecordWithEtag,
    DatabaseStateStatus, DatabaseTopology, DeletionInProgressStatus,
    DocumentsCompressionConfiguration, LeaderStamp,
};
pub use rachis_state::RachisState;
