//! Port of `Raven.Client/Http/RequestExecutor.cs` (with `UpdateTopologyParameters`, the
//! `NodeStatus` health checks and `Behaviors/DefaultCommandResponseBehavior.cs`, whose logic is
//! inlined in `handle_response` and `handle_unsuccessful_response`).
//!
//! Background work (C#'s timers) runs as tokio tasks holding a weak reference to the
//! executor: the topology refresh every five minutes, the health checks of failed nodes and
//! the node selector's speed tests. They start on the runtime of the request that needs them,
//! stop with [`RequestExecutor::close`] or when the executor is dropped, and die with their
//! runtime.
//!
//! Not ported: `ForTestingPurposes`, `ForgetAbout`, `ConfigureHttpMessageHandler`,
//! `UpdateConnectionLimit` (.NET's `ServicePointManager`), the static
//! `RemoteCertificateValidationCallback` (use [`Certificate::with_trusted_ca`]), and
//! `ThrowIfClientException` (.NET handler exceptions). `AggressiveCaching` (an `AsyncLocal`
//! in C#) is [`RequestExecutor::aggressive_caching`]: the innermost task-local scope for the
//! executor, else an executor-wide value (ADR-0009).

use crate::constants::{self, headers};
use crate::documents::changes::ChangesFactory;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::configuration::GetClientConfigurationCommand;
use crate::documents::operations::database_health_check::{
    DatabaseHealthCheckCommand, StatisticsHealthCheckCommand,
};
use crate::documents::session::SessionInfo;
use crate::exceptions::{Error, Result, dispatcher};
use crate::http::events::{
    BeforeRequestEventArgs, ClientConfigurationChangedEventArgs, EventHandle, ExecutorEvents,
    FailedRequestEventArgs, SucceedRequestEventArgs, TopologyUpdatedEventArgs,
};
use crate::http::executor_conventions::ExecutorConventions;
use crate::http::http_client_factory::{self, HttpClientCacheKey, SendError};
use crate::http::topology::topology_hash;
use crate::http::topology_local_cache;
use crate::http::{
    AggressiveCacheMode, AggressiveCacheOptions, Certificate, HttpCache, HttpCompressionAlgorithm,
    LoadBalanceBehavior, NodeSelector, RavenCommand, RavenRequest, RavenResponse,
    ReadBalanceBehavior, ReleaseCacheItem, RequestBody, ResponseType, ServerNode, ServerNodeRole,
    Topology,
};
use crate::server_wide::commands::{
    GetClusterTopologyCommand, GetDatabaseTopologyCommand, GetNodeInfoCommand, GetTcpInfoCommand,
};
use crate::util::unescape_data_string;
use futures_util::StreamExt as _;
use futures_util::stream::FuturesUnordered;
use http::header::{HeaderName, HeaderValue};
use http::{Method, StatusCode};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::io::Write as _;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, RwLock, Weak};
use std::time::Duration;
use uuid::Uuid;

/// Port of `RequestExecutor.InitialTopologyEtag`.
pub(crate) const INITIAL_TOPOLOGY_ETAG: i64 = -2;

/// How often the topology timer refreshes the topology (C#: five minutes).
const UPDATE_TOPOLOGY_PERIOD: Duration = Duration::from_secs(5 * 60);

/// Port of `RequestExecutor.GlobalApplicationIdentifier`.
static GLOBAL_APPLICATION_IDENTIFIER: LazyLock<Uuid> = LazyLock::new(Uuid::new_v4);

/// Port of `_useOldFailureCheckOperation`: servers whose health check falls back to the
/// statistics endpoint.
static USE_OLD_FAILURE_CHECK_OPERATION: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// Port of `UpdateTopologyParameters`.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct UpdateTopologyParameters {
    /// The node to ask for the topology.
    pub node: ServerNode,
    /// How long to wait for another topology update to finish (C#'s `TimeoutInMs`, default
    /// 15 seconds). `None` waits forever; zero doesn't wait.
    pub timeout: Option<Duration>,
    /// Switch to the returned topology even if its etag isn't newer.
    pub force_update: bool,
    /// Added to the request URL for the server's logs.
    pub debug_tag: Option<String>,
    /// Sent as `applicationIdentifier` when the conventions allow it.
    pub application_identifier: Option<Uuid>,
}

impl UpdateTopologyParameters {
    /// Parameters for asking `node`, with C#'s defaults.
    pub fn new(node: ServerNode) -> Self {
        Self {
            node,
            timeout: Some(Duration::from_secs(15)),
            force_update: false,
            debug_tag: None,
            application_identifier: None,
        }
    }

    /// Sets [`timeout`](Self::timeout).
    pub fn with_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sets [`force_update`](Self::force_update).
    pub fn with_force_update(mut self, force_update: bool) -> Self {
        self.force_update = force_update;
        self
    }

    /// Sets [`debug_tag`](Self::debug_tag).
    pub fn with_debug_tag(mut self, debug_tag: impl Into<String>) -> Self {
        self.debug_tag = Some(debug_tag.into());
        self
    }

