//! Unofficial Rust client for [RavenDB](https://ravendb.net), ported from the official
//! C# client (`RavenDB.Client`).
//!
//! This crate is not affiliated with RavenDB Ltd. It is in early development; see
//! `PLAN.md` in the repository for the roadmap.

/// The upstream `RavenDB.Client` version this crate is synced to.
///
/// Sent to the server in the `Raven-Client-Version` header. Updated by
/// `cargo xtask upstream bump`.
pub const RAVENDB_CLIENT_VERSION: &str = "6.2.24";
