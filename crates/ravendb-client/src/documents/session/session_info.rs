//! Port of `SessionInfo` (`Raven.Client/Documents/Session/SessionInfo.cs`).
//!
//! Phase 1 has what the request executor reads. The session (Phase 2) adds the link to the
//! session's context selector (`LoadBalancerPerSessionContextSelector`).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Per-session state the request executor uses: the session id for load balancing, the
/// last cluster transaction index, and whether caching is off.
#[derive(Debug, Default)]
pub struct SessionInfo {
    session_id: Mutex<Option<i32>>,
    can_use_load_balance_behavior: bool,
    last_cluster_transaction_index: Mutex<Option<i64>>,
    no_caching: AtomicBool,
    async_command_running: AtomicBool,
    cluster_transaction_id: Mutex<Option<String>>,
}

impl SessionInfo {
    /// Session info with a random session id (drawn when first used).
    pub fn new() -> Self {
        Self::default()
    }

    /// Session info with the given session id. `can_use_load_balance_behavior` says whether
    /// the id came from a session context, so `LoadBalanceBehavior::UseSessionContext`
    /// applies.
    pub fn with_session_id(session_id: i32, can_use_load_balance_behavior: bool) -> Self {
        Self {
            session_id: Mutex::new(Some(session_id)),
            can_use_load_balance_behavior,
            ..Self::default()
        }
    }

    /// Port of `SessionId`: the id used to pick a node with `RoundRobin` and
    /// `UseSessionContext`.
    pub fn session_id(&self) -> i32 {
        *lock(&self.session_id).get_or_insert_with(|| {
            let bytes = uuid::Uuid::new_v4().into_bytes();
            i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        })
    }

    /// Port of `CanUseLoadBalanceBehavior`.
    pub fn can_use_load_balance_behavior(&self) -> bool {
        self.can_use_load_balance_behavior
    }

    /// Port of `LastClusterTransactionIndex`, sent as `Known-Raft-Index`.
    pub fn last_cluster_transaction_index(&self) -> Option<i64> {
        *lock(&self.last_cluster_transaction_index)
    }

    /// Sets [`last_cluster_transaction_index`](Self::last_cluster_transaction_index).
    pub fn set_last_cluster_transaction_index(&self, index: Option<i64>) {
        *lock(&self.last_cluster_transaction_index) = index;
    }

    /// Port of `NoCaching`: skip the HTTP cache for this session's requests.
    pub fn no_caching(&self) -> bool {
        self.no_caching.load(Ordering::Relaxed)
    }

    /// Sets [`no_caching`](Self::no_caching).
    pub fn set_no_caching(&self, no_caching: bool) {
        self.no_caching.store(no_caching, Ordering::Relaxed);
    }

    /// Port of `AsyncCommandRunning`.
    pub(crate) fn async_command_running(&self) -> bool {
        self.async_command_running.load(Ordering::Acquire)
    }

    pub(crate) fn set_async_command_running(&self, running: bool) {
        self.async_command_running.store(running, Ordering::Release);
    }

    /// Port of `ClusterTransactionId`, from the `Database-Cluster-Transaction-Id` header.
    #[allow(dead_code)]
    pub(crate) fn cluster_transaction_id(&self) -> Option<String> {
        lock(&self.cluster_transaction_id).clone()
    }

    pub(crate) fn set_cluster_transaction_id(&self, id: Option<String>) {
        *lock(&self.cluster_transaction_id) = id;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_ids_are_stable() {
        let info = SessionInfo::new();
        assert_eq!(info.session_id(), info.session_id());
        let info = SessionInfo::with_session_id(7, true);
        assert_eq!(info.session_id(), 7);
        assert!(info.can_use_load_balance_behavior());
        info.set_last_cluster_transaction_index(Some(3));
        assert_eq!(info.last_cluster_transaction_index(), Some(3));
        info.set_cluster_transaction_id(Some("x".into()));
        assert_eq!(info.cluster_transaction_id().as_deref(), Some("x"));
    }
}
