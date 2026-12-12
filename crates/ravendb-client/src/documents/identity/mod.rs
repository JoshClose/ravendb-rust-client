//! Port of `Raven.Client.Documents.Identity`: HiLo document ids such as `users/1-A`.
//!
//! A [`HiLoIdGenerator`] reserves a range of numbers for one id prefix (the HiLo tag, such as
//! `users`) with [`NextHiLoCommand`](crate::documents::commands::NextHiLoCommand) and hands
//! them out without talking to the server until the range is used up.
//! [`MultiTypeHiLoIdGenerator`] keeps one per collection of a database and
//! [`MultiDatabaseHiLoIdGenerator`] one of those per database; the store creates the last one
//! at initialization and returns unused ranges when it closes.
//!
//! The C# classes are `AsyncHiLoIdGenerator`, `AsyncMultiTypeHiLoIdGenerator` and
//! `AsyncMultiDatabaseHiLoIdGenerator`; `IHiLoIdGenerator` is the interface of the last
//! one, which [`DocumentStore::hilo_id_generator`](crate::DocumentStore::hilo_id_generator)
//! returns. [`GenerateEntityIdOnTheClient`] reads, generates and writes entity ids for the
//! session. C#'s `AsyncDocumentIdGeneration` isn't ported: it defers id generation for the
//! synchronous `Store` overload of the async session, and the Rust session's `store` is
//! async and generates the id before it returns.

mod generate_entity_id_on_the_client;
mod hilo_id_generator;
mod hilo_result;
mod multi_database_hilo_id_generator;
mod multi_type_hilo_id_generator;

pub use generate_entity_id_on_the_client::GenerateEntityIdOnTheClient;
pub use hilo_id_generator::{HiLoIdGenerator, NextId};
pub use hilo_result::{HiLoResult, HiloDocument};
pub use multi_database_hilo_id_generator::MultiDatabaseHiLoIdGenerator;
pub use multi_type_hilo_id_generator::MultiTypeHiLoIdGenerator;

use crate::DocumentStore;
use crate::documents::document_store::WeakDocumentStore;
use crate::exceptions::{Error, Result};

/// How a generator reaches its store. Generators the store creates for itself hold it weakly,
/// so the store and its generators don't keep each other alive.
#[derive(Debug, Clone)]
enum StoreRef {
    Strong(DocumentStore),
    Weak(WeakDocumentStore),
}

impl StoreRef {
    fn get(&self) -> Result<DocumentStore> {
        match self {
            StoreRef::Strong(store) => Ok(store.clone()),
            StoreRef::Weak(store) => store.upgrade().ok_or_else(|| {
                Error::invalid_operation(
                    "The document store has already been disposed and cannot be used",
                )
            }),
        }
    }
}

/// `lock().unwrap()` without the panic: the guarded state stays consistent even if a holder
/// panicked, because no lock is held across user code.
fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
