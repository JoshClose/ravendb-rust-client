//! Helpers shared by integration test binaries.
//!
//! Use it with `mod support;` from `tests/<name>.rs`, or with
//! `#[path = "../support/mod.rs"] mod support;` from `tests/<dir>/main.rs`.
//!
//! - [`fake_model`]: a fake OpenAI-compatible chat model in the test process, for AI agent
//!   conversations without a real provider.
//! - [`conversations`]: sending conversation operations and capturing their traffic.
//! - [`fixtures`]: recording server transcripts as fixture files.
//! - [`wire`]: reading a command's request, with a streamed body, from a local socket.

pub mod conversations;
pub mod fake_model;
pub mod fixtures;
pub mod wire;
