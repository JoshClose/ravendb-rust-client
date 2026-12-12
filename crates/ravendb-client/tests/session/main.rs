//! Session integration tests (Phase 2): one test binary, one module per area.
//!
//! Tests that need a server are `#[ignore = "requires a RavenDB server"]` and get a fresh
//! database from `ravendb_test_driver::database()`.

mod advanced;
mod common;
mod crud;
mod events;
mod hilo;
mod load;
mod no_tracking;
mod optimistic_concurrency;
mod optimistic_concurrency_mode;
mod proofs;
mod ravendb_25154;
mod scenarios;
mod track_entity;
mod what_changed;
