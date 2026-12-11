//! Proof that clippy rejects a guard held across `.await`.
//!
//! `#[expect]` makes a lint that does *not* fire into a warning, which `-D warnings` turns into
//! an error. So `cargo clippy --all-targets -- -D warnings` passes only if both lints fire.
//! Plain rustc doesn't run clippy lints and ignores these expectations.

use std::sync::Mutex;

use session_model_spike::model::User;
use session_model_spike::tracked::{Doc, Session};

/// `DocMut` is an alias of the std write guard, so the default `await_holding_lock` catches it
/// with no configuration, in any crate. (A wrapper struct was tried first: the lint missed it,
/// and only `await_holding_invalid_type` plus a clippy.toml entry caught it, which downstream
/// crates wouldn't have.)
#[expect(
    clippy::await_holding_lock,
    reason = "exists to prove the lint fires for Doc<T> guards"
)]
pub async fn doc_guard_across_await(session: &mut Session, user: &Doc<User>) {
    let mut guard = user.write();
    guard.name.push('!');
    let _ = session.save_changes().await;
}

/// A std guard: caught by `await_holding_lock`.
#[expect(
    clippy::await_holding_lock,
    reason = "exists to prove the lint fires for std guards"
)]
pub async fn std_guard_across_await(counter: &Mutex<u32>) {
    let mut guard = counter.lock().unwrap();
    tokio::task::yield_now().await;
    *guard += 1;
}

#[test]
fn proofs_are_compiled() {
    // The proof is the clippy run; this only keeps the functions referenced.
    let _ = (doc_guard_across_await, std_guard_across_await);
}
