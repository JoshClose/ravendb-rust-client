//! Helpers shared by integration test binaries.
//!
//! Use it with `mod support;` from `tests/<name>.rs`, or with
//! `#[path = "../support/mod.rs"] mod support;` from `tests/<dir>/main.rs`.
//!
//! - [`fake_model`]: a fake OpenAI-compatible chat model in the test process, for AI agent
//!   conversations without a real provider.
//! - [`conversations`]: raw commands for conversation steps and messages.
//! - [`fixtures`]: recording server transcripts as fixture files.

pub mod conversations;
pub mod fake_model;
pub mod fixtures;
