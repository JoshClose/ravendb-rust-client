//! Port of `Raven.Client.Documents.Session`. Phase 1 has only [`SessionInfo`], which the
//! request executor needs; the session itself is Phase 2 (ADR-0001).

mod session_info;

pub use session_info::SessionInfo;
