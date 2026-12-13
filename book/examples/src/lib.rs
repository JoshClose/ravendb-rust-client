//! Code samples for the documentation site (`book/`). Pages include them with
//! `{{#include ../examples/src/<file>.rs:<anchor>}}`, so every sample in the guide is code
//! that compiles and passes its tests (PLAN.md §7.4).
//!
//! Conventions:
//! - One module per guide page, named after the page (`getting-started.md` →
//!   `getting_started.rs`).
//! - The part a page shows sits between `// ANCHOR: <name>` and `// ANCHOR_END: <name>`.
//!   `cargo xtask docs check` fails when a page names an anchor that doesn't exist.
//! - Each module tests its samples. Samples that need a running server are marked
//!   `#[ignore = "requires a RavenDB server"]`; samples that don't run normally.

pub mod ai;
pub mod attachments;
pub mod blocking;
pub mod bulk_insert;
pub mod changes;
pub mod compare_exchange;
pub mod conventions;
pub mod counters;
pub mod document_operations;
pub mod document_store;
pub mod embedded;
pub mod getting_started;
pub mod indexes;
pub mod metadata;
pub mod ongoing_tasks;
pub mod operations;
pub mod querying;
pub mod revisions;
pub mod security;
pub mod server_operations;
pub mod session;
pub mod sharding;
pub mod smuggler;
pub mod streaming;
pub mod subscriptions;
pub mod testing;
pub mod time_series;