    /// Sets [`application_identifier`](Self::application_identifier).
    pub fn with_application_identifier(mut self, application_identifier: Option<Uuid>) -> Self {
        self.application_identifier = application_identifier;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExecutorKind {
    Database,
    Cluster,
}

/// What C# keeps on the command for the executor (`FailedNodes`, `NumberOfAttempts`,
/// `FailoverTopologyEtag`, the broadcast timeout set by `SetTimeout`), plus
/// `RequestContext.HttpClientRemoved`.
#[derive(Debug)]
pub(crate) struct ExecutionState {
    pub(crate) failed_nodes: HashMap<ServerNode, Error>,
    pub(crate) number_of_attempts: u32,
    pub(crate) failover_topology_etag: i64,
    pub(crate) timeout: Option<Duration>,
    pub(crate) http_client_removed: bool,
}

impl ExecutionState {
    pub(crate) fn new() -> Self {
        Self {
            failed_nodes: HashMap::new(),
            number_of_attempts: 0,
            failover_topology_etag: INITIAL_TOPOLOGY_ETAG,
            timeout: None,
            http_client_removed: false,
        }
    }
}

/// The method and URL of a sent request, kept for error messages.
#[derive(Debug, Clone)]
struct RequestInfo {
    method: Method,
    url: String,
}

/// A running health check of a failed node (C#'s `NodeStatus` and its timer).
#[derive(Debug)]
struct NodeStatus {
    id: u64,
    task: tokio::task::AbortHandle,
}

/// The other nodes of a speed test (`ExecuteOnAllToFigureOutTheFastest`).
struct SpeedTest {
    selector: Arc<NodeSelector>,
    preferred: Option<(usize, ServerNode)>,
    others: Vec<(usize, ServerNode, RavenRequest)>,
}

/// Sends commands to the nodes of a database group: picks the node, adds the client headers,
/// uses the HTTP cache, fails over and keeps the topology current (C#'s `RequestExecutor`).
///
/// Shared as `Arc<RequestExecutor>`; get one from
/// [`DocumentStore::request_executor`](crate::DocumentStore::request_executor). Creating
/// one needs no runtime: the first topology update runs with the first request.
#[derive(Debug)]
pub struct RequestExecutor {
    pub(crate) kind: ExecutorKind,
    self_ref: OnceLock<Weak<RequestExecutor>>,
    database_name: Option<String>,
    certificate: Option<Certificate>,
    conventions: ExecutorConventions,
    cache: HttpCache,
    no_cache: HttpCache,
    http_client_key: HttpClientCacheKey,
    http_client: Mutex<Option<(HttpClientCacheKey, Arc<reqwest::Client>)>>,
    node_selector: RwLock<Option<Arc<NodeSelector>>>,
    topology_etag: AtomicI64,
    client_configuration_etag: AtomicI64,
    disable_topology_updates: bool,
    disable_client_configuration_updates: AtomicBool,
    topology_header_name: &'static str,
    use_private_urls: bool,
    include_promotables: bool,
    last_known_urls: Mutex<Vec<String>>,
    first_topology_update_lock: tokio::sync::Mutex<()>,
    first_topology_update_done: AtomicBool,
    update_topology_semaphore: tokio::sync::Semaphore,
    update_client_configuration_semaphore: tokio::sync::Semaphore,
    topology_taken_from_node: Mutex<Option<ServerNode>>,
    aggressive_caching: Mutex<Option<AggressiveCacheOptions>>,
    default_timeout: Mutex<Option<Duration>>,
    global_http_client_timeout: Duration,
    first_broadcast_attempt_timeout: Duration,
    second_broadcast_attempt_timeout: Duration,
    number_of_server_requests: AtomicU64,
    last_server_version: Mutex<Option<String>>,
    topology_hash: String,
    update_topology_timer: Mutex<Option<tokio::task::AbortHandle>>,
    failed_nodes_timers: Mutex<HashMap<ServerNode, NodeStatus>>,
    next_node_status_id: AtomicU64,
    events: ExecutorEvents,
    disposed: AtomicBool,
    /// Set by the store that created the executor: how `OperationHandle` reaches the store's
    /// Changes API (C# hands each `Operation` a `() => store.Changes(database, nodeTag)`).
    changes_factory: OnceLock<ChangesFactory>,
}

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

impl Drop for RequestExecutor {
    fn drop(&mut self) {
        self.stop_background_work();
    }
}

impl RequestExecutor {
    /// Port of the protected constructor.
    fn new(
        kind: ExecutorKind,
        database_name: Option<String>,
        certificate: Option<Certificate>,
        conventions: DocumentConventions,
        initial_urls: Vec<String>,
    ) -> Result<Self> {
        if let Some(certificate) = &certificate {
            // Fail early on unreadable CA certificates rather than on the first request.
            certificate.trusted_ca_certificates()?;
        }
        Ok(Self {
            kind,
            self_ref: OnceLock::new(),
            topology_hash: topology_hash(&initial_urls),
            database_name,
            cache: HttpCache::new(conventions.max_http_cache_size()),
            no_cache: HttpCache::disabled(),
            http_client_key: HttpClientCacheKey::new(&conventions, certificate.as_ref()),
            http_client: Mutex::new(None),
            node_selector: RwLock::new(None),
            topology_etag: AtomicI64::new(INITIAL_TOPOLOGY_ETAG),
            client_configuration_etag: AtomicI64::new(0),
            disable_topology_updates: false,
            disable_client_configuration_updates: AtomicBool::new(kind == ExecutorKind::Cluster),
            topology_header_name: match kind {
                ExecutorKind::Database => headers::TOPOLOGY_ETAG,
                ExecutorKind::Cluster => headers::CLUSTER_TOPOLOGY_ETAG,
            },
            use_private_urls: false,
            include_promotables: false,
            last_known_urls: Mutex::new(initial_urls),
            first_topology_update_lock: tokio::sync::Mutex::new(()),
            first_topology_update_done: AtomicBool::new(false),
            update_topology_semaphore: tokio::sync::Semaphore::new(1),
            update_client_configuration_semaphore: tokio::sync::Semaphore::new(1),
            topology_taken_from_node: Mutex::new(None),
            aggressive_caching: Mutex::new(None),
            default_timeout: Mutex::new(conventions.request_timeout()),
            global_http_client_timeout: conventions.global_http_client_timeout(),
            first_broadcast_attempt_timeout: conventions.first_broadcast_attempt_timeout(),
            second_broadcast_attempt_timeout: conventions.second_broadcast_attempt_timeout(),
            number_of_server_requests: AtomicU64::new(0),
            last_server_version: Mutex::new(None),
            update_topology_timer: Mutex::new(None),
            failed_nodes_timers: Mutex::new(HashMap::new()),
            next_node_status_id: AtomicU64::new(1),
            events: ExecutorEvents::default(),
            disposed: AtomicBool::new(false),
            changes_factory: OnceLock::new(),
            certificate,
            conventions: ExecutorConventions::new(conventions),
        })
    }

    /// Shares the executor, remembering a weak reference for its background tasks.
    pub(crate) fn into_arc(self) -> Arc<Self> {
        let executor = Arc::new(self);
        let _ = executor.self_ref.set(Arc::downgrade(&executor));
        executor
    }

    /// Port of `Create`: an executor for `database_name` that learns the database group's
    /// topology from the first of `initial_urls` that answers.
    pub fn create<S: AsRef<str>>(
        initial_urls: &[S],
        database_name: &str,
        certificate: Option<Certificate>,
        conventions: DocumentConventions,
    ) -> Result<Arc<Self>> {
        let urls = validate_urls(initial_urls, certificate.as_ref())?;
        Ok(Self::new(
            ExecutorKind::Database,
            Some(database_name.to_owned()),
            certificate,
            conventions,
            urls,
        )?
        .into_arc())
    }

    /// Port of `CreateForSingleNodeWithConfigurationUpdates`: talks to `url` only, but
    /// follows client configuration changes.
    pub fn create_for_single_node_with_configuration_updates(
        url: &str,
        database_name: &str,
        certificate: Option<Certificate>,
        conventions: DocumentConventions,
    ) -> Result<Arc<Self>> {
        let executor = Self::single_node(
            ExecutorKind::Database,
            url,
            Some(database_name),
            certificate,
            conventions,
        )?;
        executor
            .disable_client_configuration_updates
            .store(false, Ordering::Relaxed);
        Ok(executor.into_arc())
    }

    /// Port of `CreateForSingleNodeWithoutConfigurationUpdates`: talks to `url` only.
    pub fn create_for_single_node_without_configuration_updates(
        url: &str,
        database_name: &str,
        certificate: Option<Certificate>,
        conventions: DocumentConventions,
    ) -> Result<Arc<Self>> {
        Ok(Self::single_node(
            ExecutorKind::Database,
            url,
            Some(database_name),
            certificate,
            conventions,
        )?
        .into_arc())
    }

    /// Port of `Create` of `ClusterRequestExecutor`.
    pub(crate) fn create_cluster<S: AsRef<str>>(
        initial_urls: &[S],
        certificate: Option<Certificate>,
        conventions: DocumentConventions,
    ) -> Result<Arc<Self>> {
        let urls = validate_urls(initial_urls, certificate.as_ref())?;
        Ok(Self::new(ExecutorKind::Cluster, None, certificate, conventions, urls)?.into_arc())
    }

    /// The single-node constructors of both executors: a fixed one-node topology, no
    /// topology updates, and a node-info request to learn the node's tag.
    pub(crate) fn single_node(
        kind: ExecutorKind,
        url: &str,
        database_name: Option<&str>,
        certificate: Option<Certificate>,
        conventions: DocumentConventions,
    ) -> Result<Self> {
        let urls = validate_urls(&[url], certificate.as_ref())?;
        let mut executor = Self::new(
            kind,
            database_name.map(str::to_owned),
            certificate,
            conventions,
            urls.clone(),
        )?;
        let node = ServerNode::new(urls[0].clone(), database_name.unwrap_or_default())
            .with_server_role(ServerNodeRole::Member);
        executor.node_selector = RwLock::new(Some(Arc::new(NodeSelector::new(Topology::new(
            -1,
            vec![node],
        )))));
        executor.disable_topology_updates = true;
        executor
            .disable_client_configuration_updates
            .store(true, Ordering::Relaxed);
        Ok(executor)
    }

    /// The database this executor sends requests to (`None` for the cluster executor).
    pub fn database_name(&self) -> Option<&str> {
        self.database_name.as_deref()
    }

    /// Port of `Conventions`: the conventions the executor works with, which are the
    /// store's conventions with the server's client configuration applied (see
    /// [`ClientConfiguration`](crate::documents::operations::configuration::ClientConfiguration)).
    pub fn conventions(&self) -> &DocumentConventions {
        self.conventions.current()
    }

    /// Port of `Cache`.
    pub fn cache(&self) -> &HttpCache {
        &self.cache
    }

    /// Port of `AggressiveCaching.Value`: the aggressive-caching options in effect for the
    /// caller. Inside an aggressive-caching scope for this executor (C#'s `AsyncLocal`, see
    /// [`AggressiveCacheScope::run`](crate::documents::AggressiveCacheScope::run)) the
    /// innermost scope's options win; otherwise those of a live
    /// [`AggressiveCachingGuard`](crate::documents::AggressiveCachingGuard), if any.
    pub fn aggressive_caching(&self) -> Option<AggressiveCacheOptions> {
        match crate::http::aggressive_cache::scoped_options(self.scope_key()) {
            Some(options) => options,
            None => *lock(&self.aggressive_caching),
        }
    }

    /// Sets the executor-wide aggressive-caching options (an aggressive-caching guard) and
    /// returns the previous ones.
    pub(crate) fn set_aggressive_caching(
        &self,
        options: Option<AggressiveCacheOptions>,
    ) -> Option<AggressiveCacheOptions> {
        std::mem::replace(&mut *lock(&self.aggressive_caching), options)
    }

    /// The key of this executor in aggressive-caching scopes: its address, stable while it
    /// lives in its `Arc`.
    pub(crate) fn scope_key(&self) -> usize {
        std::ptr::from_ref(self).addr()
    }

    /// Port of `Certificate`.
    pub fn certificate(&self) -> Option<&Certificate> {
        self.certificate.as_ref()
    }

    /// Port of `Topology`: the current topology, once known.
    pub fn topology(&self) -> Option<Arc<Topology>> {
        self.node_selector().map(|s| s.topology())
    }

    /// Port of `TopologyNodes`.
    pub fn topology_nodes(&self) -> Option<Vec<ServerNode>> {
        self.topology().map(|t| t.nodes.clone())
    }

    /// Port of `TopologyEtag`.
    pub fn topology_etag(&self) -> i64 {
        self.topology_etag.load(Ordering::Relaxed)
    }

    /// Port of `ClientConfigurationEtag`: the etag of the client configuration last applied.
    pub fn client_configuration_etag(&self) -> i64 {
        self.client_configuration_etag.load(Ordering::Relaxed)
    }

    /// Port of `NumberOfServerRequests`: requests sent, including failed ones.
    pub fn number_of_server_requests(&self) -> u64 {
        self.number_of_server_requests.load(Ordering::Relaxed)
    }

    /// Port of `LastServerVersion`: the version from the last response's
    /// `Raven-Server-Version` header.
    pub fn last_server_version(&self) -> Option<String> {
        lock(&self.last_server_version).clone()
    }

    /// Port of `DefaultTimeout`: the timeout of commands without their own (initially the
    /// conventions' `request_timeout`).
    pub fn default_timeout(&self) -> Option<Duration> {
        *lock(&self.default_timeout)
    }

    /// Sets [`default_timeout`](Self::default_timeout). Fails if it is longer than the
    /// conventions' `global_http_client_timeout`.
    pub fn set_default_timeout(&self, timeout: Option<Duration>) -> Result<()> {
        if let Some(t) = timeout
            && t > self.global_http_client_timeout
        {
            return Err(self.timeout_too_large(t));
        }
        *lock(&self.default_timeout) = timeout;
        Ok(())
    }

    /// Port of `FirstBroadcastAttemptTimeout`.
    pub fn first_broadcast_attempt_timeout(&self) -> Duration {
        self.first_broadcast_attempt_timeout
    }

    /// Port of `SecondBroadcastAttemptTimeout`.
    pub fn second_broadcast_attempt_timeout(&self) -> Duration {
        self.second_broadcast_attempt_timeout
    }

    /// Port of `InSpeedTestPhase`.
    pub fn in_speed_test_phase(&self) -> bool {
        self.node_selector()
            .is_some_and(|s| s.in_speed_test_phase())
    }

    /// Whether [`close`](Self::close) was called.
    pub fn is_disposed(&self) -> bool {
        self.disposed.load(Ordering::Acquire)
    }

    /// Port of `Dispose`: stops background work and refuses new requests.
    pub fn close(&self) {
        if self.disposed.swap(true, Ordering::AcqRel) {
            return;
        }
        self.cache.clear();
        self.stop_background_work();
    }

    fn stop_background_work(&self) {
        if let Some(timer) = lock(&self.update_topology_timer).take() {
            timer.abort();
        }
        self.dispose_all_failed_nodes_timers();
        if let Some(selector) = self.node_selector() {
            selector.dispose();
        }
    }

    /// Port of `OnBeforeRequest`: `handler` runs before each request is sent, and may change
    /// it (add headers, for example).
    pub fn on_before_request(
        &self,
        handler: impl Fn(&mut BeforeRequestEventArgs<'_>) + Send + Sync + 'static,
    ) -> EventHandle {
        self.events.before_request.add(Arc::new(handler))
    }

    /// Port of `OnSucceedRequest`: `handler` runs for each successful (or `304`) response.
    pub fn on_succeed_request(
        &self,
        handler: impl Fn(&SucceedRequestEventArgs<'_>) + Send + Sync + 'static,
    ) -> EventHandle {
        self.events.succeed_request.add(Arc::new(handler))
    }

    /// Port of `OnFailedRequest`: `handler` runs when a node fails and the executor fails
    /// over to another one.
    pub fn on_failed_request(
        &self,
        handler: impl Fn(&FailedRequestEventArgs<'_>) + Send + Sync + 'static,
    ) -> EventHandle {
        self.events.failed_request.add(Arc::new(handler))
    }

    /// Port of `OnTopologyUpdated`: `handler` runs after each topology fetched from a
    /// server.
    pub fn on_topology_updated(
        &self,
        handler: impl Fn(&TopologyUpdatedEventArgs<'_>) + Send + Sync + 'static,
    ) -> EventHandle {
        self.events.topology_updated.add(Arc::new(handler))
    }

    /// Port of `ClientConfigurationChanged`: `handler` runs after the executor applied a
    /// client configuration from the server.
    pub fn on_client_configuration_changed(
        &self,
        handler: impl Fn(&ClientConfigurationChangedEventArgs<'_>) + Send + Sync + 'static,
    ) -> EventHandle {
        self.events
            .client_configuration_changed
            .add(Arc::new(handler))
    }

    /// Remembers how to reach the store's Changes API for this executor's database; the
    /// first call wins.
    pub(crate) fn set_changes_factory(&self, factory: ChangesFactory) {
        let _ = self.changes_factory.set(factory);
    }

    /// The store's Changes API for this executor's database, if a store created the executor.
    pub(crate) fn changes_factory(&self) -> Option<&ChangesFactory> {
        self.changes_factory.get()
    }

    /// Port of `HandleServerNotResponsive`: after a connection to `chosen_node` failed (the
    /// Changes API's WebSocket, for example), marks the node as failed, starts its health
    /// checks, refreshes the topology (or checks the node when topology updates are off) and
    /// returns the node to use now. Fails with the topology update's error, such as
    /// [`Error::DatabaseDoesNotExist`].
    pub async fn handle_server_not_responsive(
        &self,
        url: &str,
        chosen_node: &ServerNode,
        node_index: usize,
        error: &Error,
    ) -> Result<ServerNode> {
        self.spawn_health_checks(chosen_node);
        if let Some(selector) = self.node_selector() {
            selector.on_failed_request(node_index);
        }
        let (_, server_node) = self.preferred_node().await?;
        if self.disable_topology_updates {
            self.perform_health_check(chosen_node, node_index).await?;
        } else {
            self.update_topology(
                UpdateTopologyParameters::new(server_node.clone())
                    .with_timeout(Some(Duration::ZERO))
                    .with_force_update(true)
                    .with_debug_tag("handle-server-not-responsive"),
            )
            .await?;
        }
        self.on_failed_request_invoke(url, error, None);
        Ok(server_node)
    }

    pub(crate) fn node_selector(&self) -> Option<Arc<NodeSelector>> {
        self.node_selector
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn set_node_selector(&self, selector: NodeSelector) {
        let previous = self
            .node_selector
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .replace(Arc::new(selector));
        // The old selector's speed-test timer stops when the last reference goes.
        drop(previous);
    }

    fn require_node_selector(&self) -> Result<Arc<NodeSelector>> {
        self.node_selector().ok_or_else(|| {
            Error::invalid_operation(
                "No known topology and no previously known one, cannot proceed, likely a bug",
            )
        })
    }

    /// Port of `GetPreferredNode`.
    pub async fn preferred_node(&self) -> Result<(usize, ServerNode)> {
        self.ensure_node_selector().await?;
        self.require_node_selector()?.preferred_node()
    }

    /// Port of `GetRequestedNode`.
    pub async fn requested_node(&self, node_tag: &str) -> Result<(usize, ServerNode)> {
        self.ensure_node_selector().await?;
        self.require_node_selector()?.requested_node(node_tag)
    }

    /// Port of `GetNodeBySessionId`: the node `RoundRobin` and `UseSessionContext` pick for
    /// a session.
    pub async fn node_by_session_id(&self, session_id: i32) -> Result<(usize, ServerNode)> {
        self.ensure_node_selector().await?;
        self.require_node_selector()?.node_by_session_id(session_id)
    }

    /// Port of `GetFastestNode`.
    pub async fn fastest_node(&self) -> Result<(usize, ServerNode)> {
        self.ensure_node_selector().await?;
        self.require_node_selector()?.fastest_node()
    }

    /// Port of `EnsureNodeSelector`.
    async fn ensure_node_selector(&self) -> Result<()> {
        self.wait_for_topology_update().await?;
        if self.node_selector().is_none() {
            let topology = Topology::new(self.topology_etag(), Vec::new());
            self.set_node_selector(NodeSelector::new(topology));
        }
        Ok(())
    }

    /// Port of `ExecuteAsync(command, context, sessionInfo)`: runs the command on the node
    /// chosen for it, failing over to other nodes if needed.
    pub async fn execute<C: RavenCommand>(
        &self,
        command: &mut C,
        session_info: Option<&SessionInfo>,
    ) -> Result<()> {
        self.assert_not_disposed()?;
        self.wait_for_topology_update().await?;
        let (node_index, node) = self.choose_node_for_request(command, session_info)?;
        let mut state = ExecutionState::new();
        self.execute_internal(&node, node_index, command, true, session_info, &mut state)
            .await
    }

    /// Port of `ExecuteAsync(chosenNode, nodeIndex, context, command, shouldRetry, …)`:
    /// runs the command on `node`. `node_index` is the node's index in the topology (`None`
    /// for a node outside it, which disables failover).
    pub async fn execute_on_node<C: RavenCommand>(
        &self,
        command: &mut C,
        node: &ServerNode,
        node_index: Option<usize>,
        session_info: Option<&SessionInfo>,
        should_retry: bool,
    ) -> Result<()> {
        let mut state = ExecutionState::new();
        self.execute_internal(
            node,
            node_index,
            command,
            should_retry,
            session_info,
            &mut state,
        )
        .await
    }

    /// Port of `ChooseNodeForRequest`.
    pub fn choose_node_for_request<C: RavenCommand>(
        &self,
        command: &C,
        session_info: Option<&SessionInfo>,
    ) -> Result<(Option<usize>, ServerNode)> {
        let selector = self.require_node_selector()?;
        if let Some(tag) = command.selected_node_tag().filter(|t| !t.is_empty()) {
            let topology = selector.topology();
            if let Some(node) = topology
                .promotables
                .iter()
                .find(|n| n.cluster_tag.as_deref() == Some(tag))
            {
                return Ok((None, node.clone()));
            }
            let (index, node) = selector.requested_node(tag)?;
            return Ok((Some(index), node));
        }

        let conventions = self.conventions();
        if conventions.load_balance_behavior() == LoadBalanceBehavior::UseSessionContext
            && let Some(info) = session_info
            && info.can_use_load_balance_behavior()
        {
            let (index, node) = selector.node_by_session_id(info.session_id())?;
            return Ok((Some(index), node));
        }

        let (index, node) = if !command.is_read_request() {
            selector.preferred_node()?
        } else {
            match conventions.read_balance_behavior() {
                ReadBalanceBehavior::RoundRobin => {
                    selector.node_by_session_id(session_info.map_or(0, SessionInfo::session_id))?
                }
                ReadBalanceBehavior::FastestNode => selector.fastest_node()?,
                _ => selector.preferred_node()?,
            }
        };
        Ok((Some(index), node))
    }

    /// Port of `WaitForTopologyUpdate` around the first topology update, which C# starts in
    /// the constructor and Rust starts with the first request. A failed update is retried
    /// by the next request.
    async fn wait_for_topology_update(&self) -> Result<()> {
        if self.first_topology_update_done.load(Ordering::Acquire) {
            return Ok(());
        }
        let _guard = self.first_topology_update_lock.lock().await;
        if self.first_topology_update_done.load(Ordering::Acquire) {
            return Ok(());
        }
        let urls = lock(&self.last_known_urls).clone();
        let application_identifier = match self.kind {
            ExecutorKind::Database => Some(*GLOBAL_APPLICATION_IDENTIFIER),
            ExecutorKind::Cluster => None,
        };
        let result = if self.disable_topology_updates {
            self.single_topology_update(&urls).await
        } else {
            self.first_topology_update(&urls, application_identifier)
                .await
        };
        if result.is_ok() {
            self.first_topology_update_done
                .store(true, Ordering::Release);
        }
        result
    }

    /// Port of `FirstTopologyUpdate`.
    async fn first_topology_update(
        &self,
        initial_urls: &[String],
        application_identifier: Option<Uuid>,
    ) -> Result<()> {
        let mut errors = Vec::new();
        for url in initial_urls {
            let server_node =
                ServerNode::new(url.clone(), self.database_name.clone().unwrap_or_default());
            let parameters = UpdateTopologyParameters::new(server_node.clone())
                .with_timeout(None)
                .with_debug_tag("first-topology-update")
                .with_application_identifier(application_identifier);
            match self.update_topology(parameters).await {
                Ok(_) => {
                    if self.is_disposed() && self.node_selector().is_none() {
                        self.setup_node_selector_on_failure(initial_urls);
                    }
                    self.initialize_update_topology_timer();
                    *lock(&self.topology_taken_from_node) = Some(server_node);
                    return Ok(());
                }
                // These happen on all nodes, so fail immediately.
                Err(e @ (Error::Authorization { .. } | Error::DatabaseDoesNotExist { .. })) => {
                    *lock(&self.last_known_urls) = initial_urls.to_vec();
                    return Err(e);
                }
                Err(e) => errors.push((url.clone(), e)),
            }
        }
        self.setup_node_selector_on_failure(initial_urls);
        if self.try_load_from_cache().await {
            self.initialize_update_topology_timer();
            return Ok(());
        }
        *lock(&self.last_known_urls) = initial_urls.to_vec();
        Err(self.throw_exceptions(errors))
    }

    /// Port of `TryLoadFromCacheAsync` (of both executors): starts from the topology saved
    /// by an earlier run.
    async fn try_load_from_cache(&self) -> bool {
        match self.kind {
            ExecutorKind::Database => {
                let Some(topology) = topology_local_cache::database::try_load(
                    self.database_name.as_deref().unwrap_or_default(),
                    &self.topology_hash,
                    self.conventions(),
                )
                .await
                else {
                    return false;
                };
                self.set_node_selector(NodeSelector::new(topology));
                self.topology_etag
                    .store(INITIAL_TOPOLOGY_ETAG, Ordering::Relaxed);
                true
            }
            ExecutorKind::Cluster => {
                let Some(response) = topology_local_cache::cluster::try_load(
                    &self.topology_hash,
                    self.conventions(),
                )
                .await
                else {
                    return false;
                };
                let topology = ServerNode::create_from(response.topology.as_ref(), 0);
                self.set_node_selector(NodeSelector::new(topology));
                true
            }
        }
    }

    /// Port of `InitializeUpdateTopologyTimer`: refreshes the topology from every member
    /// every five minutes.
    fn initialize_update_topology_timer(&self) {
        let mut timer = lock(&self.update_topology_timer);
        if timer.is_some() || self.is_disposed() {
            return;
        }
        let (Some(executor), Ok(runtime)) = (
            self.self_ref.get().cloned(),
            tokio::runtime::Handle::try_current(),
        ) else {
            return;
        };
        let task = runtime.spawn(async move {
            let start = tokio::time::Instant::now() + UPDATE_TOPOLOGY_PERIOD;
            let mut interval = tokio::time::interval_at(start, UPDATE_TOPOLOGY_PERIOD);
            loop {
                interval.tick().await;
                let Some(executor) = executor.upgrade() else {
                    return;
                };
                if executor.is_disposed() {
                    return;
                }
                executor.update_topology_callback().await;
            }
        });
        *timer = Some(task.abort_handle());
    }

    /// Port of `UpdateTopologyCallback`: asks each member for the topology; the newest wins.
    async fn update_topology_callback(&self) {
        let Some(selector) = self.node_selector() else {
            return;
        };
        let topology = selector.topology();
        for node in &topology.nodes {
            if node.server_role != ServerNodeRole::Member {
                continue;
            }
            let parameters = UpdateTopologyParameters::new(node.clone())
                .with_timeout(Some(Duration::ZERO))
                .with_debug_tag(format!(
                    "timer-callback-node-{}",
                    node.cluster_tag.as_deref().unwrap_or_default()
                ));
            if let Err(e) = self.update_topology(parameters).await {
                let node = node.cluster_tag.as_deref().unwrap_or_default();
                // C# 7.2 logs timeouts at debug level and other failures as warnings.
                if matches!(e, Error::Timeout { .. }) {
                    tracing::debug!(node, error = %e, "couldn't update the topology from the topology timer");
                } else {
                    tracing::warn!(node, error = %e, "couldn't update the topology from the topology timer");
                }
            }
        }
    }

    /// Port of `SetupNodeSelectorOnFailure`.
    fn setup_node_selector_on_failure(&self, initial_urls: &[String]) {
        let nodes = self.topology_nodes().unwrap_or_else(|| {
            initial_urls
                .iter()
                .map(|url| {
                    ServerNode::new(url.clone(), self.database_name.clone().unwrap_or_default())
                        .with_server_role(ServerNodeRole::Member)
                        .with_cluster_tag("!")
                })
                .collect()
        });
        self.set_node_selector(NodeSelector::new(Topology::new(
            self.topology_etag(),
            nodes,
        )));
    }

    /// Port of `ThrowExceptions` (of both executors). C# throws an `AggregateException`.
    fn throw_exceptions(&self, errors: Vec<(String, Error)>) -> Error {
        let mut message = match self.kind {
            ExecutorKind::Database => {
                "Failed to retrieve database topology from all known nodes.".to_owned()
            }
            ExecutorKind::Cluster => {
                "Failed to retrieve cluster topology from all known nodes".to_owned()
            }
        };
        for (url, error) in &errors {
            message.push('\n');
            message.push_str(url);
            message.push_str(" -> ");
            message.push_str(&match self.kind {
                ExecutorKind::Database => all_inner_messages(error),
                ExecutorKind::Cluster => error.to_string(),
            });
        }
        Error::AllTopologyNodesDown {
            message,
            failed_topology: None,
            inner: errors
                .into_iter()
                .map(|(url, error)| Error::unsuccessful_request(&url, Some(error)))
                .collect(),
        }
    }

    /// Port of `SingleTopologyUpdateAsync`: asks each URL for its node tag.
    async fn single_topology_update(&self, initial_urls: &[String]) -> Result<()> {
        if self.is_disposed() {
            return Ok(());
        }
        let mut topology = Topology::new(self.topology_etag(), Vec::new());
        for url in initial_urls {
            let mut server_node =
                ServerNode::new(url.clone(), self.database_name.clone().unwrap_or_default());
            let mut command = GetNodeInfoCommand::with_timeout(self.global_http_client_timeout);
            match self
                .execute_on_node(&mut command, &server_node, None, None, false)
                .await
            {
                Ok(()) => {
                    let info = command.into_result();
                    server_node.cluster_tag = info.node_tag;
                    server_node.server_role = info.server_role;
                }
                Err(e @ (Error::Authorization { .. } | Error::DatabaseDoesNotExist { .. })) => {
                    *lock(&self.last_known_urls) = initial_urls.to_vec();
                    return Err(e);
                }
                Err(e) => {
                    server_node.cluster_tag = Some("!".to_owned());
                    tracing::warn!(
                        url = %url,
                        error = %e,
                        "error occurred while attempting to fetch the cluster tag in single_topology_update"
                    );
                }
            }
            topology.nodes.push(server_node);
            self.update_node_selector(topology.clone(), true);
        }
        *lock(&self.last_known_urls) = initial_urls.to_vec();
        Ok(())
    }

    /// Port of `UpdateTopologyAsync` (of both executors): fetches the topology from
    /// `parameters.node` and switches to it if it is newer. Returns false when updates are
    /// off, the executor is closed, or another update held the lock for longer than
    /// `parameters.timeout`.
    pub async fn update_topology(&self, parameters: UpdateTopologyParameters) -> Result<bool> {
        if self.disable_topology_updates || self.is_disposed() {
            return Ok(false);
        }
        // Prevent double topology updates if execution takes too much time.
        let permit = match parameters.timeout {
            None => self.update_topology_semaphore.acquire().await.ok(),
            Some(timeout) if timeout.is_zero() => self.update_topology_semaphore.try_acquire().ok(),
            Some(timeout) => {
                tokio::time::timeout(timeout, self.update_topology_semaphore.acquire())
                    .await
                    .ok()
                    .and_then(|permit| permit.ok())
            }
        };
        let Some(_permit) = permit else {
            return Ok(false);
        };
        if self.is_disposed() {
            return Ok(false);
        }
        let result = match self.kind {
            ExecutorKind::Database => self.update_database_topology(&parameters).await,
            ExecutorKind::Cluster => self.update_cluster_topology(&parameters).await,
        };
        match result {
            Ok(()) => Ok(true),
            // Only fail if not closed in the meantime.
            Err(_) if self.is_disposed() => Ok(false),
            Err(e) => Err(e),
        }
    }

    async fn update_database_topology(&self, parameters: &UpdateTopologyParameters) -> Result<()> {
        let command = match &parameters.debug_tag {
            Some(tag) => GetDatabaseTopologyCommand::with_debug_tag(tag.clone()),
            None => GetDatabaseTopologyCommand::new(),
        };
        let application_identifier = if self.conventions().send_application_identifier() {
            parameters.application_identifier
        } else {
            None
        };
        let mut command = command
            .application_identifier(application_identifier)
            .private_urls(self.use_private_urls, self.include_promotables);
        if let Some(default_timeout) = self.default_timeout()
            && Some(default_timeout) > command.timeout()
        {
            command = command.with_timeout(default_timeout);
        }
        self.execute_on_node(&mut command, &parameters.node, None, None, false)
            .await?;
        let topology = command.into_result();
        topology_local_cache::database::try_saving(
            self.database_name.as_deref().unwrap_or_default(),
            &self.topology_hash,
            Some(&topology),
            self.conventions(),
        )
        .await;
        self.update_node_selector(topology.clone(), parameters.force_update);
        self.on_topology_updated_invoke(&topology, parameters.debug_tag.as_deref());
        Ok(())
    }

    async fn update_cluster_topology(&self, parameters: &UpdateTopologyParameters) -> Result<()> {
        let mut command = match &parameters.debug_tag {
            Some(tag) => GetClusterTopologyCommand::with_debug_tag(tag.clone()),
            None => GetClusterTopologyCommand::new(),
        };
        self.execute_on_node(&mut command, &parameters.node, None, None, false)
            .await?;
        let results = command.into_result();
        topology_local_cache::cluster::try_saving(
            &self.topology_hash,
            Some(&results),
            self.conventions(),
        )
        .await;
        let topology = ServerNode::create_from(results.topology.as_ref(), results.etag);
        self.update_node_selector(topology.clone(), parameters.force_update);
        self.on_topology_updated_invoke(&topology, parameters.debug_tag.as_deref());
        Ok(())
    }

    /// Port of `OnTopologyUpdatedInvoke`.
    fn on_topology_updated_invoke(&self, topology: &Topology, reason: Option<&str>) {
        let args = TopologyUpdatedEventArgs { topology, reason };
        for handler in self.events.topology_updated.handlers() {
            handler(&args);
        }
    }

    /// Port of `UpdateNodeSelector`.
    fn update_node_selector(&self, topology: Topology, force_update: bool) {
        let fastest =
            self.conventions().read_balance_behavior() == ReadBalanceBehavior::FastestNode;
        let mut guard = self
            .node_selector
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (selector, created, changed) = match &*guard {
            None => {
                let selector = Arc::new(NodeSelector::new(topology));
                *guard = Some(selector.clone());
                (selector, true, false)
            }
            Some(selector) => {
                let changed = selector.on_update_topology(topology, force_update);
                (selector.clone(), false, changed)
            }
        };
        drop(guard);
        if changed {
            self.dispose_all_failed_nodes_timers();
        }
        if fastest && (created || changed && selector.in_speed_test_phase()) {
            selector.schedule_speed_test();
        }
        self.topology_etag
            .store(selector.topology().etag, Ordering::Relaxed);
    }

    /// Port of `UpdateClientConfigurationAsync`: fetches the client configuration from
    /// `node` and applies it to the conventions. The cluster executor has none.
    async fn update_client_configuration(&self, node: &ServerNode) -> Result<()> {
        if self.kind == ExecutorKind::Cluster || self.is_disposed() {
            return Ok(());
        }
        let Ok(_permit) = self.update_client_configuration_semaphore.acquire().await else {
            return Ok(());
        };
        let old_disable_client_configuration_updates = self
            .disable_client_configuration_updates
            .swap(true, Ordering::AcqRel);
        let result = async {
            if self.is_disposed() {
                return Ok(());
            }
            let mut command = GetClientConfigurationCommand::new();
            self.execute_on_node(&mut command, node, None, None, false)
                .await?;
            let Some(result) = command.into_result() else {
                return Ok(());
            };
            self.conventions.update_from(result.configuration.as_ref());
            if let Some(selector) = self.node_selector() {
                if self.conventions().read_balance_behavior() == ReadBalanceBehavior::FastestNode {
                    selector.schedule_speed_test();
                } else {
                    selector.disable_fastest_node_read_balance();
                }
            }
            self.client_configuration_etag
                .store(result.etag, Ordering::Relaxed);
            let args = ClientConfigurationChangedEventArgs {
                raft_command_index: result.etag,
                configuration: result.configuration.as_ref(),
            };
            for handler in self.events.client_configuration_changed.handlers() {
                handler(&args);
            }
            Ok(())
        }
        .await;
        self.disable_client_configuration_updates
            .store(old_disable_client_configuration_updates, Ordering::Release);
        result
    }

    /// Port of the main `ExecuteAsync` overload. Boxed because failover recurses.
    pub(crate) fn execute_internal<'a, C: RavenCommand>(
        &'a self,
        node: &'a ServerNode,
        node_index: Option<usize>,
        command: &'a mut C,
        should_retry: bool,
        session_info: Option<&'a SessionInfo>,
        state: &'a mut ExecutionState,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if state.failover_topology_etag == INITIAL_TOPOLOGY_ETAG {
                state.failover_topology_etag = self
                    .node_selector()
                    .map_or(INITIAL_TOPOLOGY_ETAG, |s| s.topology().etag);
            }

            // C#'s CreateRequest returning null: the command needs no request.
            if command.try_complete_without_request(node, &self.cache)? {
                return Ok(());
            }

            let (mut request, url) = self.create_request(node, command, state)?;

            let cached_item = self.get_from_cache(command, session_info, &url);
            if cached_item.change_vector().is_some()
                && self.try_get_from_cache(command, &cached_item)?
            {
                return Ok(());
            }

            if let Some(info) = session_info
                && info.async_command_running()
            {
                return Err(Error::invalid_operation(format!(
                    "Cannot execute async command {} while another async command is running in the same session {}",
                    short_type_name::<C>(),
                    info.session_id()
                )));
            }

            self.set_request_headers(session_info, cached_item.change_vector(), &mut request)?;

            state.number_of_attempts += 1;
            let attempt_number = state.number_of_attempts;
            self.on_before_request_invoke(&url, &mut request, attempt_number);

            let request_info = RequestInfo {
                method: request.method.clone(),
                url: request.url.clone(),
            };
            let response = self
                .send_request_to_server(
                    node,
                    node_index,
                    command,
                    should_retry,
                    session_info,
                    request,
                    &url,
                    state,
                )
                .await?;
            let Some(response) = response else {
                // The failover mechanism took care of this.
                return Ok(());
            };

            // C# starts the refresh before processing the response and awaits it after.
            let refresh_topology = response
                .bool_header(headers::REFRESH_TOPOLOGY)
                .unwrap_or(false);
            let refresh_client_configuration = response
                .bool_header(headers::REFRESH_CLIENT_CONFIGURATION)
                .unwrap_or(false);
            let refresh =
                self.refresh_if_needed(node, refresh_topology, refresh_client_configuration);

            let handle = self.handle_response(
                node,
                node_index,
                command,
                should_retry,
                session_info,
                state,
                response,
                &url,
                &request_info,
                &cached_item,
                attempt_number,
            );
            let (result, refresh) = futures_util::future::join(handle, refresh).await;
            result.and(refresh)
        })
    }

    /// Port of `OnBeforeRequest?.Invoke`.
    fn on_before_request_invoke(&self, url: &str, request: &mut RavenRequest, attempt: u32) {
        if self.events.before_request.is_empty() {
            return;
        }
        let mut args = BeforeRequestEventArgs {
            database: self.database_name(),
            url,
            request,
            attempt_number: attempt,
        };
        for handler in self.events.before_request.handlers() {
            handler(&mut args);
        }
    }

    /// Port of `OnSucceedRequest?.Invoke`.
    fn on_succeed_request_invoke(&self, url: &str, response: &RavenResponse, attempt: u32) {
        if self.events.succeed_request.is_empty() {
            return;
        }
        let args = SucceedRequestEventArgs {
            database: self.database_name(),
            url,
            response,
            attempt_number: attempt,
        };
        for handler in self.events.succeed_request.handlers() {
            handler(&args);
        }
    }

    /// Port of `OnFailedRequestInvoke`.
    fn on_failed_request_invoke(&self, url: &str, error: &Error, status: Option<StatusCode>) {
        let args = FailedRequestEventArgs {
            database: self.database_name(),
            url,
            error,
            status,
        };
        for handler in self.events.failed_request.handlers() {
            handler(&args);
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn handle_response<C: RavenCommand>(
        &self,
        node: &ServerNode,
        node_index: Option<usize>,
        command: &mut C,
        should_retry: bool,
        session_info: Option<&SessionInfo>,
        state: &mut ExecutionState,
        response: RavenResponse,
        url: &str,
        request_info: &RequestInfo,
        cached_item: &ReleaseCacheItem,
        attempt_number: u32,
    ) -> Result<()> {
        let status = response.status();
        if status == StatusCode::NOT_MODIFIED {
            self.on_succeed_request_invoke(url, &response, attempt_number);
            cached_item.not_modified();
            // Port of DefaultCommandResponseBehavior.HandleNotModifiedAsync.
            if command.response_type() == ResponseType::Object {
                command.set_response(cached_item.payload().map(|p| &p[..]), true)?;
            }
            return Ok(());
        }

        if !status.is_success() {
            let database_missing = response
                .header(headers::DATABASE_MISSING)
                .map(str::to_owned);
            let handled = self
                .handle_unsuccessful_response(
                    node,
                    node_index,
                    command,
                    request_info,
                    response,
                    url,
                    session_info,
                    should_retry,
                    state,
                )
                .await?;
            if !handled {
                if let Some(name) = database_missing {
                    return Err(Error::database_does_not_exist(&unescape_data_string(&name)));
                }
                return Err(self.throw_failed_to_contact_all_nodes::<C>(request_info, state));
            }
            return Ok(());
        }

        if let Some(info) = session_info
            && let Some(id) = response.header(headers::DATABASE_CLUSTER_TRANSACTION_ID)
        {
            info.set_cluster_transaction_id(Some(id.to_owned()));
        }

        self.on_succeed_request_invoke(url, &response, attempt_number);
        let cache = if session_info.is_some_and(SessionInfo::no_caching) {
            &self.no_cache
        } else {
            &self.cache
        };
        command.process_response(cache, response, url).await?;
        Ok(())
    }

    /// Port of `RefreshIfNeeded`.
    async fn refresh_if_needed(
        &self,
        node: &ServerNode,
        refresh_topology: bool,
        refresh_client_configuration: bool,
    ) -> Result<()> {
        let topology = async {
            if !refresh_topology {
                return Ok(());
            }
            let parameters = UpdateTopologyParameters::new(node.clone())
                .with_timeout(Some(Duration::ZERO))
                .with_debug_tag("refresh-topology-header");
            Box::pin(self.update_topology(parameters)).await.map(drop)
        };
        let client_configuration = async {
            if !refresh_client_configuration {
                return Ok(());
            }
            Box::pin(self.update_client_configuration(node)).await
        };
        let (topology, client_configuration) =
            futures_util::future::join(topology, client_configuration).await;
        topology.and(client_configuration)
    }

    /// Port of `SendRequestToServer`.
    #[allow(clippy::too_many_arguments)]
    async fn send_request_to_server<C: RavenCommand>(
        &self,
        node: &ServerNode,
        node_index: Option<usize>,
        command: &mut C,
        should_retry: bool,
        session_info: Option<&SessionInfo>,
        request: RavenRequest,
        url: &str,
        state: &mut ExecutionState,
    ) -> Result<Option<RavenResponse>> {
        let request_info = RequestInfo {
            method: request.method.clone(),
            url: request.url.clone(),
        };
        let timeout = state
            .timeout
            .or_else(|| command.timeout())
            .or_else(|| self.default_timeout());
        if let Some(t) = timeout
            && t > self.global_http_client_timeout
        {
            return Err(self.timeout_too_large(t));
        }
        let speed_test = self.speed_test_requests(node, command)?;
        if let Some(info) = session_info {
            info.set_async_command_running(true);
        }
        self.number_of_server_requests
            .fetch_add(1, Ordering::Relaxed);
        let effective_timeout = timeout.unwrap_or(self.global_http_client_timeout);
        let sent =
            tokio::time::timeout(effective_timeout, self.send(node, request, speed_test)).await;
        if let Some(info) = session_info {
            info.set_async_command_running(false);
        }
        match sent {
            Ok(Ok(response)) => Ok(Some(response)),
            // Server down, network down.
            Ok(Err(SendError {
                error,
                remove_http_client,
            })) => {
                if remove_http_client {
                    if !state.http_client_removed {
                        if self.try_remove_http_client(false) {
                            state.http_client_removed = true;
                        }
                    } else {
                        state.http_client_removed = false;
                    }
                }
                if !should_retry {
                    return Err(*error);
                }
                if !self
                    .handle_server_down(
                        url,
                        node,
                        node_index,
                        command,
                        &request_info,
                        None,
                        Some(*error),
                        session_info,
                        should_retry,
                        state,
                    )
                    .await?
                {
                    return Err(self.throw_failed_to_contact_all_nodes::<C>(&request_info, state));
                }
                Ok(None)
            }
            Err(_elapsed) => {
                let timeout_error = || Error::Timeout {
                    message: format!(
                        "The request for {} failed with timeout after {}",
                        request_info.url,
                        crate::serde::format_time_span(&effective_timeout)
                    ),
                };
                if !should_retry {
                    state.failed_nodes.insert(node.clone(), timeout_error());
                    return Err(timeout_error());
                }
                if !self
                    .handle_server_down(
                        url,
                        node,
                        node_index,
                        command,
                        &request_info,
                        None,
                        Some(timeout_error()),
                        session_info,
                        should_retry,
                        state,
                    )
                    .await?
                {
                    return Err(self.throw_failed_to_contact_all_nodes::<C>(&request_info, state));
                }
                Ok(None)
            }
        }
    }

    /// Port of `ShouldExecuteOnAll`, building the requests C#'s
    /// `ExecuteOnAllToFigureOutTheFastest` sends to the other nodes.
    fn speed_test_requests<C: RavenCommand>(
        &self,
        chosen_node: &ServerNode,
        command: &C,
    ) -> Result<Option<SpeedTest>> {
        if self.conventions().read_balance_behavior() != ReadBalanceBehavior::FastestNode {
            return Ok(None);
        }
        let Some(selector) = self.node_selector() else {
            return Ok(None);
        };
        let topology = selector.topology();
        if !selector.in_speed_test_phase()
            || topology.nodes.len() <= 1
            || !command.is_read_request()
            || command.response_type() != ResponseType::Object
            || is_broadcast(command)
        {
            return Ok(None);
        }
        let mut preferred = None;
        let mut others = Vec::new();
        for (index, node) in topology.nodes.iter().enumerate() {
            if node.cluster_tag == chosen_node.cluster_tag {
                preferred = Some((index, node.clone()));
                continue;
            }
            let (mut request, _) =
                self.create_request(node, command, &mut ExecutionState::new())?;
            self.set_request_headers(None, None, &mut request)?;
            others.push((index, node.clone(), request));
        }
        Ok(Some(SpeedTest {
            selector,
            preferred,
            others,
        }))
    }

    /// Port of `SendAsync` (and `RavenCommand.SendAsync`): sends the request with the shared
    /// HTTP client and records the server version.
    async fn send(
        &self,
        node: &ServerNode,
        request: RavenRequest,
        speed_test: Option<SpeedTest>,
    ) -> std::result::Result<RavenResponse, SendError> {
        let client = self
            .http_client()
            .map_err(|error| SendError::new(error, false))?;
        let url = request.url.clone();
        let encoding = self.compression_encoding();
        let preferred = send_http(&client, request, encoding);
        let response = match speed_test {
            None => preferred.await?,
            Some(test) => {
                self.execute_on_all_to_figure_out_the_fastest(&client, encoding, preferred, test)
                    .await?
            }
        };

        // Recheck the version only once in a while; servers don't change that often.
        if node.should_update_server_version()
            && let Some(version) = response
                .headers()
                .get(headers::SERVER_VERSION)
                .and_then(|v| v.to_str().ok())
        {
            node.update_server_version(Some(version));
        }
        *lock(&self.last_server_version) = node.last_server_version();
        Ok(RavenResponse::from_reqwest(url, response))
    }

    /// Port of `ExecuteOnAllToFigureOutTheFastest`: sends the request to every node; the
    /// first successful answer counts as a win for its node. Returns the chosen node's
    /// response.
    async fn execute_on_all_to_figure_out_the_fastest(
        &self,
        client: &reqwest::Client,
        encoding: Option<&'static str>,
        preferred: impl Future<Output = std::result::Result<reqwest::Response, SendError>>,
        test: SpeedTest,
    ) -> std::result::Result<reqwest::Response, SendError> {
        let mut preferred = std::pin::pin!(preferred);
        let mut others: FuturesUnordered<_> = test
            .others
            .into_iter()
            .map(|(index, node, request)| {
                self.number_of_server_requests
                    .fetch_add(1, Ordering::Relaxed);
                async move {
                    let ok = send_http(client, request, encoding).await.is_ok();
                    (index, node, ok)
                }
            })
            .collect();
        let mut recorded = false;
        let mut preferred_result = None;
        loop {
            tokio::select! {
                result = &mut preferred, if preferred_result.is_none() => {
                    if result.is_ok() && !recorded {
                        if let Some((index, node)) = &test.preferred {
                            test.selector.record_fastest(*index, node);
                        }
                        recorded = true;
                    }
                    preferred_result = Some(result);
                }
                Some((index, node, ok)) = others.next(), if !others.is_empty() => {
                    if ok && !recorded {
                        test.selector.record_fastest(index, &node);
                        recorded = true;
                    }
                }
                else => break,
            }
            if recorded || (preferred_result.is_some() && others.is_empty()) {
                break;
            }
        }
        // Cancel the other requests.
        drop(others);
        match preferred_result {
            Some(result) => result,
            None => preferred.await,
        }
    }

    /// The shared HTTP client for this executor's settings on the current runtime
    /// (`HttpClient` / `GetHttpClient`).
    fn http_client(&self) -> Result<Arc<reqwest::Client>> {
        let key = self.http_client_key.on_current_runtime();
        let mut cached = lock(&self.http_client);
        if let Some((cached_key, client)) = &*cached
            && *cached_key == key
        {
            return Ok(client.clone());
        }
        let client = http_client_factory::get_http_client(
            &key,
            self.conventions.original(),
            self.certificate.as_ref(),
        )?;
        *cached = Some((key, client.clone()));
        Ok(client)
    }

    /// Port of `TryRemoveHttpClient`.
    fn try_remove_http_client(&self, force: bool) -> bool {
        let key = self.http_client_key.on_current_runtime();
        let removed = http_client_factory::try_remove_http_client(&key, force);
        if removed {
            *lock(&self.http_client) = None;
        }
        removed
    }

    /// The `Content-Encoding` for JSON request bodies (C#'s `BlittableJsonContent`).
    pub(crate) fn compression_encoding(&self) -> Option<&'static str> {
        compression_encoding(self.conventions())
    }

    /// Port of `CreateRequest`: the command's request plus the `raft-request-id` and
    /// `nodeTag` query parameters. Returns the request and the command's URL, which is the
    /// cache key.
    fn create_request<C: RavenCommand>(
        &self,
        node: &ServerNode,
        command: &C,
        state: &mut ExecutionState,
    ) -> Result<(RavenRequest, String)> {
        let mut request = command.create_request(node)?;
        let url = request.url.clone();
        if let Some(id) = command.raft_unique_request_id() {
            request.url = append_to_query(&request.url, "raft-request-id", id);
        }
        if let Some(tag) = command.selected_node_tag() {
            request.url = append_to_query(&request.url, constants::query_string::NODE_TAG, tag);
        }
        if self.should_broadcast(command) && state.timeout.is_none() {
            state.timeout = Some(
                command
                    .timeout()
                    .unwrap_or(self.first_broadcast_attempt_timeout),
            );
        }
        Ok((request, url))
    }

    /// Port of `GetFromCache`.
    fn get_from_cache<C: RavenCommand>(
        &self,
        command: &C,
        session_info: Option<&SessionInfo>,
        url: &str,
    ) -> ReleaseCacheItem {
        let no_caching = session_info.is_some_and(SessionInfo::no_caching);
        if !no_caching
            && command.can_cache()
            && command.can_read_from_cache()
            && command.is_read_request()
            && command.response_type() == ResponseType::Object
        {
            return self.cache.get(url);
        }
        ReleaseCacheItem::default()
    }

    /// Port of `TryGetFromCache`: answers from the cache without asking the server while
    /// aggressive caching is on.
    fn try_get_from_cache<C: RavenCommand>(
        &self,
        command: &mut C,
        cached_item: &ReleaseCacheItem,
    ) -> Result<bool> {
        let Some(options) = self.aggressive_caching() else {
            return Ok(false);
        };
        if cached_item.age() < options.duration
            && (!cached_item.might_have_been_modified()
                || options.mode != AggressiveCacheMode::TrackChanges)
            && command.can_cache_aggressively()
        {
            let flags = cached_item.item().map(|i| i.flags()).unwrap_or_default();
            // A cached 404 is only respected if it came from an aggressively cached block.
            if !flags.not_found || flags.aggressively_cached {
                command.set_response(cached_item.payload().map(|p| &p[..]), true)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Port of `SetRequestHeaders`.
    fn set_request_headers(
        &self,
        session_info: Option<&SessionInfo>,
        cached_change_vector: Option<&str>,
        request: &mut RavenRequest,
    ) -> Result<()> {
        if let Some(change_vector) = cached_change_vector {
            request.add_header(headers::IF_NONE_MATCH, &format!("\"{change_vector}\""))?;
        }
        if !self
            .disable_client_configuration_updates
            .load(Ordering::Relaxed)
        {
            request.add_header(
                headers::CLIENT_CONFIGURATION_ETAG,
                &format!("\"{}\"", self.client_configuration_etag()),
            )?;
        }
        if !request.headers.contains_key(http::header::ACCEPT_ENCODING)
            && let Some(accept) = self.accept_encoding()
        {
            request.headers.insert(
                http::header::ACCEPT_ENCODING,
                HeaderValue::from_static(accept),
            );
        }
        if let Some(index) = session_info.and_then(SessionInfo::last_cluster_transaction_index) {
            request.add_header(
                headers::LAST_KNOWN_CLUSTER_TRANSACTION_INDEX,
                &index.to_string(),
            )?;
        }
        if !self.disable_topology_updates {
            request.add_header(
                self.topology_header_name,
                &format!("\"{}\"", self.topology_etag()),
            )?;
        }
        let client_version = HeaderName::from_static("raven-client-version");
        if !request.headers.contains_key(&client_version) {
            request.headers.insert(
                client_version,
                HeaderValue::from_static(crate::RAVENDB_CLIENT_VERSION),
            );
        }
        Ok(())
    }

    /// The `Accept-Encoding` C#'s handler sends: gzip and deflate when decompression is on
    /// (`AutomaticDecompression`), plus zstd first when it is the compression algorithm.
    fn accept_encoding(&self) -> Option<&'static str> {
        let conventions = self.conventions();
        let zstd = conventions.use_http_compression()
            && conventions.http_compression_algorithm() == HttpCompressionAlgorithm::Zstd;
        match (zstd, conventions.use_http_decompression()) {
            (true, true) => Some("zstd, gzip, deflate"),
            (true, false) => Some("zstd"),
            (false, true) => Some("gzip, deflate"),
            (false, false) => None,
        }
    }

    /// Port of `HandleUnsuccessfulResponse` with `DefaultCommandResponseBehavior`.
    #[allow(clippy::too_many_arguments)]
    async fn handle_unsuccessful_response<C: RavenCommand>(
        &self,
        node: &ServerNode,
        node_index: Option<usize>,
        command: &mut C,
        request_info: &RequestInfo,
        response: RavenResponse,
        url: &str,
        session_info: Option<&SessionInfo>,
        should_retry: bool,
        state: &mut ExecutionState,
    ) -> Result<bool> {
        let status = response.status();
        match status.as_u16() {
            404 => {
                self.cache
                    .set_not_found(url, self.aggressive_caching().is_some());
                // Port of DefaultCommandResponseBehavior.TryHandleNotFoundAsync.
                match command.response_type() {
                    ResponseType::Empty => {}
                    ResponseType::Object => command.set_response(None, false)?,
                    _ => command.set_response_raw(None).await?,
                }
                Ok(true)
            }
            403 => {
                let body = match response.bytes().await {
                    Ok(body) => String::from_utf8_lossy(&body).into_owned(),
                    Err(e) => format!("Could not read request: {e}"),
                };
                Err(Error::Authorization {
                    message: forbidden_message(
                        node,
                        self.certificate.as_ref(),
                        request_info,
                        &body,
                    ),
                })
            }
            // The request isn't relevant for the chosen node: the database moved.
            410 => {
                if !should_retry {
                    return Ok(false);
                }
                let selector = self.node_selector();
                if let (Some(index), Some(selector)) = (node_index, &selector) {
                    selector.on_failed_request(index);
                }
                state.failed_nodes.entry(node.clone()).or_insert_with(|| {
                    Error::unsuccessful_request(
                        &format!(
                            "Request to '{}' ({}) is not relevant for this node anymore.",
                            request_info.url, request_info.method
                        ),
                        None,
                    )
                });
                let (index, next) = self.choose_node_for_request(command, session_info)?;
                if state.failed_nodes.contains_key(&next) {
                    // All nodes were tried: update the topology and retry once more.
                    let parameters = UpdateTopologyParameters::new(node.clone())
                        .with_timeout(Some(Duration::from_secs(60)))
                        .with_force_update(true)
                        .with_debug_tag("handle-unsuccessful-response");
                    if !Box::pin(self.update_topology(parameters)).await? {
                        return Ok(false);
                    }
                    state.failed_nodes.clear();
                    let (index, next) = self.choose_node_for_request(command, session_info)?;
                    self.execute_internal(&next, index, command, false, session_info, state)
                        .await?;
                    return Ok(true);
                }
                self.execute_internal(&next, index, command, true, session_info, state)
                    .await?;
                Ok(true)
            }
            408 | 502 | 503 | 504 => {
                self.handle_server_down(
                    url,
                    node,
                    node_index,
                    command,
                    request_info,
                    Some(response),
                    None,
                    session_info,
                    should_retry,
                    state,
                )
                .await
            }
            // TooEarly: the request is still being processed on that node.
            425 => {
                if !should_retry {
                    return Ok(false);
                }
                let selector = self.node_selector();
                if let (Some(index), Some(selector)) = (node_index, &selector) {
                    selector.on_failed_request(index);
                }
                state.failed_nodes.entry(node.clone()).or_insert_with(|| {
                    Error::unsuccessful_request(
                        &format!(
                            "Request to '{}' ({}) is processing and not yet available on that node.",
                            request_info.url, request_info.method
                        ),
                        None,
                    )
                });
                let (index, next) = self.choose_node_for_request(command, session_info)?;
                self.execute_internal(&next, index, command, true, session_info, state)
                    .await?;
                if let Some(selector) = self.node_selector() {
                    selector.restore_node_index(node);
                }
                Ok(true)
            }
            // 409 (TryHandleConflictAsync) and everything else
            // (TryHandleUnsuccessfulResponseAsync) go through the dispatcher.
            _ => {
                command.on_response_failure(status)?;
                Err(dispatcher::throw(response).await)
            }
        }
    }

    /// Port of `HandleServerDown`: records the failure and retries on the next node (or
    /// broadcasts the command).
    #[allow(clippy::too_many_arguments)]
    async fn handle_server_down<C: RavenCommand>(
        &self,
        url: &str,
        node: &ServerNode,
        node_index: Option<usize>,
        command: &mut C,
        request_info: &RequestInfo,
        response: Option<RavenResponse>,
        error: Option<Error>,
        session_info: Option<&SessionInfo>,
        should_retry: bool,
        state: &mut ExecutionState,
    ) -> Result<bool> {
        let status = response.as_ref().map(RavenResponse::status);
        let exception = read_exception_from_server(request_info, response, error).await;
        if let Error::RavenTimeout {
            fail_immediately: true,
            ..
        } = exception
        {
            return Err(exception);
        }
        state.failed_nodes.insert(node.clone(), exception);

        let Some(node_index) = node_index else {
            // The request went to a node outside the topology: no failover.
            return Ok(false);
        };
        let Some(selector) = self.node_selector() else {
            self.spawn_health_checks(node);
            return Ok(false);
        };

        // The server is down: discard its version so it is read again when it comes back.
        node.discard_server_version();
        selector.on_failed_request(node_index);

        if self.should_broadcast(command) {
            self.broadcast(command, state).await?;
            return Ok(true);
        }

        self.spawn_health_checks(node);

        let (current_index, current_node) = self.choose_node_for_request(command, session_info)?;
        let topology_etag = selector.topology().etag;
        if state.failover_topology_etag != topology_etag {
            state.failed_nodes.clear();
            state.failover_topology_etag = topology_etag;
        }
        if state.failed_nodes.contains_key(&current_node) && !state.http_client_removed {
            // Every node was tried.
            return Ok(false);
        }

        if !self.events.failed_request.is_empty()
            && let Some(error) = state.failed_nodes.get(node)
        {
            self.on_failed_request_invoke(url, error, status);
        }
        tracing::debug!(url, node = %current_node, "failing over");
        self.execute_internal(
            &current_node,
            current_index,
            command,
            should_retry,
            session_info,
            state,
        )
        .await?;
        Ok(true)
    }

    /// Port of `ShouldBroadcast`: commands that can be broadcast (C#'s `IBroadcast`), when the
    /// topology has more than one node.
    fn should_broadcast<C: RavenCommand>(&self, command: &C) -> bool {
        is_broadcast(command) && self.topology().is_some_and(|t| t.nodes.len() >= 2)
    }

    /// Port of `Broadcast` and `WaitForBroadcastResult`: sends a copy of the command to every
    /// node; the first copy that succeeds replaces the command.
    ///
    /// The copies run without the session (C# passes it, but concurrent copies would trip
    /// its concurrent-use check).
    // ServerNode's hash and equality ignore its server-version cell.
    #[allow(clippy::mutable_key_type)]
    async fn broadcast<C: RavenCommand>(
        &self,
        command: &mut C,
        state: &mut ExecutionState,
    ) -> Result<()> {
        let previously_failed = std::mem::take(&mut state.failed_nodes);
        let selector = self.require_node_selector()?;
        let nodes = selector.topology().nodes.clone();
        let mut tasks = FuturesUnordered::new();
        for (index, node) in nodes.into_iter().enumerate() {
            let Some(mut copy) = command.prepare_to_broadcast() else {
                return Err(Error::invalid_operation(
                    "You can broadcast only commands that implement 'IBroadcast'.",
                ));
            };
            let timeout = self.second_broadcast_attempt_timeout;
            tasks.push(async move {
                let mut copy_state = ExecutionState::new();
                copy_state.timeout = Some(timeout);
                let result = self
                    .execute_internal(&node, None, &mut copy, false, None, &mut copy_state)
                    .await;
                (index, node, copy, result)
            });
        }
        while let Some((index, node, copy, result)) = tasks.next().await {
            match result {
                Err(error) => {
                    state.failed_nodes.insert(node.clone(), error);
                    selector.on_failed_request(index);
                    self.spawn_health_checks(&node);
                }
                Ok(()) => {
                    // Cancel the other copies.
                    drop(tasks);
                    selector.restore_node_index(&node);
                    *command = copy;
                    // The nodes that failed before the broadcast still need health checks.
                    for failed in previously_failed.keys().filter(|n| **n != node) {
                        self.spawn_health_checks(failed);
                    }
                    return Ok(());
                }
            }
        }
        Err(Error::AllTopologyNodesDown {
            message: format!("Broadcasting {} failed.", short_type_name::<C>()),
            failed_topology: None,
            inner: state
                .failed_nodes
                .drain()
                .map(|(node, error)| Error::unsuccessful_request(&node.url, Some(error)))
                .collect(),
        })
    }

    /// Port of `SpawnHealthChecks`: checks the failed node in the background (after 100 ms,
    /// then 100 ms longer each time, up to every 5 seconds) until it answers, then makes it
    /// available again.
    fn spawn_health_checks(&self, node: &ServerNode) {
        if let Some(selector) = self.node_selector()
            && selector.topology().nodes.len() < 2
        {
            return;
        }
        if self.is_disposed() {
            return;
        }
        let (Some(executor), Ok(runtime)) = (
            self.self_ref.get().cloned(),
            tokio::runtime::Handle::try_current(),
        ) else {
            return;
        };
        let mut timers = lock(&self.failed_nodes_timers);
        if timers.contains_key(node) {
            return;
        }
        let id = self.next_node_status_id.fetch_add(1, Ordering::Relaxed);
        let failed = node.clone();
        let task = runtime.spawn(async move {
            let mut period = Duration::from_millis(100);
            loop {
                tokio::time::sleep(period).await;
                let Some(executor) = executor.upgrade() else {
                    return;
                };
                if executor.is_disposed() {
                    executor.remove_node_status(&failed, id);
                    return;
                }
                if !executor.check_node_status(&failed, id).await {
                    return;
                }
                // Port of NodeStatus.NextTimerPeriod.
                if period < Duration::from_secs(5) {
                    period += Duration::from_millis(100);
                }
            }
        });
        timers.insert(
            node.clone(),
            NodeStatus {
                id,
                task: task.abort_handle(),
            },
        );
    }

    /// Port of `CheckNodeStatusCallback`. Returns whether the node is still down (and its
    /// timer keeps running).
    async fn check_node_status(&self, failed: &ServerNode, id: u64) -> bool {
        // The topology may have changed: find the node by its tag.
        let Some(selector) = self.node_selector() else {
            self.remove_node_status(failed, id);
            return false;
        };
        let (index, node) =
            match selector.requested_node(failed.cluster_tag.as_deref().unwrap_or_default()) {
                Ok(found) => found,
                Err(_) => {
                    // No nodes in the topology, or the node is gone: nothing to do.
                    self.remove_node_status(failed, id);
                    return false;
                }
            };
        if let Err(e) = self.perform_health_check(&node, index).await {
            tracing::warn!(
                node = node.cluster_tag.as_deref().unwrap_or_default(),
                error = %e,
                "the node is still down"
            );
            return true;
        }
        self.remove_node_status(failed, id);
        if let Some(selector) = self.node_selector() {
            selector.restore_node_index(&node);
        }
        false
    }

    /// Port of `PerformHealthCheck` (of both executors).
    async fn perform_health_check(&self, node: &ServerNode, node_index: usize) -> Result<()> {
        if self.kind == ExecutorKind::Cluster {
            let mut command = GetTcpInfoCommand::new("health-check");
            return self
                .execute_on_node(&mut command, node, Some(node_index), None, false)
                .await;
        }
        let use_old = lock(&USE_OLD_FAILURE_CHECK_OPERATION).contains(&node.url);
        if !use_old {
            let mut command = DatabaseHealthCheckCommand;
            match self
                .execute_on_node(&mut command, node, Some(node_index), None, false)
                .await
            {
                Err(Error::ClientVersionMismatch { message })
                    if message.contains("RouteNotFoundException") =>
                {
                    lock(&USE_OLD_FAILURE_CHECK_OPERATION).insert(node.url.clone());
                }
                other => return other,
            }
        }
        let mut command = StatisticsHealthCheckCommand;
        self.execute_on_node(&mut command, node, Some(node_index), None, false)
            .await
    }

    /// Removes a node's health check, if it is still the one with this id.
    fn remove_node_status(&self, node: &ServerNode, id: u64) {
        let mut timers = lock(&self.failed_nodes_timers);
        if timers.get(node).is_some_and(|status| status.id == id) {
            timers.remove(node);
        }
    }

    /// Port of `DisposeAllFailedNodesTimers`.
    fn dispose_all_failed_nodes_timers(&self) {
        let timers: Vec<_> = lock(&self.failed_nodes_timers).drain().collect();
        for (_, status) in timers {
            status.task.abort();
        }
    }

    /// Port of `ThrowFailedToContactAllNodes`.
    fn throw_failed_to_contact_all_nodes<C: RavenCommand>(
        &self,
        request_info: &RequestInfo,
        state: &mut ExecutionState,
    ) -> Error {
        if state.failed_nodes.is_empty() {
            return Error::invalid_operation(
                "Received unsuccessful response and couldn't recover from it. Also, no record of exceptions per failed nodes. This is weird and should not happen.",
            );
        }
        if state.failed_nodes.len() == 1
            && let Some((_, error)) = state.failed_nodes.drain().next()
        {
            return error;
        }

        let path_and_query = url::Url::parse(&request_info.url)
            .map(|u| match u.query() {
                Some(query) => format!("{}?{query}", u.path()),
                None => u.path().to_owned(),
            })
            .unwrap_or_else(|_| request_info.url.clone());
        let mut message = format!(
            "Tried to send '{}' request via `{} {path_and_query}` to all configured nodes in the topology, none of the attempt succeeded. \n",
            short_type_name::<C>(),
            request_info.method
        );
        if let Some(node) = &*lock(&self.topology_taken_from_node) {
            message.push_str(&format!(
                "I was able to fetch {} topology from {}.\n",
                node.database, node.url
            ));
        }
        let topology = self.topology();
        match &topology {
            None => message.push_str("Topology is empty."),
            Some(topology) => {
                message.push_str("Topology:");
                for node in &topology.nodes {
                    let error = state
                        .failed_nodes
                        .get(node)
                        .map_or_else(|| "No exception".to_owned(), all_inner_messages);
                    message.push_str(&format!(
                        "\n[Url: {}, ClusterTag: {}, ServerRole: {}, Exception: {error}]",
                        node.url,
                        node.cluster_tag.as_deref().unwrap_or_default(),
                        node.server_role
                    ));
                }
            }
        }
        Error::AllTopologyNodesDown {
            message,
            failed_topology: topology.map(|t| Box::new((*t).clone())),
            inner: state
                .failed_nodes
                .drain()
                .map(|(node, error)| Error::unsuccessful_request(&node.url, Some(error)))
                .collect(),
        }
    }

    fn timeout_too_large(&self, timeout: Duration) -> Error {
        Error::invalid_operation(format!(
            "Maximum request timeout is set to '{}' but was '{}'.",
            crate::serde::format_time_span(&self.global_http_client_timeout),
            crate::serde::format_time_span(&timeout)
        ))
    }

    fn assert_not_disposed(&self) -> Result<()> {
        if self.is_disposed() {
            return Err(Error::invalid_operation(format!(
                "Cannot access a disposed object.\nObject name: '{}'.",
                match self.kind {
                    ExecutorKind::Database => "RequestExecutor",
                    ExecutorKind::Cluster => "ClusterRequestExecutor",
                }
            )));
        }
        Ok(())
    }
}

/// Whether the command can be broadcast (C#'s `command is IBroadcast`).
fn is_broadcast<C: RavenCommand>(command: &C) -> bool {
    command.prepare_to_broadcast().is_some()
}

/// The message of the 403 handling in `HandleUnsuccessfulResponse`.
fn forbidden_message(
    node: &ServerNode,
    certificate: Option<&Certificate>,
    request_info: &RequestInfo,
    body: &str,
) -> String {
    let mut message = format!("Forbidden access to {}@{}, ", node.database, node.url);
    match certificate {
        None => message.push_str("a certificate is required. "),
        Some(certificate) => message.push_str(&format!(
            "{} (Thumbprint: {}) does not have permission to access it or is unknown. ",
            certificate.friendly_name(),
            certificate.thumbprint()
        )),
    }
    message.push_str(&format!(
        "Method: {}, Request: {}\n{body}",
        request_info.method, request_info.url
    ));
    message
}

/// Sends a request with `client` (C#'s `RavenCommand.SendAsync`), compressing JSON bodies.
async fn send_http(
    client: &reqwest::Client,
    request: RavenRequest,
    encoding: Option<&'static str>,
) -> std::result::Result<reqwest::Response, SendError> {
    let url = request.url;
    let mut builder = client
        .request(request.method, &url)
        .headers(request.headers.clone());
    match request.body {
        Some(RequestBody::Json(bytes)) => {
            if !request.headers.contains_key(http::header::CONTENT_TYPE) {
                builder = builder.header(
                    http::header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json; charset=utf-8"),
                );
            }
            builder = match encoding {
                Some(encoding) => builder
                    .header(http::header::CONTENT_ENCODING, encoding)
                    .body(
                        compress(encoding, &bytes).map_err(|error| SendError::new(error, false))?,
                    ),
                None => builder.body(bytes),
            };
        }
        Some(RequestBody::Bytes(bytes)) => builder = builder.body(bytes),
        Some(RequestBody::Stream(body)) => match body.take() {
            Some(stream) => builder = builder.body(reqwest::Body::wrap_stream(stream)),
            None => {
                return Err(SendError::new(
                    Error::invalid_operation(
                        "The request body stream was already sent and cannot be sent again.",
                    ),
                    false,
                ));
            }
        },
        None => {}
    }
    builder
        .send()
        .await
        .map_err(|e| http_client_factory::classify(&url, e))
}

/// Port of `ReadExceptionFromServer`.
async fn read_exception_from_server(
    request_info: &RequestInfo,
    response: Option<RavenResponse>,
    error: Option<Error>,
) -> Error {
    if let Some(response) = response {
        let status = response.status();
        return match response.bytes().await {
            Ok(body) => dispatcher::get_from_json(&body, status, &request_info.url),
            Err(e) => e,
        };
    }
    // Connections that got no response, such as "couldn't connect to remote server".
    error.unwrap_or_else(|| {
        Error::invalid_operation(format!(
            "The request to {} failed without a response.",
            request_info.url
        ))
    })
}

/// Port of `ValidateUrls`: checks the URLs are absolute and don't mix HTTP and HTTPS, and
/// removes trailing slashes.
pub(crate) fn validate_urls<S: AsRef<str>>(
    initial_urls: &[S],
    certificate: Option<&Certificate>,
) -> Result<Vec<String>> {
    let mut clean_urls = Vec::with_capacity(initial_urls.len());
    let mut require_https = certificate.is_some();
    let mut parsed = Vec::with_capacity(initial_urls.len());
    for url in initial_urls {
        let url = url.as_ref();
        let uri = url::Url::parse(url)
            .ok()
            .filter(|u| u.has_host())
            .ok_or_else(|| Error::invalid_operation(format!("'{url}' is not a valid url")))?;
        clean_urls.push(uri.as_str().trim_end_matches(['/', ' ']).to_owned());
        require_https |= uri.scheme().eq_ignore_ascii_case("https");
        parsed.push((url, uri));
    }
    if !require_https {
        return Ok(clean_urls);
    }
    for (url, uri) in parsed {
        if !uri.scheme().eq_ignore_ascii_case("http") {
            continue;
        }
        if certificate.is_some() {
            return Err(Error::invalid_operation(format!(
                "The url {url} is using HTTP, but a certificate is specified, which require us to use HTTPS"
            )));
        }
        return Err(Error::invalid_operation(format!(
            "The url {url} is using HTTP, but other urls are using HTTPS, and mixing of HTTP and HTTPS is not allowed"
        )));
    }
    Ok(clean_urls)
}

/// Port of `AppendToQuery` in `CreateRequest`.
fn append_to_query(url: &str, key: &str, value: &str) -> String {
    match url.split_once('?') {
        Some((base, query)) if !query.is_empty() => format!("{base}?{query}&{key}={value}"),
        Some((base, _)) => format!("{base}?{key}={value}"),
        None => format!("{url}?{key}={value}"),
    }
}

/// The `Content-Encoding` C#'s `BlittableJsonContent` gives a JSON body written with these
/// conventions: `None` when `use_http_compression` is off.
pub(crate) fn compression_encoding(conventions: &DocumentConventions) -> Option<&'static str> {
    if !conventions.use_http_compression() {
        return None;
    }
    Some(match conventions.http_compression_algorithm() {
        HttpCompressionAlgorithm::Zstd => headers::encodings::ZSTD,
        _ => headers::encodings::GZIP,
    })
}

/// Compresses a JSON body as C#'s `BlittableJsonContent` does for `encoding` (gzip or zstd,
/// both at their fastest level).
pub(crate) fn compress(encoding: &str, bytes: &[u8]) -> Result<bytes::Bytes> {
    let compressed = if encoding == headers::encodings::ZSTD {
        zstd::bulk::compress(bytes, 1)
    } else {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(bytes).and_then(|()| encoder.finish())
    };
    compressed
        .map(bytes::Bytes::from)
        .map_err(|e| Error::Serialization {
            message: format!("could not compress the request body: {e}"),
            source: Some(Box::new(e)),
        })
}

/// Port of `ExceptionExtensions.AllInnerMessages`.
fn all_inner_messages(error: &Error) -> String {
    let mut message = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(inner) = source {
        message.push_str(" -> ");
        message.push_str(&inner.to_string());
        source = inner.source();
    }
    message
}

/// The type name without its module path (C#'s `GetType().Name`).
fn short_type_name<T>() -> &'static str {
    let name = std::any::type_name::<T>();
    let base = name.split('<').next().unwrap_or(name);
    base.rsplit("::").next().unwrap_or(base)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::commands::GetDocumentsCommand;

    #[test]
    fn validates_urls_like_csharp() {
        assert_eq!(
            validate_urls(&["http://localhost:8080/", "http://b:8080"], None).unwrap(),
            vec!["http://localhost:8080", "http://b:8080"]
        );
        assert!(matches!(
            validate_urls(&["not a url"], None),
            Err(Error::InvalidOperation { message, .. }) if message == "'not a url' is not a valid url"
        ));
        assert!(matches!(
            validate_urls(&["https://a", "http://b"], None),
            Err(Error::InvalidOperation { message, .. })
                if message == "The url http://b is using HTTP, but other urls are using HTTPS, and mixing of HTTP and HTTPS is not allowed"
        ));
    }

    #[test]
    fn appends_query_parameters_like_csharp() {
        assert_eq!(append_to_query("http://a/x", "k", "v"), "http://a/x?k=v");
        assert_eq!(append_to_query("http://a/x?", "k", "v"), "http://a/x?k=v");
        assert_eq!(
            append_to_query("http://a/x?a=1", "k", "v"),
            "http://a/x?a=1&k=v"
        );
    }

    #[test]
    fn creation_needs_no_runtime() {
        let executor = RequestExecutor::create(
            &["http://localhost:1"],
            "db",
            None,
            DocumentConventions::default(),
        )
        .unwrap();
        assert_eq!(executor.database_name(), Some("db"));
        assert_eq!(executor.topology_etag(), INITIAL_TOPOLOGY_ETAG);
        assert!(executor.topology().is_none());
        executor.close();
        assert!(executor.is_disposed());
    }

    #[test]
    fn sets_the_csharp_request_headers() {
        let executor = RequestExecutor::create_for_single_node_with_configuration_updates(
            "http://localhost:1",
            "db",
            None,
            DocumentConventions::default(),
        )
        .unwrap();
        let info = SessionInfo::new();
        info.set_last_cluster_transaction_index(Some(7));
        let mut request = RavenRequest::get("http://localhost:1/x");
        executor
            .set_request_headers(Some(&info), Some("A:1"), &mut request)
            .unwrap();
        let h = &request.headers;
        assert_eq!(h["If-None-Match"], "\"A:1\"");
        assert_eq!(h["Client-Configuration-Etag"], "\"0\"");
        // zstd is the default compression since 7.2.
        assert_eq!(h["Accept-Encoding"], "zstd, gzip, deflate");
        assert_eq!(h["Known-Raft-Index"], "7");
        assert_eq!(h["Raven-Client-Version"], crate::RAVENDB_CLIENT_VERSION);
        // Topology updates are off for single-node executors.
        assert!(!h.contains_key("Topology-Etag"));

        let executor = RequestExecutor::create(
            &["http://localhost:1"],
            "db",
            None,
            DocumentConventions::builder()
                .http_compression_algorithm(HttpCompressionAlgorithm::Gzip)
                .build()
                .unwrap(),
        )
        .unwrap();
        let mut request = RavenRequest::get("http://localhost:1/x");
        executor
            .set_request_headers(None, None, &mut request)
            .unwrap();
        assert_eq!(request.headers["Topology-Etag"], "\"-2\"");
        assert_eq!(request.headers["Accept-Encoding"], "gzip, deflate");
        assert!(!request.headers.contains_key("If-None-Match"));
    }

    #[test]
    fn compresses_json_bodies() {
        use std::io::Read as _;
        let body = br#"{"Name":"Oren"}"#;
        let gz = compress("gzip", body).unwrap();
        let mut decoded = String::new();
        flate2::read::GzDecoder::new(&gz[..])
            .read_to_string(&mut decoded)
            .unwrap();
        assert_eq!(decoded.as_bytes(), body);
        let zs = compress("zstd", body).unwrap();
        assert_eq!(zstd::bulk::decompress(&zs, 1024).unwrap(), body);
    }

    #[test]
    fn short_type_names_drop_the_module_path() {
        assert_eq!(
            short_type_name::<GetDocumentsCommand>(),
            "GetDocumentsCommand"
        );
    }

    #[test]
    fn rejects_timeouts_above_the_global_timeout() {
        let executor = RequestExecutor::create(
            &["http://localhost:1"],
            "db",
            None,
            DocumentConventions::builder()
                .global_http_client_timeout(Duration::from_secs(10))
                .build()
                .unwrap(),
        )
        .unwrap();
        assert!(matches!(
            executor.set_default_timeout(Some(Duration::from_secs(11))),
            Err(Error::InvalidOperation { message, .. })
                if message == "Maximum request timeout is set to '00:00:10' but was '00:00:11'."
        ));
    }

    #[test]
    fn forbidden_messages_name_the_certificate() {
        let node = ServerNode::new("https://a", "db");
        let info = RequestInfo {
            method: Method::GET,
            url: "https://a/databases/db/docs".to_owned(),
        };
        assert_eq!(
            forbidden_message(&node, None, &info, "body"),
            "Forbidden access to db@https://a, a certificate is required. Method: GET, Request: https://a/databases/db/docs\nbody"
        );
        let certificate =
            Certificate::from_pem(crate::http::certificate::tests::CLIENT_PEM).unwrap();
        assert_eq!(
            forbidden_message(&node, Some(&certificate), &info, ""),
            "Forbidden access to db@https://a, ravendb-rust-test-client (Thumbprint: 755B0A98423537A207DEAF0DEAD8627DEF10A493) does not have permission to access it or is unknown. Method: GET, Request: https://a/databases/db/docs\n"
        );
    }

    fn cluster_topology(etag: i64) -> Topology {
        Topology::new(
            etag,
            ["A", "B", "C"]
                .iter()
                .map(|tag| {
                    ServerNode::new(format!("http://127.0.0.1:1/{tag}"), "db")
                        .with_cluster_tag(*tag)
                        .with_server_role(ServerNodeRole::Member)
                })
                .collect(),
        )
    }

    #[tokio::test(start_paused = true)]
    async fn health_checks_back_off_and_stop_with_the_executor() {
        let executor = RequestExecutor::create(
            &["http://127.0.0.1:1"],
            "db",
            None,
            DocumentConventions::default(),
        )
        .unwrap();
        executor.update_node_selector(cluster_topology(1), false);
        let node = executor.topology_nodes().unwrap()[1].clone();
        executor.spawn_health_checks(&node);
        executor.spawn_health_checks(&node);
        assert_eq!(lock(&executor.failed_nodes_timers).len(), 1);

        // A newer topology clears the health checks (DisposeAllFailedNodesTimers).
        executor.update_node_selector(cluster_topology(2), false);
        assert!(lock(&executor.failed_nodes_timers).is_empty());

        executor.spawn_health_checks(&node);
        executor.close();
        assert!(lock(&executor.failed_nodes_timers).is_empty());
        // Closed executors start no health checks.
        executor.spawn_health_checks(&node);
        assert!(lock(&executor.failed_nodes_timers).is_empty());
    }

    #[tokio::test]
    async fn single_node_topologies_spawn_no_health_checks() {
        let executor = RequestExecutor::create_for_single_node_without_configuration_updates(
            "http://127.0.0.1:1",
            "db",
            None,
            DocumentConventions::default(),
        )
        .unwrap();
        let node = executor.topology_nodes().unwrap()[0].clone();
        executor.spawn_health_checks(&node);
        assert!(lock(&executor.failed_nodes_timers).is_empty());
    }

    #[tokio::test]
    async fn events_fire_for_topology_updates() {
        let executor = RequestExecutor::create(
            &["http://127.0.0.1:1"],
            "db",
            None,
            DocumentConventions::default(),
        )
        .unwrap();
        let reasons = Arc::new(Mutex::new(Vec::new()));
        let seen = reasons.clone();
        let handle = executor.on_topology_updated(move |args| {
            lock(&seen).push((args.topology.etag, args.reason.map(str::to_owned)));
        });
        executor.on_topology_updated_invoke(&cluster_topology(3), Some("test"));
        handle.unregister();
        executor.on_topology_updated_invoke(&cluster_topology(4), None);
        assert_eq!(*lock(&reasons), vec![(3, Some("test".to_owned()))]);
    }

    #[tokio::test]
    async fn the_first_topology_comes_from_the_cache_when_all_nodes_are_down() {
        let dir = std::env::temp_dir().join(format!("ravendb-executor-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let conventions = DocumentConventions::builder()
            .topology_cache_location(dir.clone())
            .request_timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let urls = ["http://127.0.0.1:1"];
        let hash = topology_hash(&validate_urls(&urls, None).unwrap());
        topology_local_cache::database::try_saving(
            "db",
            &hash,
            Some(&cluster_topology(7)),
            &conventions,
        )
        .await;

        let executor = RequestExecutor::create(&urls, "db", None, conventions.clone()).unwrap();
        let (_, node) = executor.preferred_node().await.unwrap();
        assert_eq!(node.cluster_tag.as_deref(), Some("A"));
        assert_eq!(executor.topology_nodes().unwrap().len(), 3);
        assert_eq!(executor.topology_etag(), INITIAL_TOPOLOGY_ETAG);
        executor.close();

        // Without a cached topology, all nodes down is an error.
        let executor = RequestExecutor::create(
            &urls,
            "other",
            None,
            conventions.to_builder().build().unwrap(),
        )
        .unwrap();
        assert!(matches!(
            executor.preferred_node().await,
            Err(Error::AllTopologyNodesDown { .. })
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
