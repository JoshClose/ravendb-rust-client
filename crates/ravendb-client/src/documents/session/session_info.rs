//! Port of `SessionInfo` (`Raven.Client/Documents/Session/SessionInfo.cs`).
//!
//! The session creates one per session ([`SessionInfo::for_session`]), with the context from
//! the conventions' `LoadBalancerPerSessionContextSelector`, which C# asks for the first
//! time the session id is read.

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::{LoadBalanceBehavior, ReadBalanceBehavior, RequestExecutor, ServerNode};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

/// C#'s `[ThreadStatic] _clientSessionIdCounter`. Process-wide here: async tasks move between
/// threads, and only the spread of ids matters.
static CLIENT_SESSION_ID_COUNTER: AtomicI32 = AtomicI32::new(0);

#[derive(Debug, Default)]
struct SessionId {
    id: Option<i32>,
    used: bool,
}

/// Per-session state the request executor uses: the session id for load balancing, the
/// last cluster transaction index, and whether caching is off.
#[derive(Debug, Default)]
pub struct SessionInfo {
    session_id: Mutex<SessionId>,
    load_balancer_context_seed: i32,
    use_session_context: bool,
    can_use_load_balance_behavior: AtomicBool,
    last_cluster_transaction_index: Mutex<Option<i64>>,
    no_caching: AtomicBool,
    async_command_running: AtomicBool,
    cluster_transaction_id: Mutex<Option<String>>,
}

impl SessionInfo {
    /// Session info for default conventions. The session id is drawn from a counter when it
    /// is first used.
    pub fn new() -> Self {
        Self::default()
    }

    /// Session info for a session whose executor has the given conventions: the session
    /// context is hashed with their `load_balancer_context_seed`, and
    /// [`set_context`](Self::set_context) enables `LoadBalanceBehavior::UseSessionContext`
    /// when they use it. Pass the executor's conventions
    /// ([`RequestExecutor::conventions`]), which include the server's client configuration.
    pub fn from_conventions(conventions: &DocumentConventions) -> Self {
        Self {
            load_balancer_context_seed: conventions.load_balancer_context_seed(),
            use_session_context: conventions.load_balance_behavior()
                == LoadBalanceBehavior::UseSessionContext,
            ..Self::default()
        }
    }

    /// Port of `SessionInfo(session, options, documentStore, asyncCommandRunning)`: the info
    /// of a session on `database`. The session context comes from the conventions'
    /// [`load_balancer_per_session_context_selector`](DocumentConventions::load_balancer_per_session_context_selector)
    /// (still replaceable with [`set_context`](Self::set_context) until the id is used).
    pub(crate) fn for_session(
        conventions: &DocumentConventions,
        database: &str,
        no_caching: bool,
        last_cluster_transaction_index: Option<i64>,
    ) -> Self {
        let info = Self::from_conventions(conventions);
        if let Some(context) = conventions.load_balancer_per_session_context_selector(database) {
            if info.use_session_context {
                info.can_use_load_balance_behavior
                    .store(true, Ordering::Relaxed);
            }
            let id = info.compute_session_id(Some(&context));
            lock(&info.session_id).id = Some(id);
        }
        info.set_last_cluster_transaction_index(last_cluster_transaction_index);
        info.set_no_caching(no_caching);
        info
    }

    /// Session info with the given session id. `can_use_load_balance_behavior` says whether
    /// the id came from a session context, so `LoadBalanceBehavior::UseSessionContext`
    /// applies.
    pub fn with_session_id(session_id: i32, can_use_load_balance_behavior: bool) -> Self {
        Self {
            session_id: Mutex::new(SessionId {
                id: Some(session_id),
                used: false,
            }),
            can_use_load_balance_behavior: AtomicBool::new(can_use_load_balance_behavior),
            ..Self::default()
        }
    }

    /// Port of `SessionId`: the id used to pick a node with `RoundRobin` and
    /// `UseSessionContext`. Reading it fixes it: the context can't change afterwards.
    pub fn session_id(&self) -> i32 {
        let mut state = lock(&self.session_id);
        if state.id.is_none() {
            state.id = Some(self.compute_session_id(None));
        }
        state.used = true;
        state.id.unwrap_or_default()
    }

