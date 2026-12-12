//! Port of `Raven.Client/Util/RaftIdGenerator.cs`.

/// Generates the `raft-request-id` that makes cluster (Raft) commands idempotent on retry.
///
/// Commands that C# marks with `IRaftCommand` create one id when they are constructed and
/// return it from [`RavenCommand::raft_unique_request_id`](crate::http::RavenCommand::raft_unique_request_id);
/// the request executor appends it to the query string.
#[derive(Debug, Clone, Copy)]
pub struct RaftIdGenerator;

impl RaftIdGenerator {
    /// A new random id (a GUID in its `D` format, as `Guid.NewGuid().ToString()` gives).
    pub fn new_id() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    /// The "don't care" id (empty). Retrying a command with it may apply the command twice.
    pub fn dont_care_id() -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_ids_are_lowercase_hyphenated_guids_and_unique() {
        let a = RaftIdGenerator::new_id();
        let b = RaftIdGenerator::new_id();
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(a.matches('-').count(), 4);
        assert_eq!(a, a.to_lowercase());
        assert_eq!(RaftIdGenerator::dont_care_id(), "");
    }
}
