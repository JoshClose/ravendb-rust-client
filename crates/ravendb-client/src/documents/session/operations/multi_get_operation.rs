//! Port of `Raven.Client/Documents/Session/Operations/MultiGetOperation.cs`.

use crate::documents::commands::multi_get::{GetRequest, MultiGetCommand};
use crate::documents::session::AdvancedSessionOperations;

/// Port of `MultiGetOperation.CreateRequest`: the multi-get command for the session's lazy
/// operations, with its `SessionInfo` (so `no_caching` sessions skip the cache).
pub(crate) fn create_request(
    session: &AdvancedSessionOperations,
    requests: Vec<GetRequest>,
) -> MultiGetCommand {
    MultiGetCommand::with_session_info(
        &session.request_executor,
        requests,
        Some(&session.session_info),
    )
}
