//! Query integration tests (Phase 3, with the RavenDB 7.2 query features): one test binary,
//! one module per area.
//!
//! Tests that need a server are `#[ignore = "requires a RavenDB server"]` and get a fresh
//! database from `ravendb_test_driver::database()` (through `common::database`). Each test
//! seeds its own data; none relies on Northwind.

mod basics;
mod common;
mod dates_and_nulls;
mod facets;
mod features;
mod includes;
mod lazy;
mod more_like_this;
mod query_tags;
mod sorters_and_analyzers;
mod spatial;
mod suggestions;
mod vector_search;
