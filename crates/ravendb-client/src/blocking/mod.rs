//! A synchronous API over the async client, like `reqwest::blocking` (ADR-0005, ADR-0013).
//! Enable it with the `blocking` cargo feature.
//!
//! ```no_run
//! use ravendb_client::blocking::DocumentStore;
//! # use ravendb_client::Document;
//! # use serde::{Deserialize, Serialize};
//! # #[derive(Debug, Serialize, Deserialize, Document)]
//! # #[serde(rename_all = "PascalCase")]
//! # struct User { #[serde(default)] id: Option<String>, name: String }
//!
//! # fn main() -> ravendb_client::Result<()> {
//! let store = DocumentStore::builder()
//!     .urls(["http://localhost:8080"])
//!     .database("Northwind")
//!     .initialize()?;
//!
//! let mut session = store.open_session()?;
//! let user = session.store(User { id: None, name: "John".into() })?;
//! session.save_changes()?;
//!
//! let mut session = store.open_session()?;
//! let loaded = session.load::<User>(user.id().unwrap()).wait()?;
//! let johns = session
//!     .query::<User>()
//!     .where_equals("Name", "John")
//!     .to_list()?;
//! # Ok(()) }
//! ```
//!
//! # How it maps to the async API
//!
//! - The types have the same names, at the same paths under `blocking`:
//!   [`documents::session::DocumentQuery`] wraps
//!   [`crate::documents::session::DocumentQuery`]. The everyday ones are re-exported here
//!   and in [`prelude`].
//! - An `async fn` becomes a plain `fn`: `session.save_changes()?`.
//! - A request builder the async API finishes with `.await` keeps its option methods and is
//!   finished with `.wait()`: `session.load::<User>(id).include("CompanyId").wait()?`.
//!   Query builders run with their terminal methods (`to_list`, `first`, `single`, `count`,
//!   `any`, `execute`).
//! - Streams are [`Iterator`]s (query and document streams, Changes API subscriptions,
//!   attachment contents, which are also [`std::io::Read`]); `AsyncWrite` and `AsyncRead`
//!   arguments are [`std::io::Write`] and [`std::io::Read`].
//! - Types without async methods are shared with the async API: [`Doc`](crate::Doc), the
//!   operations and commands, [`SessionOptions`](crate::documents::session::SessionOptions),
//!   [`IncludeBuilder`](crate::documents::session::IncludeBuilder), results and options.
//! - The Changes API offers both an iterator and a callback on a background thread
//!   ([`documents::changes::ChangesSubscription`]); a subscription worker runs a synchronous
//!   processor on a thread of its own ([`documents::subscriptions::SubscriptionWorker::run`]).
//! - [`DocumentStore::as_async`] and [`DocumentStore::block_on`] run any part of the async
//!   API that has no blocking form (the smuggler, raw commands) on the store's runtime.
//!
//! # The runtime
//!
//! Each [`DocumentStore`] starts a Tokio runtime with two worker threads. Every object made
//! from the store (sessions, executors, changes, workers, bulk inserts, streams) shares it, and
//! the runtime keeps the store's background work going between calls: connection pools,
//! topology updates, the Changes API connection and subscription workers. Each blocking call
//! runs its request on the calling thread. When the last of these objects is dropped, the
//! store is closed (as [`DocumentStore::close`] does) and the runtime stops.
//!
//! # Don't call it from async code
//!
//! A blocking call **panics** when the thread has a Tokio runtime context: inside an async
//! function or task, in `tokio::task::spawn_blocking`, or in a `Handle::enter` scope. In async
//! code use the async API ([`crate::DocumentStore`]) and `.await` it, or call the blocking
//! API from a thread outside the runtime. For the same reason, handlers the async API runs
//! inside its runtime (session events, `on_error`, `on_progress`, the subscription hooks)
//! must not call the blocking API. The callbacks of
//! [`ChangesSubscription::subscribe`](documents::changes::ChangesSubscription::subscribe) and
//! subscription processors run on threads of their own and may.

pub mod documents;
pub mod prelude;
mod runtime;
pub mod server_wide;

pub use documents::session::DocumentSession;
pub use documents::{DocumentStore, DocumentStoreBuilder};

/// Forwards option methods that return `Self` to the wrapped async builder (the `inner`
/// field), keeping the facade's other fields. Each method gets a doc comment that links to
/// the async method.
macro_rules! forward_builder {
    ($async:ident { $(
        $(#[$attr:meta])*
        fn $name:ident $(<$($generic:ident),+>)? ( $($arg:ident : $ty:ty),* $(,)? )
            $(where [$($bounds:tt)*])?;
    )* }) => {
        $(
            #[doc = concat!(
                "Same as [`", stringify!($name), "`](", stringify!($async), "::",
                stringify!($name), ") in the async API."
            )]
            $(#[$attr])*
            pub fn $name $(<$($generic),+>)? (self, $($arg: $ty),*) -> Self
            $(where $($bounds)*)?
            {
                Self {
                    inner: self.inner.$name($($arg),*),
                    ..self
                }
            }
        )*
    };
}
pub(crate) use forward_builder;
