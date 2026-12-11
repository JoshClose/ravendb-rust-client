//! Port of `Raven.Client/Http/NodeSelector.cs`: picks the node for each request.
//!
//! The speed-test timer (`ScheduleSpeedTest`'s one-minute `Timer`) is a tokio task holding a
//! weak reference to the selector's state; it stops when the selector is dropped or
//! disposed, or when the runtime shuts down. Without a runtime, scheduling a speed test only
//! switches to the speed-test phase once.

use crate::exceptions::{Error, Result};
use crate::http::{ServerNode, ServerNodeRole, Topology};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;

/// How often C# switches back to the speed-test phase.
const SPEED_TEST_PERIOD: Duration = Duration::from_secs(60);

type SharedState = RwLock<Arc<NodeSelectorState>>;

/// Chooses nodes from a topology, tracking failures per node.
#[derive(Debug)]
pub struct NodeSelector {
    state: Arc<SharedState>,
    /// Set while a speed test is scheduled (C#: `_updateFastestNodeTimer != null`).
    speed_test_scheduled: AtomicBool,
    update_fastest_node_timer: Mutex<Option<tokio::task::AbortHandle>>,
}

impl Drop for NodeSelector {
    fn drop(&mut self) {
        self.dispose();
    }
}

/// Port of `NodeSelector.NodeSelectorState`: replaced as a whole on topology updates.
#[derive(Debug)]
pub(crate) struct NodeSelectorState {
    pub(crate) topology: Arc<Topology>,
    pub(crate) failures: Vec<AtomicI32>,
    pub(crate) fastest_records: Vec<AtomicI32>,
    pub(crate) fastest: AtomicUsize,
    pub(crate) speed_test_mode: AtomicI32,
    pub(crate) unlikely_everyone_faulted_choice_index: AtomicUsize,
}

impl NodeSelectorState {
    fn new(topology: Topology) -> Self {
        let count = topology.nodes.len();
        Self {
            topology: Arc::new(topology),
            failures: (0..count).map(|_| AtomicI32::new(0)).collect(),
            fastest_records: (0..count).map(|_| AtomicI32::new(0)).collect(),
            fastest: AtomicUsize::new(0),
            speed_test_mode: AtomicI32::new(0),
            unlikely_everyone_faulted_choice_index: AtomicUsize::new(0),
        }
    }

    fn with_previous(topology: Topology, previous: &NodeSelectorState) -> Self {
        let state = Self::new(topology);
        let prev_fastest = previous.fastest.load(Ordering::Relaxed);
        let Some(fastest_node) = previous.topology.nodes.get(prev_fastest) else {
            return state;
        };
        match state
            .topology
            .nodes
            .iter()
            .position(|node| node.cluster_tag == fastest_node.cluster_tag)
        {
            // The fastest node is gone: enable speed tests.
            None => state.speed_test_mode.store(2, Ordering::Relaxed),
            Some(index) => {
                state.fastest.store(index, Ordering::Relaxed);
                // Keep testing until 10 records if a speed test was running.
                if previous
                    .fastest_records
                    .get(index)
                    .is_some_and(|r| r.load(Ordering::Relaxed) < 10)
                {
                    state.speed_test_mode.store(
                        previous.speed_test_mode.load(Ordering::Relaxed),
                        Ordering::Relaxed,
                    );
                }
            }
        }
        state
    }

    fn nodes(&self) -> &[ServerNode] {
        &self.topology.nodes
    }

    fn node_when_everyone_marked_as_faulted(&self) -> (usize, ServerNode) {
        let count = self.nodes().len();
        let index = self
            .unlikely_everyone_faulted_choice_index
            .fetch_add(1, Ordering::Relaxed)
            % count;
        (index, self.nodes()[index].clone())
    }
}

impl NodeSelector {
    /// A selector over the given topology.
    pub fn new(topology: Topology) -> Self {
        Self {
            state: Arc::new(RwLock::new(Arc::new(NodeSelectorState::new(topology)))),
            speed_test_scheduled: AtomicBool::new(false),
            update_fastest_node_timer: Mutex::new(None),
        }
    }

    pub(crate) fn state(&self) -> Arc<NodeSelectorState> {
        read_state(&self.state)
    }

    /// The current topology.
    pub fn topology(&self) -> Arc<Topology> {
        self.state().topology.clone()
    }

