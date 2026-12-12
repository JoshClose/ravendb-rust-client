//! Port of `Raven.Client.Documents.Session.Operations`: the request-building and
//! result-applying halves of the session's operations. Each operation creates the command
//! (synchronously, from session state), the session awaits it, and the operation applies the
//! result (synchronously again), so no entity is locked across an `.await`.

pub(crate) mod batch_operation;
pub(crate) mod lazy;
pub(crate) mod load_operation;
pub(crate) mod load_starting_with_operation;
pub(crate) mod multi_get_operation;
pub(crate) mod query_operation;
pub(crate) mod stream_operation;
