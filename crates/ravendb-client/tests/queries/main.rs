//! Query integration tests (Phase 3): one test binary, one module per area.
//!
//! Tests that need a server are `#[ignore = "requires a RavenDB server"]` and get a fresh
//! database from `ravendb_test_driver::database()` (through `common::database`). Each test
//! seeds its own data; none relies on Northwind.

mod basics;
mod common;
mod facets;
mod features;
mod includes;
mod lazy;
mod more_like_this;
mod sorters_and_analyzers;
mod spatial;
mod suggestions;
