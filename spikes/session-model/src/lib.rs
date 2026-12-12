//! ADR-001 spike: two designs for the session (unit of work) over an in-memory fake server.
//!
//! - [`tracked`]: design (a), tracked handles (`Doc<T>`).
//! - [`owned`]: design (b), owned values (`T`, with `store()` to update).
//! - [`common`]: what both share (the diff, metadata, unknown-field preservation, events).
//! - [`server`]: the fake server.
//!
//! The same user scenarios are written against both designs in `tests/a_tracked.rs` and
//! `tests/b_owned.rs` (same test names, same order). `tests/send_proofs.rs` proves the futures
//! are `Send`; `tests/lint_proof.rs` proves clippy catches a guard held across `.await`;
//! `examples/diff_cost.rs` measures save/diff cost with thousands of tracked documents.
//!
//! # Compile-time proofs
//!
//! A `Doc<T>` guard held across `.await` makes the future `!Send`, so it can't be spawned:
//!
//! ```compile_fail
//! use session_model_spike::{model::{seeded, User}, tracked::Session};
//! let (_server, store) = seeded();
//! let task = async move {
//!     let mut session = Session::open(&store);
//!     let user = session.load::<User>("users/1").await.unwrap().unwrap();
//!     let mut guard = user.write();
//!     guard.name = "Alicia".into();
//!     session.save_changes().await.unwrap(); // `guard` is still alive here
//! };
//! fn spawnable<F: std::future::Future + Send>(_: F) {}
//! spawnable(task);
//! ```
//!
//! The same code with the guard scoped (or with `modify`) compiles:
//!
//! ```
//! use session_model_spike::{model::{seeded, User}, tracked::Session};
//! let (_server, store) = seeded();
//! let task = async move {
//!     let mut session = Session::open(&store);
//!     let user = session.load::<User>("users/1").await.unwrap().unwrap();
//!     {
//!         let mut guard = user.write();
//!         guard.name = "Alicia".into();
//!     }
//!     user.modify(|u| u.visits += 1);
//!     session.save_changes().await.unwrap();
//! };
//! fn spawnable<F: std::future::Future + Send>(_: F) {}
//! spawnable(task);
//! ```
//!
//! A subtler case: a guard created as a temporary in the argument of an awaited call lives to
//! the end of the statement, so it is held across the `.await`. It is rejected the same way
//! (and clippy's `await_holding_lock` flags it even where `Send` isn't required):
//!
//! ```compile_fail
//! use session_model_spike::{model::{seeded, Company, User}, tracked::Session};
//! let (_server, store) = seeded();
//! let task = async move {
//!     let mut session = Session::open(&store);
//!     let alice = session.load::<User>("users/1").await.unwrap().unwrap();
//!     let _acme = session
//!         .load::<Company>(alice.read().company_id.as_deref().unwrap())
//!         .await;
//! };
//! fn spawnable<F: std::future::Future + Send>(_: F) {}
//! spawnable(task);
//! ```
//!
//! The fix is to copy what you need out of the guard first:
//! `let company_id = alice.read().company_id.clone().unwrap();`
//!
//! # Rejected: entities borrowed from the session
//!
//! The most direct translation of C#, `load(&mut self) -> &mut T`, can't hold two loaded
//! entities at once, nor call the session while one is borrowed:
//!
//! ```compile_fail,E0499
//! struct BorrowingSession { docs: Vec<String> }
//! impl BorrowingSession {
//!     fn load(&mut self, i: usize) -> &mut String { &mut self.docs[i] }
//! }
//! let mut session = BorrowingSession { docs: vec!["a".into(), "b".into()] };
//! let first = session.load(0);
//! let second = session.load(1); // second mutable borrow of `session`
//! first.push('!');
//! second.push('!');
//! ```

#![forbid(unsafe_code)]

pub mod common;
pub mod model;
pub mod owned;
pub mod server;
pub mod tracked;