    /// Port of `OnFailedRequest`: records a failure for the node at `node_index`.
    pub fn on_failed_request(&self, node_index: usize) {
        if let Some(failures) = self.state().failures.get(node_index) {
            failures.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Port of `OnUpdateTopology`: switches to a newer topology (or any topology when
    /// `force_update`). Returns whether it switched.
    pub fn on_update_topology(&self, topology: Topology, force_update: bool) -> bool {
        let mut guard = self
            .state
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.topology.etag >= topology.etag && !force_update {
            return false;
        }
        let state = NodeSelectorState::with_previous(topology, &guard);
        *guard = Arc::new(state);
        true
    }

    /// Port of `GetRequestedNode`: the node with the given cluster tag.
    pub fn requested_node(&self, node_tag: &str) -> Result<(usize, ServerNode)> {
        let state = self.state();
        if let Some(index) = state
            .nodes()
            .iter()
            .position(|node| node.cluster_tag.as_deref() == Some(node_tag))
        {
            return Ok((index, state.nodes()[index].clone()));
        }
        if state.nodes().is_empty() {
            return Err(Error::DatabaseDoesNotExist {
                message: "There are no nodes in the topology.".to_owned(),
            });
        }
        Err(Error::RequestedNodeUnavailable {
            message: format!("Could not find requested node {node_tag}."),
        })
    }

    /// Port of `NodeIsAvailable`: no failures recorded for the node.
    pub fn node_is_available(&self, index: usize) -> bool {
        self.state()
            .failures
            .get(index)
            .is_some_and(|f| f.load(Ordering::Relaxed) == 0)
    }

    /// Port of `GetPreferredNode`: the first member without failures.
    pub fn preferred_node(&self) -> Result<(usize, ServerNode)> {
        Self::preferred_node_internal(&self.state())
    }

    fn preferred_node_internal(state: &NodeSelectorState) -> Result<(usize, ServerNode)> {
        for (i, (node, failures)) in state.nodes().iter().zip(&state.failures).enumerate() {
            if failures.load(Ordering::Relaxed) == 0 && node.server_role == ServerNodeRole::Member {
                return Ok((i, node.clone()));
            }
        }
        Self::unlikely_everyone_faulted_choice(state)
    }

    fn unlikely_everyone_faulted_choice(state: &NodeSelectorState) -> Result<(usize, ServerNode)> {
        // If all are marked as failed, choose the next one so the user gets an error (or
        // recovers).
        if state.nodes().is_empty() {
            return Err(Error::DatabaseDoesNotExist {
                message: "There are no nodes in the topology at all".to_owned(),
            });
        }
        for (i, (node, failures)) in state.nodes().iter().zip(&state.failures).enumerate() {
            if failures.load(Ordering::Relaxed) == 0 {
                return Ok((i, node.clone()));
            }
        }
        Ok(state.node_when_everyone_marked_as_faulted())
    }

    /// Port of `GetNodeBySessionId`: spreads sessions over the members.
    pub fn node_by_session_id(&self, session_id: i32) -> Result<(usize, ServerNode)> {
        let state = self.state();
        let count = state.nodes().len();
        if count == 0 {
            return Err(Error::AllTopologyNodesDown {
                message: "There are no nodes in the topology at all".to_owned(),
                failed_topology: None,
                inner: Vec::new(),
            });
        }
        let index = (session_id % count as i32).unsigned_abs() as usize;
        let available = |i: &usize| {
            state.failures[*i].load(Ordering::Relaxed) == 0
                && state.nodes()[*i].server_role == ServerNodeRole::Member
        };
        if let Some(i) = (index..state.failures.len())
            .chain(0..index)
            .find(available)
        {
            return Ok((i, state.nodes()[i].clone()));
        }
        Self::preferred_node_internal(&state)
    }

    /// Port of `GetFastestNode`.
    pub fn fastest_node(&self) -> Result<(usize, ServerNode)> {
        let state = self.state();
        let fastest = state.fastest.load(Ordering::Relaxed);
        if let (Some(failures), Some(node)) =
            (state.failures.get(fastest), state.nodes().get(fastest))
            && failures.load(Ordering::Relaxed) == 0
            && node.server_role == ServerNodeRole::Member
        {
            return Ok((fastest, node.clone()));
        }
        // Until a new fastest node is selected, use the preferred node.
        self.schedule_speed_test();
        Self::preferred_node_internal(&state)
    }

    /// Port of `RestoreNodeIndex`: clears the failures of the node.
    pub fn restore_node_index(&self, node: &ServerNode) {
        let state = self.state();
        if let Some(index) = state.nodes().iter().position(|n| n == node) {
            state.failures[index].store(0, Ordering::Relaxed);
        }
    }

    /// Port of `InSpeedTestPhase`.
    pub fn in_speed_test_phase(&self) -> bool {
        self.state().speed_test_mode.load(Ordering::Relaxed) > 1
    }

    /// Port of `RecordFastest`: counts a win for the node in a speed test.
    pub fn record_fastest(&self, index: usize, node: &ServerNode) {
        let state = self.state();
        // Verify that things didn't move while the fastest node was being computed.
        let (Some(records), Some(current)) =
            (state.fastest_records.get(index), state.nodes().get(index))
        else {
            return;
        };
        if current != node {
            return;
        }
        if records.fetch_add(1, Ordering::Relaxed) + 1 >= 10 {
            self.select_fastest(&state, index);
            return;
        }
        if state.speed_test_mode.fetch_add(1, Ordering::Relaxed) < (state.nodes().len() * 10) as i32
        {
            return;
        }
        // Too many concurrent speed tests are happening.
        let max_index = Self::find_max_index(&state);
        self.select_fastest(&state, max_index);
    }

    fn find_max_index(state: &NodeSelectorState) -> usize {
        let mut max_index = 0;
        let mut max_value = 0;
        for (i, record) in state.fastest_records.iter().enumerate() {
            let value = record.load(Ordering::Relaxed);
            if max_value >= value {
                continue;
            }
            max_index = i;
            max_value = value;
        }
        max_index
    }

    fn select_fastest(&self, state: &NodeSelectorState, index: usize) {
        state.fastest.store(index, Ordering::Relaxed);
        state.speed_test_mode.store(0, Ordering::Relaxed);
        self.schedule_speed_test();
    }

    fn switch_to_speed_test_phase(&self) {
        switch_to_speed_test_phase(&self.state());
    }

    /// Port of `ScheduleSpeedTest`: switches to the speed-test phase now and every minute
    /// after (on the current tokio runtime, if any).
    pub fn schedule_speed_test(&self) {
        if self.speed_test_scheduled.swap(true, Ordering::AcqRel) {
            return;
        }
        self.switch_to_speed_test_phase();
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let state: Weak<SharedState> = Arc::downgrade(&self.state);
        let task = runtime.spawn(async move {
            let start = tokio::time::Instant::now() + SPEED_TEST_PERIOD;
            let mut timer = tokio::time::interval_at(start, SPEED_TEST_PERIOD);
            loop {
                timer.tick().await;
                let Some(state) = state.upgrade() else {
                    return;
                };
                switch_to_speed_test_phase(&read_state(&state));
            }
        });
        let previous = lock(&self.update_fastest_node_timer).replace(task.abort_handle());
        if let Some(previous) = previous {
            previous.abort();
        }
    }

    /// Port of `DisableFastestNodeReadBalance`: stops speed tests, used when the server's
    /// client configuration turns `FastestNode` off.
    pub(crate) fn disable_fastest_node_read_balance(&self) {
        if let Some(timer) = lock(&self.update_fastest_node_timer).take() {
            timer.abort();
        }
        if !self.speed_test_scheduled.swap(false, Ordering::AcqRel) {
            return;
        }
        let state = self.state();
        state.speed_test_mode.store(0, Ordering::Relaxed);
        for record in &state.fastest_records {
            record.store(0, Ordering::Relaxed);
        }
    }

    /// Port of `Dispose`: stops the speed-test timer.
    pub(crate) fn dispose(&self) {
        if let Some(timer) = lock(&self.update_fastest_node_timer).take() {
            timer.abort();
        }
    }
}

fn read_state(state: &SharedState) -> Arc<NodeSelectorState> {
    state
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Port of `SwitchToSpeedTestPhase`.
fn switch_to_speed_test_phase(state: &NodeSelectorState) {
    if state
        .speed_test_mode
        .compare_exchange(0, 1, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    for record in &state.fastest_records {
        record.store(0, Ordering::Relaxed);
    }
    state.speed_test_mode.fetch_add(1, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(tag: &str, role: ServerNodeRole) -> ServerNode {
        ServerNode::new(format!("http://{tag}"), "db")
            .with_cluster_tag(tag)
            .with_server_role(role)
    }

    fn selector() -> NodeSelector {
        NodeSelector::new(Topology::new(
            1,
            vec![
                node("A", ServerNodeRole::Member),
                node("B", ServerNodeRole::Member),
                node("C", ServerNodeRole::Rehab),
            ],
        ))
    }

    #[test]
    fn prefers_the_first_healthy_member() {
        let s = selector();
        assert_eq!(s.preferred_node().unwrap().0, 0);
        s.on_failed_request(0);
        assert_eq!(s.preferred_node().unwrap().0, 1);
        s.on_failed_request(1);
        // No healthy member: the first node without failures, whatever its role.
        assert_eq!(s.preferred_node().unwrap().0, 2);
        s.on_failed_request(2);
        // Everyone failed: rotate.
        let first = s.preferred_node().unwrap().0;
        let second = s.preferred_node().unwrap().0;
        assert_ne!(first, second);
        s.restore_node_index(&node("A", ServerNodeRole::Member));
        assert!(s.node_is_available(0));
        assert_eq!(s.preferred_node().unwrap().0, 0);
    }

    #[test]
    fn finds_requested_nodes_and_reports_missing_ones() {
        let s = selector();
        assert_eq!(s.requested_node("B").unwrap().0, 1);
        assert!(matches!(
            s.requested_node("Z"),
            Err(Error::RequestedNodeUnavailable { message, .. }) if message == "Could not find requested node Z."
        ));
        let empty = NodeSelector::new(Topology::new(1, vec![]));
        assert!(matches!(
            empty.requested_node("A"),
            Err(Error::DatabaseDoesNotExist { .. })
        ));
        assert!(matches!(
            empty.preferred_node(),
            Err(Error::DatabaseDoesNotExist { .. })
        ));
        assert!(matches!(
            empty.node_by_session_id(1),
            Err(Error::AllTopologyNodesDown { .. })
        ));
    }

    #[test]
    fn spreads_sessions_over_members() {
        let s = selector();
        assert_eq!(s.node_by_session_id(0).unwrap().0, 0);
        assert_eq!(s.node_by_session_id(1).unwrap().0, 1);
        // Index 2 is not a member: wrap around.
        assert_eq!(s.node_by_session_id(2).unwrap().0, 0);
        assert_eq!(s.node_by_session_id(-1).unwrap().0, 1);
    }

    #[test]
    fn updates_only_to_newer_topologies_unless_forced() {
        let s = selector();
        assert!(!s.on_update_topology(Topology::new(1, vec![]), false));
        assert!(s.on_update_topology(
            Topology::new(2, vec![node("B", ServerNodeRole::Member)]),
            false
        ));
        assert_eq!(s.topology().etag, 2);
        assert!(s.on_update_topology(Topology::new(1, vec![]), true));
        assert_eq!(s.topology().etag, 1);
    }

    #[test]
    fn records_the_fastest_node() {
        let s = selector();
        s.schedule_speed_test();
        assert!(s.in_speed_test_phase());
        for _ in 0..10 {
            s.record_fastest(1, &node("B", ServerNodeRole::Member));
        }
        assert!(!s.in_speed_test_phase());
        assert_eq!(s.fastest_node().unwrap().0, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn speed_tests_repeat_every_minute_until_disabled() {
        let s = selector();
        s.schedule_speed_test();
        assert!(s.in_speed_test_phase());
        for _ in 0..10 {
            s.record_fastest(1, &node("B", ServerNodeRole::Member));
        }
        assert!(!s.in_speed_test_phase());
        tokio::time::sleep(SPEED_TEST_PERIOD + Duration::from_millis(10)).await;
        assert!(s.in_speed_test_phase(), "the timer starts a new speed test");

        s.disable_fastest_node_read_balance();
        assert!(!s.in_speed_test_phase());
        tokio::time::sleep(SPEED_TEST_PERIOD * 2).await;
        assert!(!s.in_speed_test_phase(), "no timer after disabling");

        // Dropping the selector stops its timer.
        s.schedule_speed_test();
        let state = Arc::downgrade(&s.state);
        drop(s);
        tokio::time::sleep(SPEED_TEST_PERIOD * 2).await;
        assert!(state.upgrade().is_none());
    }
}
