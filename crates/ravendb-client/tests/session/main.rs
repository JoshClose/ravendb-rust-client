//! Session integration tests: one test binary, one module per area.
//!
//! Tests that need a server are `#[ignore = "requires a RavenDB server"]` and get a fresh
//! database from `ravendb_test_driver::database()`.

mod advanced;
mod aggressive_caching;
mod attachments;
mod cluster_transaction;
mod common;
mod counters;
mod crud;
mod events;
mod hilo;
mod includes;
mod lazy;
mod load;
mod metadata;
mod no_tracking;
mod optimistic_concurrency;
mod optimistic_concurrency_mode;
mod patch;
mod proofs;
mod ravendb_25154;
mod revisions;
mod scenarios;
mod time_series;
mod track_entity;
mod what_changed;
