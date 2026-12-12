//! Port of `Raven.Client.ServerWide`: the database record, cluster-level commands and server
//! operations.

pub mod commands;
mod compact_settings;
mod database_record;
pub mod operations;
mod rachis_state;
pub mod tcp;

pub use compact_settings::CompactSettings;
pub use database_record::{
    DatabaseLockMode, DatabasePromotionStatus, DatabaseRecord, DatabaseRecordWithEtag,
    DatabaseStateStatus, DatabaseTopology, DeletionInProgressStatus,
    DocumentsCompressionConfiguration, IndexHistoryEntry, LeaderStamp,
};
pub use rachis_state::RachisState;
