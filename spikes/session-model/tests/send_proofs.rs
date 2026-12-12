//! Compile-time proof that both designs work in spawned tokio tasks: every session future is
//! `Send`, and handles (design a) can cross tasks.

use session_model_spike::common::Error;
use session_model_spike::model::{User, seeded};
use session_model_spike::{owned, tracked};

fn assert_send<T: Send>(_: &T) {}
fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn handles_and_sessions_are_send_and_sync() {
    assert_send_sync::<tracked::Doc<User>>();
    assert_send_sync::<tracked::Session>();
    assert_send_sync::<owned::Session>();
}

#[tokio::test]
async fn every_session_future_is_send() {
    let (_server, store) = seeded();

    let mut a = tracked::Session::open(&store);
    let alice = a.load::<User>("users/1").await.unwrap().unwrap();
    assert_send(&a.load::<User>("users/1"));
    assert_send(&a.load_with_includes::<User>("users/1", &["CompanyId"]));
    assert_send(&a.query::<User>(None));
    assert_send(&a.store(User::new("x")));
    assert_send(&a.refresh(&alice));
    assert_send(&a.save_changes());

    let mut b = owned::Session::open(&store);
    let mut bob = b.load::<User>("users/2").await.unwrap().unwrap();
    assert_send(&b.load::<User>("users/1"));
    assert_send(&b.load_with_includes::<User>("users/1", &["CompanyId"]));
    assert_send(&b.query::<User>(None));
    assert_send(&b.store(&mut bob));
    assert_send(&b.refresh::<User>("users/2"));
    assert_send(&b.save_changes());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sessions_run_in_spawned_tasks() {
    let (server, store) = seeded();
    let mut tasks = Vec::new();
    for i in 0..8 {
        let store_a = store.clone();
        tasks.push(tokio::spawn(async move {
            let mut session = tracked::Session::open(&store_a);
            let user = session.store(User::new(&format!("Tracked {i}"))).await?;
            session.save_changes().await?;
            user.modify(|u| u.visits += 1);
            session.save_changes().await?;
            Ok::<_, Error>(())
        }));
        let store_b = store.clone();
        tasks.push(tokio::spawn(async move {
            let mut session = owned::Session::open(&store_b);
            let mut user = User::new(&format!("Owned {i}"));
            session.store(&mut user).await?;
            session.save_changes().await?;
            user.visits += 1;
            session.store(&mut user).await?;
            session.save_changes().await?;
            Ok::<_, Error>(())
        }));
    }
    for task in tasks {
        task.await.unwrap().unwrap();
    }
    assert_eq!(server.len(), 3 + 16);
}

/// A `Doc<T>` can be moved into another task; the session still tracks the change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn doc_handles_cross_tasks() {
    let (server, store) = seeded();
    let mut session = tracked::Session::open(&store);
    let alice = session.load::<User>("users/1").await.unwrap().unwrap();

    let moved = alice.clone();
    tokio::spawn(async move { moved.modify(|u| u.visits = 42) })
        .await
        .unwrap();

    assert!(session.has_changes());
    session.save_changes().await.unwrap();
    assert_eq!(server.raw("users/1").unwrap()["Visits"], 42);
}
