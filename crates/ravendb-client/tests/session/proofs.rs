//! Compile-time and runtime proofs of the session's threading model (ADR-0001), ported from
//! the session-model spike (`spikes/session-model/tests/send_proofs.rs` and `lint_proof.rs`):
//! every session future is `Send`, handles cross tasks, and clippy rejects a `Doc` guard held
//! across `.await`.

use super::common::*;
use ravendb_client::documents::session::SessionOptions;
use ravendb_client::prelude::*;
use std::sync::Mutex;

fn assert_send<T: Send>(_: &T) {}
fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn handles_and_sessions_are_send_and_sync() {
    assert_send_sync::<Doc<User>>();
    assert_send_sync::<DocumentSession>();
    assert_send_sync::<AdvancedSessionOperations>();
    assert_send_sync::<SessionOptions>();
}

#[tokio::test]
#[ignore = "requires a RavenDB server"]
async fn every_session_future_is_send() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;
    let alice = session.load::<User>("users/1").await?.expect("exists");

    assert_send(&std::future::IntoFuture::into_future(
        session.load::<User>("users/1"),
    ));
    assert_send(&std::future::IntoFuture::into_future(
        session.load::<User>("users/1").include("CompanyId"),
    ));
    assert_send(&std::future::IntoFuture::into_future(
        session.load_many::<User, _, _>(["users/1", "users/2"]),
    ));
    assert_send(&std::future::IntoFuture::into_future(
        session.advanced().load_starting_with::<User>("users/"),
    ));
    assert_send(&session.store(User::new("x")));
    assert_send(&session.advanced().refresh(&alice));
    assert_send(&session.advanced().exists("users/1"));
    assert_send(
        &session
            .advanced()
            .conditional_load::<User>("users/1", "A:1"),
    );
    assert_send(&session.save_changes());
    store.close().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a RavenDB server"]
async fn sessions_run_in_spawned_tasks() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    let mut tasks = Vec::new();
    for i in 0..8 {
        let store = store.clone();
        tasks.push(tokio::spawn(async move {
            let mut session = store.open_session()?;
            let user = session.store(User::new(&format!("Tracked {i}"))).await?;
            session.save_changes().await?;
            user.modify(|u| u.visits += 1);
            session.save_changes().await?;
            Ok::<_, Error>(user.id().expect("an id"))
        }));
    }
    for task in tasks {
        let id = task.await??;
        assert_eq!(raw(&store, &id).await?.expect("stored")["Visits"], 1);
    }
    store.close().await;
    Ok(())
}

/// A `Doc<T>` can be moved into another task; the session still sees the change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a RavenDB server"]
async fn doc_handles_cross_tasks() -> TestResult {
    let db = database().await?;
    let store = db.store()?;
    seed(&store).await?;
    let mut session = store.open_session()?;
    let alice = session.load::<User>("users/1").await?.expect("exists");

    let moved = alice.clone();
    tokio::spawn(async move { moved.modify(|u| u.visits = 42) }).await?;

    assert!(session.advanced().has_changes());
    session.save_changes().await?;
    assert_eq!(raw(&store, "users/1").await?.expect("stored")["Visits"], 42);
    store.close().await;
    Ok(())
}

/// `DocMut` is an alias of the std write guard, so clippy's default `await_holding_lock`
/// catches it with no configuration, in any crate. `#[expect]` turns a lint that does *not*
/// fire into a warning, which `-D warnings` makes an error: `cargo clippy --all-targets -- -D
/// warnings` passes only if the lint fires.
#[expect(
    clippy::await_holding_lock,
    reason = "exists to prove the lint fires for Doc<T> guards"
)]
pub async fn doc_guard_across_await(session: &mut DocumentSession, user: &Doc<User>) {
    let mut guard = user.write();
    guard.name.push('!');
    let _ = session.save_changes().await;
}

/// The same for a read guard.
#[expect(
    clippy::await_holding_lock,
    reason = "exists to prove the lint fires for Doc<T> read guards"
)]
pub async fn doc_read_guard_across_await(session: &mut DocumentSession, user: &Doc<User>) {
    let guard = user.read();
    let _ = session.save_changes().await;
    assert!(!guard.name.is_empty());
}

/// A std guard: caught by `await_holding_lock`.
#[expect(
    clippy::await_holding_lock,
    reason = "exists to prove the lint fires for std guards"
)]
pub async fn std_guard_across_await(counter: &Mutex<u32>) {
    let mut guard = counter.lock().unwrap_or_else(|e| e.into_inner());
    tokio::task::yield_now().await;
    *guard += 1;
}

#[test]
fn lint_proofs_are_compiled() {
    // The proof is the clippy run; this only keeps the functions referenced.
    let _ = (
        doc_guard_across_await,
        doc_read_guard_across_await,
        std_guard_across_await,
    );
}