    /// Port of `SetContext`: derives the session id from `session_key`, so sessions with the
    /// same context go to the same node (with `LoadBalanceBehavior::UseSessionContext`).
    ///
    /// Fails if the key is blank, or if the session id was already used.
    pub fn set_context(&self, session_key: &str) -> Result<()> {
        if session_key.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Session key cannot be null or whitespace. (Parameter 'sessionKey')",
            ));
        }
        self.set_context_internal(Some(session_key))?;
        if self.use_session_context {
            self.can_use_load_balance_behavior
                .store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Port of `SetContextInternal`.
    fn set_context_internal(&self, session_key: Option<&str>) -> Result<()> {
        let mut state = lock(&self.session_id);
        if state.used {
            return Err(Error::invalid_operation(
                "Unable to set the session context after it has already been used. The session context can only be modified before it is utilized.",
            ));
        }
        state.id = Some(self.compute_session_id(session_key));
        Ok(())
    }

    fn compute_session_id(&self, session_key: Option<&str>) -> i32 {
        match session_key {
            None => CLIENT_SESSION_ID_COUNTER
                .fetch_add(1, Ordering::Relaxed)
                .wrapping_add(1),
            // C# casts the unsigned hash to int.
            Some(key) => {
                xxhash_rust::xxh32::xxh32(key.as_bytes(), self.load_balancer_context_seed as u32)
                    as i32
            }
        }
    }

    /// Port of `CanUseLoadBalanceBehavior`.
    pub fn can_use_load_balance_behavior(&self) -> bool {
        self.can_use_load_balance_behavior.load(Ordering::Relaxed)
    }

    /// Port of `GetCurrentSessionNode`: the node the executor picks for this session's read
    /// requests.
    pub async fn current_session_node(&self, executor: &RequestExecutor) -> Result<ServerNode> {
        let conventions = executor.conventions();
        if conventions.load_balance_behavior() == LoadBalanceBehavior::UseSessionContext
            && self.can_use_load_balance_behavior()
        {
            return Ok(executor.node_by_session_id(self.session_id()).await?.1);
        }
        let (_, node) = match conventions.read_balance_behavior() {
            ReadBalanceBehavior::RoundRobin => {
                executor.node_by_session_id(self.session_id()).await?
            }
            ReadBalanceBehavior::FastestNode => executor.fastest_node().await?,
            _ => executor.preferred_node().await?,
        };
        Ok(node)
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

    #[test]
    fn sessions_without_context_get_consecutive_ids() {
        let a = SessionInfo::new().session_id();
        let b = SessionInfo::new().session_id();
        assert_ne!(a, b);
    }

    // Behavior of RavenDB_14978 (Node.js client test, MIT): the same context gives the same
    // session id; another context, another id.
    #[test]
    fn contexts_hash_to_session_ids_with_the_seed() {
        let conventions = DocumentConventions::builder()
            .load_balance_behavior(LoadBalanceBehavior::UseSessionContext)
            .build()
            .unwrap();
        let s1 = SessionInfo::from_conventions(&conventions);
        assert!(!s1.can_use_load_balance_behavior());
        s1.set_context("users/1").unwrap();
        assert!(s1.can_use_load_balance_behavior());
        let s2 = SessionInfo::from_conventions(&conventions);
        s2.set_context("users/1").unwrap();
        assert_eq!(s1.session_id(), s2.session_id());
        assert_eq!(
            s1.session_id(),
            xxhash_rust::xxh32::xxh32(b"users/1", 0) as i32
        );
        let s3 = SessionInfo::from_conventions(&conventions);
        s3.set_context("users/2").unwrap();
        assert_ne!(s3.session_id(), s2.session_id());

        let seeded = SessionInfo::from_conventions(
            &conventions
                .to_builder()
                .load_balancer_context_seed(7)
                .build()
                .unwrap(),
        );
        seeded.set_context("users/1").unwrap();
        assert_ne!(seeded.session_id(), s1.session_id());

        // Without UseSessionContext, a context doesn't enable session-context balancing.
        let plain = SessionInfo::from_conventions(&DocumentConventions::default());
        plain.set_context("users/1").unwrap();
        assert!(!plain.can_use_load_balance_behavior());
    }

    #[test]
    fn the_context_is_fixed_once_used_and_must_not_be_blank() {
        let info = SessionInfo::new();
        assert!(matches!(
            info.set_context("  "),
            Err(Error::InvalidArgument { .. })
        ));
        info.set_context("a").unwrap();
        info.set_context("b").unwrap();
        let _ = info.session_id();
        assert!(matches!(
            info.set_context("c"),
            Err(Error::InvalidOperation { message, .. })
                if message.starts_with("Unable to set the session context after it has already been used.")
        ));
    }
}
