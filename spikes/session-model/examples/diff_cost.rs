//! Rough cost of change tracking with many tracked documents.
//!
//! ```text
//! cargo run --release --example diff_cost
//! ```
//!
//! Each run loads N users (about 300 bytes of JSON each) through a query, changes 1 % of them
//! and times the session operations. The fake server's own work (cloning documents) is
//! included in "load" and "save", so those columns are upper bounds for the session.

use std::time::{Duration, Instant};

use session_model_spike::common::SessionOptions;
use session_model_spike::model::{User, seeded_with_users};
use session_model_spike::{owned, tracked};

struct Row {
    load: Duration,
    mark: Duration,
    has_changes_clean: Duration,
    what_changed: Duration,
    save: Duration,
    save_clean: Duration,
    reload: Duration,
}

fn ms(d: Duration) -> String {
    format!("{:.2}", d.as_secs_f64() * 1000.0)
}

fn time<R>(f: impl FnOnce() -> R) -> (R, Duration) {
    let start = Instant::now();
    let r = f();
    (r, start.elapsed())
}

async fn run_tracked(n: usize, dirty_tracking: bool, preserve_missing_properties: bool) -> Row {
    let (_server, store) = seeded_with_users(n);
    let options = SessionOptions {
        dirty_tracking,
        preserve_missing_properties,
        ..SessionOptions::default()
    };
    let mut session = tracked::Session::open_with(&store, options);

    let start = Instant::now();
    let docs = session.query::<User>(None).await.unwrap();
    let load = start.elapsed();

    // The worst case for has_changes is a clean session: nothing to short-circuit on.
    let (clean, has_changes_clean) = time(|| session.has_changes());
    assert!(!clean);

    let (_, mark) = time(|| {
        for doc in docs.iter().step_by(100) {
            doc.modify(|u| u.visits += 1);
        }
    });

    let (changes, what_changed) = time(|| session.what_changed().unwrap());
    assert_eq!(changes.len(), n / 100);

    let start = Instant::now();
    session.save_changes().await.unwrap();
    let save = start.elapsed();

    let start = Instant::now();
    session.save_changes().await.unwrap();
    let save_clean = start.elapsed();

    let start = Instant::now();
    for i in (0..n).step_by(10) {
        session
            .load::<User>(&format!("users/{i}"))
            .await
            .unwrap()
            .unwrap();
    }
    let reload = start.elapsed();

    Row {
        load,
        mark,
        has_changes_clean,
        what_changed,
        save,
        save_clean,
        reload,
    }
}

async fn run_owned(n: usize) -> Row {
    let (_server, store) = seeded_with_users(n);
    let mut session = owned::Session::open(&store);

    let start = Instant::now();
    let mut users = session.query::<User>(None).await.unwrap();
    let load = start.elapsed();

    let (clean, has_changes_clean) = time(|| session.has_changes());
    assert!(!clean);

    let start = Instant::now();
    for user in users.iter_mut().step_by(100) {
        user.visits += 1;
        session.store(user).await.unwrap();
    }
    let mark = start.elapsed();

    let (changes, what_changed) = time(|| session.what_changed());
    assert_eq!(changes.len(), n / 100);

    let start = Instant::now();
    session.save_changes().await.unwrap();
    let save = start.elapsed();

    let start = Instant::now();
    session.save_changes().await.unwrap();
    let save_clean = start.elapsed();

    let start = Instant::now();
    for i in (0..n).step_by(10) {
        session
            .load::<User>(&format!("users/{i}"))
            .await
            .unwrap()
            .unwrap();
    }
    let reload = start.elapsed();

    Row {
        load,
        mark,
        has_changes_clean,
        what_changed,
        save,
        save_clean,
        reload,
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if cfg!(debug_assertions) {
        eprintln!("note: a debug build; use --release for meaningful numbers");
    }
    println!("Times in ms. 1 % of documents changed; \"reload\" loads 10 % of the ids again.\n");
    println!(
        "| docs | design | load (query) | has_changes, clean | mark 1 % changed | what_changed | save_changes | save_changes, clean | reload 10 % |"
    );
    println!("|---:|---|---:|---:|---:|---:|---:|---:|---:|");
    for n in [1_000usize, 5_000, 20_000] {
        let rows = [
            (
                "(a) handles, full diff (C# behavior)",
                run_tracked(n, false, true).await,
            ),
            ("(a) handles, dirty flags", run_tracked(n, true, true).await),
            (
                "(a) dirty flags, unknown fields not preserved",
                run_tracked(n, true, false).await,
            ),
            ("(b) owned values", run_owned(n).await),
        ];
        for (label, r) in rows {
            println!(
                "| {n} | {label} | {} | {} | {} | {} | {} | {} | {} |",
                ms(r.load),
                ms(r.has_changes_clean),
                ms(r.mark),
                ms(r.what_changed),
                ms(r.save),
                ms(r.save_clean),
                ms(r.reload)
            );
        }
    }
}
