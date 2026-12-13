//! Port of `Raven.Client.Exceptions`: the crate's single [`Error`] type.
//!
//! Every concrete exception class of `Raven.Client.Exceptions.*` is a variant named without
//! the `Exception` suffix (`ConcurrencyException` → [`Error::Concurrency`]). The variants are
//! flat; where C# code catches a base class, use the helpers such as [`Error::is_conflict`].
//! A server error whose type has no variant becomes [`Error::Server`], so a newer server never
//! produces an unreadable error.
//!
//! Server-sent errors carry in `message` what C# puts in `Exception.Message`: the server's
//! `Error` text for most types (it starts with the type name and includes the server-side
//! stack trace), and its short `Message` for conflicts (HTTP 409).
//!
//! The mapping from the server's `Type` field to a variant is in `dispatcher`, a port of
//! `Exceptions/ExceptionDispatcher.cs`. It resolves names the way C#'s `Type.GetType` does:
//! the `RavenException` subclasses of `Raven.Client` become their variants; other exception
//! types C# can create from the name (`System.ArgumentException`, or one of the few
//! `Raven.Client` exceptions that don't derive from `RavenException`, such as
//! `AllTopologyNodesDownException`) are wrapped, as C# wraps them in a `RavenException`; and
//! names C# can't resolve (server-side types such as `Raven.Server.…`) become a generic
//! `RavenException`. Both of the last two are [`Error::Server`].
//!
//! Not ported: `UnsuccessfulFileAccessException` (internal to the topology cache, which isn't
//! ported), `RavenException.ReachedLeader` and `AiException.RequestId` (only the server sets
//! them; the client never reads them from an error body).

pub mod commercial;
pub(crate) mod dispatcher;

use crate::http::Topology;
pub use commercial::LimitType;

/// A boxed error from a dependency or the operating system. Dependency error types are never
/// part of the public API (ADR-0007); they are only reachable as a `source`.
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// A `Result` whose error type defaults to [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong in `ravendb-client`.
///
/// Struct variants are `#[non_exhaustive]` so fields can be added; match them with `..`:
///
/// ```
/// use ravendb_client::Error;
///
/// fn describe(error: &Error) -> String {
///     match error {
///         Error::DatabaseDoesNotExist { message, .. } => format!("no such database: {message}"),
///         Error::Concurrency { id, .. } => format!("concurrency conflict on {id:?}"),
///         other => other.to_string(),
///     }
/// }
/// ```
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    // ----- Client-side errors (C# `ArgumentException`, `InvalidOperationException`, …) -----
    /// An argument was invalid (C#'s `ArgumentException` and `ArgumentNullException`).
    #[error("{message}")]
    #[non_exhaustive]
    InvalidArgument {
        /// What was wrong.
        message: String,
    },

    /// The operation isn't valid in the current state (C#'s `InvalidOperationException`,
    /// including `ObjectDisposedException`).
    #[error("{message}")]
    #[non_exhaustive]
    InvalidOperation {
        /// What was wrong.
        message: String,
    },

    /// A server operation was canceled while waiting for it (C#'s `TaskCanceledException`
    /// from `Operation.WaitForCompletionAsync`).
    #[error("{message}")]
    #[non_exhaustive]
    OperationCanceled {
        /// Which operation, as C# words it ("Operation '…' was canceled.").
        message: String,
    },

    /// Several operations failed (C#'s `AggregateException`), for example when
    /// [`IndexCreation::create_indexes`](crate::documents::indexes::IndexCreation::create_indexes)
    /// can't create some of the indexes. Each failure is in `inner`.
    #[error("{message}")]
    #[non_exhaustive]
    Aggregate {
        /// The summary, as C# words it.
        message: String,
        /// The errors, in the order they happened.
        inner: Vec<Error>,
    },

    /// The operation isn't supported (C#'s `NotSupportedException`).
    #[error("{message}")]
    #[non_exhaustive]
    NotSupported {
        /// What isn't supported.
        message: String,
    },

    /// The session needed a tracked entity that a `Doc` guard (`read()`/`write()`) still
    /// borrows; drop the guard and call again. The session never blocks on an entity
    /// (ADR-0001). No C# equivalent.
    #[error("{message}")]
    #[non_exhaustive]
    EntityLocked {
        /// What the session was doing.
        message: String,
        /// The id of the borrowed entity.
        id: String,
    },

    /// A document is tracked by the session as one type and was asked for as another (C#'s
    /// `InvalidCastException` from `TrackEntity<T>`). Rust has no inheritance: load
    /// polymorphic documents as an enum type.
    #[error("{message}")]
    #[non_exhaustive]
    TypeMismatch {
        /// The error message.
        message: String,
        /// The document id.
        id: String,
        /// The type that was asked for.
        expected: String,
        /// The type the session tracks the document as.
        actual: String,
    },

    /// A value could not be serialized to JSON.
    #[error("{message}")]
    #[non_exhaustive]
    Serialization {
        /// What was being serialized.
        message: String,
        /// The serializer's error.
        #[source]
        source: Option<BoxError>,
    },

    /// A response from the server could not be read or parsed (C#'s `InvalidDataException`,
    /// for example "Response is invalid.").
    #[error("{message}")]
    #[non_exhaustive]
    InvalidData {
        /// What was wrong with the data.
        message: String,
        /// The parser's error.
        #[source]
        source: Option<BoxError>,
    },

    /// The request could not be sent or its response could not be read: connection failures,
    /// TLS errors, broken connections (C#'s `HttpRequestException`). Reported after the
    /// request executor's retry and failover logic has run.
    #[error("{message}")]
    #[non_exhaustive]
    Transport {
        /// The request URL.
        url: String,
        /// A description of the failure.
        message: String,
        /// The underlying error.
        #[source]
        source: BoxError,
    },

    /// A request did not get a response in time (C#'s `TimeoutException`).
    #[error("{message}")]
    #[non_exhaustive]
    Timeout {
        /// Which request timed out and after how long.
        message: String,
    },

    /// A callback given to the client returned an error, which stopped the operation that
    /// called it: for example, the chunk callback of a streamed AI conversation turn
    /// ([`RunConversationOperation::stream`](crate::documents::operations::ai::agents::RunConversationOperation::stream)).
    /// C# lets the callback's exception propagate; here it is the `source`.
    #[error("{message}")]
    #[non_exhaustive]
    Callback {
        /// Which callback failed, and its error.
        message: String,
        /// The callback's error.
        #[source]
        source: BoxError,
    },

    /// A server error whose `Type` has no variant: C#'s plain `RavenException`.
    ///
    /// C# throws a `RavenException` for these in two ways, and `message` follows it:
    ///
    /// - The type is an exception C# can create from its name but that isn't a
    ///   `RavenException`, such as `System.ArgumentException`: C# wraps it, with the server's
    ///   `Error` text as the message.
    /// - C# can't resolve the type (server-side types such as
    ///   `Raven.Server.Documents.Queries.Parser.QueryParser+ParseException`): the message is
    ///   `"{Error}. Response: {body}"` (`RavenException.Generic`).
    ///
    /// For a node that failed during failover, `message` is
    /// `"{Error}\nThe server at {Url} responded with status code: {status}."` in both cases.
    #[error("{message}")]
    #[non_exhaustive]
    Server {
        /// The .NET type name the server sent, such as `System.ArgumentException`.
        type_name: String,
        /// The error text, as described above.
        message: String,
        /// The HTTP status of the response.
        status: http::StatusCode,
    },

    // ----- Raven.Client.Exceptions -----
    /// Every node in the topology failed the request (`AllTopologyNodesDownException`).
    #[error("{message}")]
    #[non_exhaustive]
    AllTopologyNodesDown {
        /// Which nodes were tried and how each failed.
        message: String,
        /// The topology the request executor tried.
        failed_topology: Option<Box<Topology>>,
        /// The failure of each node, as [`Error::UnsuccessfulRequest`] values.
        inner: Vec<Error>,
    },

    /// `BadRequestException`.
    #[error("{message}")]
    #[non_exhaustive]
    BadRequest {
        /// The error message.
        message: String,
    },

    /// The server sent a response the client could not understand (`BadResponseException`).
    #[error("{message}")]
    #[non_exhaustive]
    BadResponse {
        /// The error message.
        message: String,
    },

    /// `ClientVersionMismatchException`.
    #[error("{message}")]
    #[non_exhaustive]
    ClientVersionMismatch {
        /// The error message.
        message: String,
    },

    /// A cluster-wide transaction failed its concurrency checks
    /// (`ClusterTransactionConcurrencyException`, a kind of conflict).
    #[error("{message}")]
    #[non_exhaustive]
    ClusterTransactionConcurrency {
        /// The error message.
        message: String,
        /// The document id, if the server sent one.
        id: Option<String>,
        /// The expected change vector, if the server sent one.
        expected_change_vector: Option<String>,
        /// The actual change vector, if the server sent one.
        actual_change_vector: Option<String>,
        /// Each violated check.
        concurrency_violations: Vec<ConcurrencyViolation>,
    },

    /// `CompareExchangeInvalidKeyException`.
    #[error("{message}")]
    #[non_exhaustive]
    CompareExchangeInvalidKey {
        /// The error message.
        message: String,
    },

    /// `CompareExchangeKeyTooBigException`.
    #[error("{message}")]
    #[non_exhaustive]
    CompareExchangeKeyTooBig {
        /// The error message.
        message: String,
    },

    /// An optimistic-concurrency check failed (`ConcurrencyException`, a kind of conflict).
    #[error("{message}")]
    #[non_exhaustive]
    Concurrency {
        /// The error message.
        message: String,
        /// The document id, if the server sent one.
        id: Option<String>,
        /// The change vector the request expected, if the server sent one.
        expected_change_vector: Option<String>,
        /// The document's actual change vector, if the server sent one.
        actual_change_vector: Option<String>,
    },

    /// `InvalidNetworkTopologyException`.
    #[error("{message}")]
    #[non_exhaustive]
    InvalidNetworkTopology {
        /// The error message.
        message: String,
    },

    /// `InvalidQueryException`.
    #[error("{message}")]
    #[non_exhaustive]
    InvalidQuery {
        /// The error message.
        message: String,
    },

    /// `LegacyReplicationViolationException`.
    #[error("{message}")]
    #[non_exhaustive]
    LegacyReplicationViolation {
        /// The error message.
        message: String,
    },

    /// A server-side timeout (`RavenTimeoutException`).
    #[error("{message}")]
    #[non_exhaustive]
    RavenTimeout {
        /// The error message.
        message: String,
        /// When true, the request executor doesn't fail over to another node.
        fail_immediately: bool,
    },

    /// `ReplicationHubNotFoundException`.
    #[error("{message}")]
    #[non_exhaustive]
    ReplicationHubNotFound {
        /// The error message.
        message: String,
    },

    /// The node a request asked for is unknown or unavailable
    /// (`RequestedNodeUnavailableException`).
    #[error("{message}")]
    #[non_exhaustive]
    RequestedNodeUnavailable {
        /// The error message.
        message: String,
    },

    /// A request to one node failed (`UnsuccessfulRequestException`); found inside
    /// [`Error::AllTopologyNodesDown`].
    #[error("{message}")]
    #[non_exhaustive]
    UnsuccessfulRequest {
        /// The node URL and what happened.
        message: String,
        /// Why the request failed.
        #[source]
        source: Option<Box<Error>>,
    },

    // ----- Raven.Client.Exceptions (AiExceptions.cs) -----
    /// An AI integration of the database (an AI agent, a GenAI task, embeddings generation)
    /// failed (`AiException`). [`Error::is_ai`] matches it and its subclasses.
    #[error("{message}")]
    #[non_exhaustive]
    Ai {
        /// The error message.
        message: String,
    },

    /// `UnsupportedAiQueryParameterException` (an `AiException`).
    #[error("{message}")]
    #[non_exhaustive]
    UnsupportedAiQueryParameter {
        /// The error message.
        message: String,
    },

    /// `AiAgentParameterCollisionException` (an `AiException`).
    #[error("{message}")]
    #[non_exhaustive]
    AiAgentParameterCollision {
        /// The error message.
        message: String,
    },

    /// The model refused to answer (`RefusedToAnswerException`, an `AiException`).
    #[error("{message}")]
    #[non_exhaustive]
    RefusedToAnswer {
        /// The error message.
        message: String,
        /// The model's refusal, if the server sent it.
        refusal: Option<String>,
        /// The model's finish reason, if the server sent it.
        finish_reason: Option<String>,
    },

    /// The AI provider rejected a request (`UnsuccessfulAiRequestException`, an
    /// `AiException`). [`Error::is_unsuccessful_ai_request`] matches it and its subclasses.
    #[error("{message}")]
    #[non_exhaustive]
    UnsuccessfulAiRequest {
        /// The error message.
        message: String,
        /// The provider's HTTP status, if the server sent one this client can hold.
        status_code: Option<http::StatusCode>,
    },

    /// The AI provider throttled a request (`TooManyRequestsException`, an
    /// `UnsuccessfulAiRequestException`). [`Error::is_too_many_requests`] matches it and its
    /// subclasses.
    #[error("{message}")]
    #[non_exhaustive]
    TooManyRequests {
        /// The error message.
        message: String,
        /// The provider's HTTP status: 429 unless the server sent another.
        status_code: Option<http::StatusCode>,
    },

    /// The AI provider's rate limit was reached (`RateLimitException`, a
    /// `TooManyRequestsException`).
    #[error("{message}")]
    #[non_exhaustive]
    RateLimit {
        /// The error message.
        message: String,
        /// Always 429, as C# sets it.
        status_code: Option<http::StatusCode>,
        /// How long to wait before retrying, if the server said.
        retry_after: Option<std::time::Duration>,
    },

    /// The AI provider account is out of quota (`InsufficientQuotaException`, a
    /// `TooManyRequestsException`).
    #[error("{message}")]
    #[non_exhaustive]
    InsufficientQuota {
        /// The error message.
        message: String,
        /// The provider's HTTP status: 429 unless the server sent another.
        status_code: Option<http::StatusCode>,
    },

    /// A request to the AI provider had too many tokens (`TooManyTokensException`, a
    /// `TooManyRequestsException`).
    #[error("{message}")]
    #[non_exhaustive]
    TooManyTokens {
        /// The error message.
        message: String,
        /// The provider's HTTP status: 429 unless the server sent another.
        status_code: Option<http::StatusCode>,
    },

    /// An AI agent was called without one of its parameters
    /// (`MissingAiAgentParameterException`; not an `AiException`).
    #[error("{message}")]
    #[non_exhaustive]
    MissingAiAgentParameter {
        /// The error message.
        message: String,
    },

    /// A query tool of an AI agent failed (`QueryToolFailedException`, an `AiException`).
    #[error("{message}")]
    #[non_exhaustive]
    QueryToolFailed {
        /// The error message.
        message: String,
    },

    // ----- Raven.Client.Exceptions.Changes -----
    /// `ChangeProcessingException`.
    #[error("{message}")]
    #[non_exhaustive]
    ChangeProcessing {
        /// The error message.
        message: String,
    },

    // ----- Raven.Client.Exceptions.Cluster -----
    /// `CommandExecutionException`.
    #[error("{message}")]
    #[non_exhaustive]
    CommandExecution {
        /// The error message.
        message: String,
    },

    /// `NoLeaderException`.
    #[error("{message}")]
    #[non_exhaustive]
    NoLeader {
        /// The error message.
        message: String,
    },

    /// `NodeIsPassiveException`.
    #[error("{message}")]
    #[non_exhaustive]
    NodeIsPassive {
        /// The error message.
        message: String,
    },

    // ----- Raven.Client.Exceptions.Commercial -----
    /// `LicenseActivationException`.
    #[error("{message}")]
    #[non_exhaustive]
    LicenseActivation {
        /// The error message.
        message: String,
    },

    /// `LicenseLimitException`.
    #[error("{message}")]
    #[non_exhaustive]
    LicenseLimit {
        /// The error message.
        message: String,
        /// The limit that was hit (`LimitType`); [`LimitType::InvalidLicense`] when the server
        /// didn't say, as in C#.
        limit_type: LimitType,
    },

    /// `PortInUseException`.
    #[error("{message}")]
    #[non_exhaustive]
    PortInUse {
        /// The error message.
        message: String,
    },

    // ----- Raven.Client.Exceptions.Corax -----
    /// `NotImplementedInCoraxException`.
    #[error("{message}")]
    #[non_exhaustive]
    NotImplementedInCorax {
        /// The error message.
        message: String,
    },

    /// `NotSupportedInCoraxException`.
    #[error("{message}")]
    #[non_exhaustive]
    NotSupportedInCorax {
        /// The error message.
        message: String,
    },

    // ----- Raven.Client.Exceptions.Database -----
    /// `BackupAlreadyRunningException`.
    #[error("{message}")]
    #[non_exhaustive]
    BackupAlreadyRunning {
        /// The error message.
        message: String,
        /// The running backup's operation id, if the server sent it.
        operation_id: Option<i64>,
        /// The node running the backup, if the server sent it.
        node_tag: Option<String>,
    },

    /// `DatabaseConcurrentLoadTimeoutException`.
    #[error("{message}")]
    #[non_exhaustive]
    DatabaseConcurrentLoadTimeout {
        /// The error message.
        message: String,
    },

    /// `DatabaseDisabledException`.
    #[error("{message}")]
    #[non_exhaustive]
    DatabaseDisabled {
        /// The error message.
        message: String,
    },

    /// The database doesn't exist (`DatabaseDoesNotExistException`).
    #[error("{message}")]
    #[non_exhaustive]
    DatabaseDoesNotExist {
        /// The error message.
        message: String,
    },

    /// `DatabaseIdleException`.
    #[error("{message}")]
    #[non_exhaustive]
    DatabaseIdle {
        /// The error message.
        message: String,
    },

    /// `DatabaseLoadFailureException`.
    #[error("{message}")]
    #[non_exhaustive]
    DatabaseLoadFailure {
        /// The error message.
        message: String,
    },

    /// `DatabaseLoadTimeoutException`.
    #[error("{message}")]
    #[non_exhaustive]
    DatabaseLoadTimeout {
        /// The error message.
        message: String,
    },

    /// `DatabaseNotRelevantException`.
    #[error("{message}")]
    #[non_exhaustive]
    DatabaseNotRelevant {
        /// The error message.
        message: String,
    },

    /// `DatabaseRestoringException`.
    #[error("{message}")]
    #[non_exhaustive]
    DatabaseRestoring {
        /// The error message.
        message: String,
    },

    /// `DatabaseSchemaErrorException`.
    #[error("{message}")]
    #[non_exhaustive]
    DatabaseSchemaError {
        /// The error message.
        message: String,
    },

    // ----- Raven.Client.Exceptions.Documents.* -----
    /// `AnalyzerDoesNotExistException`.
    #[error("{message}")]
    #[non_exhaustive]
    AnalyzerDoesNotExist {
        /// The error message.
        message: String,
    },

    /// `AttachmentDoesNotExistException`.
    #[error("{message}")]
    #[non_exhaustive]
    AttachmentDoesNotExist {
        /// The error message.
        message: String,
    },

    /// `InvalidAttachmentRangeException`.
    #[error("{message}")]
    #[non_exhaustive]
    InvalidAttachmentRange {
        /// The error message.
        message: String,
    },

    /// `BulkInsertAbortedException`.
    #[error("{message}")]
    #[non_exhaustive]
    BulkInsertAborted {
        /// The error message.
        message: String,
    },

    /// `BulkInsertInvalidOperationException` (a `BulkInsertClientException`).
    #[error("{message}")]
    #[non_exhaustive]
    BulkInsertInvalidOperation {
        /// The error message.
        message: String,
    },

    /// `BulkInsertProtocolViolationException`.
    #[error("{message}")]
    #[non_exhaustive]
    BulkInsertProtocolViolation {
        /// The error message.
        message: String,
    },

    /// `AnalyzerCompilationException` (a `CompilationException`).
    #[error("{message}")]
    #[non_exhaustive]
    AnalyzerCompilation {
        /// The error message.
        message: String,
    },

    /// `IndexCompilationException` (a `CompilationException`).
    #[error("{message}")]
    #[non_exhaustive]
    IndexCompilation {
        /// The error message.
        message: String,
        /// The property of the index definition that failed to compile.
        index_definition_property: Option<String>,
        /// The text that failed to compile.
        problematic_text: Option<String>,
    },

    /// `SorterCompilationException` (a `CompilationException`).
    #[error("{message}")]
    #[non_exhaustive]
    SorterCompilation {
        /// The error message.
        message: String,
    },

    /// `CounterOverflowException`.
    #[error("{message}")]
    #[non_exhaustive]
    CounterOverflow {
        /// The error message.
        message: String,
    },

    /// `DocumentCollectionMismatchException`.
    #[error("{message}")]
    #[non_exhaustive]
    DocumentCollectionMismatch {
        /// The error message.
        message: String,
    },

    /// A document is in conflict (`DocumentConflictException`, a kind of conflict).
    #[error("{message}")]
    #[non_exhaustive]
    DocumentConflict {
        /// The error message.
        message: String,
        /// The id of the conflicted document.
        doc_id: Option<String>,
        /// The largest etag among the conflicting versions.
        largest_etag: i64,
    },

    /// `DocumentDoesNotExistException`.
    #[error("{message}")]
    #[non_exhaustive]
    DocumentDoesNotExist {
        /// The error message.
        message: String,
    },

    /// `IndexAlreadyExistException`.
    #[error("{message}")]
    #[non_exhaustive]
    IndexAlreadyExist {
        /// The error message.
        message: String,
    },

    /// `IndexCompactionInProgressException`.
    #[error("{message}")]
    #[non_exhaustive]
    IndexCompactionInProgress {
        /// The error message.
        message: String,
    },

    /// `IndexCreationException`.
    #[error("{message}")]
    #[non_exhaustive]
    IndexCreation {
        /// The error message.
        message: String,
    },

    /// `IndexDeletionException`.
    #[error("{message}")]
    #[non_exhaustive]
    IndexDeletion {
        /// The error message.
        message: String,
    },

    /// `IndexDoesNotExistException`.
    #[error("{message}")]
    #[non_exhaustive]
    IndexDoesNotExist {
        /// The error message.
        message: String,
    },

    /// `IndexInvalidException`.
    #[error("{message}")]
    #[non_exhaustive]
    IndexInvalid {
        /// The error message.
        message: String,
    },

    /// `PendingRollingIndexException`.
    #[error("{message}")]
    #[non_exhaustive]
    PendingRollingIndex {
        /// The error message.
        message: String,
    },

    /// `JavaScriptException`.
    #[error("{message}")]
    #[non_exhaustive]
    JavaScript {
        /// The error message.
        message: String,
    },

    /// `JavaScriptParseException` (a `JavaScriptException`).
    #[error("{message}")]
    #[non_exhaustive]
    JavaScriptParse {
        /// The error message.
        message: String,
    },

    /// `RevisionsDisabledException`.
    #[error("{message}")]
    #[non_exhaustive]
    RevisionsDisabled {
        /// The error message.
        message: String,
    },

    /// `NonUniqueObjectException`.
    #[error("{message}")]
    #[non_exhaustive]
    NonUniqueObject {
        /// The error message.
        message: String,
    },

    /// `SorterDoesNotExistException`.
    #[error("{message}")]
    #[non_exhaustive]
    SorterDoesNotExist {
        /// The error message.
        message: String,
    },

    /// `DocumentUnderActiveMigrationException` (a `SubscriptionException`).
    #[error("{message}")]
    #[non_exhaustive]
    DocumentUnderActiveMigration {
        /// The error message.
        message: String,
    },

    /// `SubscriberErrorException` (a `SubscriptionException`): a subscription worker's
    /// batch processor failed and `ignore_subscriber_errors` is off.
    #[error("{message}")]
    #[non_exhaustive]
    SubscriberError {
        /// The error message.
        message: String,
        /// The processor's error (`None` when the server sent the error).
        #[source]
        source: Option<BoxError>,
    },

    /// `SubscriptionChangeVectorUpdateConcurrencyException` (a `SubscriptionException`).
    #[error("{message}")]
    #[non_exhaustive]
    SubscriptionChangeVectorUpdateConcurrency {
        /// The error message.
        message: String,
    },

    /// `SubscriptionClosedException` (a `SubscriptionException`).
    #[error("{message}")]
    #[non_exhaustive]
    SubscriptionClosed {
        /// The error message.
        message: String,
        /// Port of `CanReconnect`: the server closed the connection but the worker may open
        /// it again (C# keeps this internal).
        can_reconnect: bool,
        /// Port of `NoDocsLeft`: the server closed the connection because the worker asked
        /// to close when no documents are left (C# keeps this internal).
        no_docs_left: bool,
    },

    /// `SubscriptionConnectionDownException` (a `SubscriptionException`).
    #[error("{message}")]
    #[non_exhaustive]
    SubscriptionConnectionDown {
        /// The error message.
        message: String,
    },

    /// `SubscriptionCreationException` (a `SubscriptionException`).
    #[error("{message}")]
    #[non_exhaustive]
    SubscriptionCreation {
        /// The error message.
        message: String,
    },

    /// `SubscriptionDoesNotBelongToNodeException` (a `SubscriptionException`).
    #[error("{message}")]
    #[non_exhaustive]
    SubscriptionDoesNotBelongToNode {
        /// The error message.
        message: String,
        /// The node the subscription belongs to.
        appropriate_node: Option<String>,
        /// Why each node rejected the subscription.
        reasons: std::collections::HashMap<String, String>,
    },

    /// `SubscriptionDoesNotExistException` (a `SubscriptionException`).
    #[error("{message}")]
    #[non_exhaustive]
    SubscriptionDoesNotExist {
        /// The error message.
        message: String,
    },

    /// `SubscriptionInUseException` (a `SubscriptionException`).
    #[error("{message}")]
    #[non_exhaustive]
    SubscriptionInUse {
        /// The error message.
        message: String,
    },

    /// `SubscriptionInvalidStateException` (a `SubscriptionException`).
    #[error("{message}")]
    #[non_exhaustive]
    SubscriptionInvalidState {
        /// The error message.
        message: String,
    },

    /// `SubscriptionMessageTypeException` (a `SubscriptionException`).
    #[error("{message}")]
    #[non_exhaustive]
    SubscriptionMessageType {
        /// The error message.
        message: String,
    },

    /// `SubscriptionNameException` (a `SubscriptionException`).
    #[error("{message}")]
    #[non_exhaustive]
    SubscriptionName {
        /// The error message.
        message: String,
    },

    // ----- Raven.Client.Exceptions.Routing -----
    /// The server doesn't know the requested endpoint (`RouteNotFoundException`).
    #[error("{message}")]
    #[non_exhaustive]
    RouteNotFound {
        /// The error message.
        message: String,
    },

    // ----- Raven.Client.Exceptions.SchemaValidation -----
    /// A document doesn't match its collection's JSON schema (`SchemaValidationException`).
    #[error("{message}")]
    #[non_exhaustive]
    SchemaValidation {
        /// The error message.
        message: String,
    },

    // ----- Raven.Client.Exceptions.Security -----
    /// `AuthenticationException` (a `SecurityException`).
    #[error("{message}")]
    #[non_exhaustive]
    Authentication {
        /// The error message.
        message: String,
    },

    /// Access was denied, usually HTTP 403 (`AuthorizationException`, a `SecurityException`).
    #[error("{message}")]
    #[non_exhaustive]
    Authorization {
        /// The error message.
        message: String,
    },

    /// `CertificateNameMismatchException` (an `AuthenticationException`).
    #[error("{message}")]
    #[non_exhaustive]
    CertificateNameMismatch {
        /// The error message.
        message: String,
    },

    /// `InsufficientTransportLayerProtectionException` (a `SecurityException`).
    #[error("{message}")]
    #[non_exhaustive]
    InsufficientTransportLayerProtection {
        /// The error message.
        message: String,
    },

    // ----- Raven.Client.Exceptions.Server -----
    /// `ServerLoadFailureException`.
    #[error("{message}")]
    #[non_exhaustive]
    ServerLoadFailure {
        /// The error message.
        message: String,
    },

    // ----- Raven.Client.Exceptions.Sharding -----
    /// A request to one shard of a sharded database failed (`ExecutionForShardException`).
    ///
    /// Only the client raises it; C# can't create it from a server error, so a server error
    /// naming it becomes [`Error::Server`].
    #[error("{message}")]
    #[non_exhaustive]
    ExecutionForShard {
        /// `Shard {shard_number} execution failed with an exception`.
        message: String,
        /// The shard that failed.
        shard_number: i32,
        /// Why it failed.
        #[source]
        source: Option<Box<Error>>,
    },

    /// `NotSupportedInShardingException`.
    #[error("{message}")]
    #[non_exhaustive]
    NotSupportedInSharding {
        /// The error message.
        message: String,
    },

    /// `ShardMismatchException`.
    #[error("{message}")]
    #[non_exhaustive]
    ShardMismatch {
        /// The error message.
        message: String,
    },

    /// `ShardedBatchBehaviorViolationException`.
    #[error("{message}")]
    #[non_exhaustive]
    ShardedBatchBehaviorViolation {
        /// The error message.
        message: String,
    },

    /// `ShardedPatchBehaviorViolationException`.
    #[error("{message}")]
    #[non_exhaustive]
    ShardedPatchBehaviorViolation {
        /// The error message.
        message: String,
    },
}

/// One failed check of a cluster-wide transaction
/// (`ClusterTransactionConcurrencyException.ConcurrencyViolation`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct ConcurrencyViolation {
    /// What the check was on (C#'s `Type`).
    pub violation_type: ViolationOnType,
    /// The document id or compare-exchange key.
    pub id: Option<String>,
    /// The expected index.
    pub expected: i64,
    /// The actual index.
    pub actual: i64,
}

/// Port of `ClusterTransactionConcurrencyException.ViolationOnType`: what a failed check of a
/// cluster-wide transaction was on.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum ViolationOnType {
    /// A document (the default when the server doesn't say, as in C#).
    #[default]
    Document,
    /// A compare-exchange value.
    CompareExchange,
    /// A value this version doesn't know, as the server sent it.
    Unknown(String),
}

impl ViolationOnType {
    /// Reads the name (`CompareExchange`) or the numeric value (`1`) the server sends.
    pub(crate) fn parse(value: &str) -> ViolationOnType {
        match value.trim() {
            "Document" | "0" => ViolationOnType::Document,
            "CompareExchange" | "1" => ViolationOnType::CompareExchange,
            _ => ViolationOnType::Unknown(value.to_owned()),
        }
    }
}

impl Error {
    /// Whether this is one of C#'s `ConflictException` subclasses: [`Error::Concurrency`],
    /// [`Error::ClusterTransactionConcurrency`] or [`Error::DocumentConflict`].
    pub fn is_conflict(&self) -> bool {
        matches!(
            self,
            Error::Concurrency { .. }
                | Error::ClusterTransactionConcurrency { .. }
                | Error::DocumentConflict { .. }
        )
    }

    /// Whether this is a C# `ConcurrencyException`: [`Error::Concurrency`] or its subclass
    /// [`Error::ClusterTransactionConcurrency`].
    pub fn is_concurrency(&self) -> bool {
        matches!(
            self,
            Error::Concurrency { .. } | Error::ClusterTransactionConcurrency { .. }
        )
    }

    /// Whether this is one of C#'s `SecurityException` subclasses.
    pub fn is_security(&self) -> bool {
        matches!(
            self,
            Error::Authentication { .. }
                | Error::Authorization { .. }
                | Error::CertificateNameMismatch { .. }
                | Error::InsufficientTransportLayerProtection { .. }
        )
    }

    /// Whether this is a C# `AuthenticationException`: [`Error::Authentication`] or its
    /// subclass [`Error::CertificateNameMismatch`].
    pub fn is_authentication(&self) -> bool {
        matches!(
            self,
            Error::Authentication { .. } | Error::CertificateNameMismatch { .. }
        )
    }

    /// Whether this is one of C#'s `CompilationException` subclasses:
    /// [`Error::AnalyzerCompilation`], [`Error::IndexCompilation`] or
    /// [`Error::SorterCompilation`].
    pub fn is_compilation(&self) -> bool {
        matches!(
            self,
            Error::AnalyzerCompilation { .. }
                | Error::IndexCompilation { .. }
                | Error::SorterCompilation { .. }
        )
    }

    /// Whether this is a C# `JavaScriptException`: [`Error::JavaScript`] or its subclass
    /// [`Error::JavaScriptParse`].
    pub fn is_javascript(&self) -> bool {
        matches!(
            self,
            Error::JavaScript { .. } | Error::JavaScriptParse { .. }
        )
    }

    /// Whether this is one of C#'s `BulkInsertClientException` subclasses
    /// ([`Error::BulkInsertInvalidOperation`]).
    pub fn is_bulk_insert_client(&self) -> bool {
        matches!(self, Error::BulkInsertInvalidOperation { .. })
    }

    /// Whether this is one of C#'s `SubscriptionException` subclasses.
    pub fn is_subscription(&self) -> bool {
        matches!(
            self,
            Error::DocumentUnderActiveMigration { .. }
                | Error::SubscriberError { .. }
                | Error::SubscriptionChangeVectorUpdateConcurrency { .. }
                | Error::SubscriptionClosed { .. }
                | Error::SubscriptionConnectionDown { .. }
                | Error::SubscriptionCreation { .. }
                | Error::SubscriptionDoesNotBelongToNode { .. }
                | Error::SubscriptionDoesNotExist { .. }
                | Error::SubscriptionInUse { .. }
                | Error::SubscriptionInvalidState { .. }
                | Error::SubscriptionMessageType { .. }
                | Error::SubscriptionName { .. }
        )
    }

    /// Whether this is a C# `AiException`: [`Error::Ai`] or one of its subclasses
    /// ([`Error::UnsupportedAiQueryParameter`], [`Error::AiAgentParameterCollision`],
    /// [`Error::RefusedToAnswer`], [`Error::QueryToolFailed`] and the errors
    /// [`Error::is_unsuccessful_ai_request`] matches). [`Error::MissingAiAgentParameter`]
    /// isn't one.
    pub fn is_ai(&self) -> bool {
        self.is_unsuccessful_ai_request()
            || matches!(
                self,
                Error::Ai { .. }
                    | Error::UnsupportedAiQueryParameter { .. }
                    | Error::AiAgentParameterCollision { .. }
                    | Error::RefusedToAnswer { .. }
                    | Error::QueryToolFailed { .. }
            )
    }

    /// Whether this is a C# `UnsuccessfulAiRequestException`: [`Error::UnsuccessfulAiRequest`]
    /// or one of the errors [`Error::is_too_many_requests`] matches.
    pub fn is_unsuccessful_ai_request(&self) -> bool {
        self.is_too_many_requests() || matches!(self, Error::UnsuccessfulAiRequest { .. })
    }

    /// Whether this is a C# `TooManyRequestsException`: [`Error::TooManyRequests`],
    /// [`Error::RateLimit`], [`Error::InsufficientQuota`] or [`Error::TooManyTokens`].
    pub fn is_too_many_requests(&self) -> bool {
        matches!(
            self,
            Error::TooManyRequests { .. }
                | Error::RateLimit { .. }
                | Error::InsufficientQuota { .. }
                | Error::TooManyTokens { .. }
        )
    }

    /// Whether C# would throw this as a `RavenException` (or a subclass), the type most C#
    /// code catches. False for the client-side errors ([`Error::InvalidArgument`],
    /// [`Error::InvalidOperation`], [`Error::Aggregate`], [`Error::NotSupported`],
    /// [`Error::EntityLocked`], [`Error::TypeMismatch`], [`Error::Serialization`],
    /// [`Error::InvalidData`], [`Error::Transport`], [`Error::Timeout`],
    /// [`Error::Callback`]) and for the
    /// `Raven.Client` exceptions that derive from `System.Exception` directly
    /// ([`Error::AllTopologyNodesDown`], [`Error::InvalidNetworkTopology`],
    /// [`Error::LegacyReplicationViolation`], [`Error::RequestedNodeUnavailable`],
    /// [`Error::UnsuccessfulRequest`]).
    pub fn is_raven(&self) -> bool {
        !matches!(
            self,
            Error::InvalidArgument { .. }
                | Error::InvalidOperation { .. }
                | Error::Aggregate { .. }
                | Error::NotSupported { .. }
                | Error::EntityLocked { .. }
                | Error::TypeMismatch { .. }
                | Error::Serialization { .. }
                | Error::InvalidData { .. }
                | Error::Transport { .. }
                | Error::Timeout { .. }
                | Error::Callback { .. }
                | Error::AllTopologyNodesDown { .. }
                | Error::InvalidNetworkTopology { .. }
                | Error::LegacyReplicationViolation { .. }
                | Error::RequestedNodeUnavailable { .. }
                | Error::UnsuccessfulRequest { .. }
        )
    }

    pub(crate) fn invalid_argument(message: impl Into<String>) -> Self {
        Error::InvalidArgument {
            message: message.into(),
        }
    }

    pub(crate) fn invalid_operation(message: impl Into<String>) -> Self {
        Error::InvalidOperation {
            message: message.into(),
        }
    }

    pub(crate) fn not_supported(message: impl Into<String>) -> Self {
        Error::NotSupported {
            message: message.into(),
        }
    }

    /// Port of `RavenCommand.ThrowInvalidResponse`: `InvalidDataException("Response is
    /// invalid.")`.
    pub(crate) fn invalid_response() -> Self {
        Error::InvalidData {
            message: "Response is invalid.".to_owned(),
            source: None,
        }
    }

    /// A response body that didn't deserialize into the expected type.
    pub(crate) fn deserialization(what: &str, source: serde_json::Error) -> Self {
        Error::InvalidData {
            message: format!("could not read {what}: {source}"),
            source: Some(Box::new(source)),
        }
    }

    /// A value that didn't serialize to JSON.
    pub(crate) fn serialization(what: &str, source: serde_json::Error) -> Self {
        Error::Serialization {
            message: format!("could not serialize {what}: {source}"),
            source: Some(Box::new(source)),
        }
    }

    /// Port of `DatabaseDoesNotExistException.Throw(databaseName)`.
    pub(crate) fn database_does_not_exist(database_name: &str) -> Self {
        Error::DatabaseDoesNotExist {
            message: format!("Database '{database_name}' does not exist."),
        }
    }

    /// Port of `UnsuccessfulRequestException(msg)` and `(msg, exception)`.
    pub(crate) fn unsuccessful_request(message: &str, source: Option<Error>) -> Self {
        match source {
            None => Error::UnsuccessfulRequest {
                message: format!("{message} Request to a server has failed."),
                source: None,
            },
            Some(source) => Error::UnsuccessfulRequest {
                message: format!("{message} Request to a server has failed. Reason: {source}"),
                source: Some(Box::new(source)),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + 'static>() {}
        assert_send_sync::<Error>();
    }

    #[test]
    fn conflict_and_security_helpers() {
        let concurrency = Error::Concurrency {
            message: "x".into(),
            id: None,
            expected_change_vector: None,
            actual_change_vector: None,
        };
        assert!(concurrency.is_conflict());
        assert!(concurrency.is_concurrency());
        assert!(!concurrency.is_security());
        let auth = Error::Authorization {
            message: "x".into(),
        };
        assert!(auth.is_security());
        assert!(!auth.is_authentication());
        assert!(!auth.is_conflict());
        let conflict = Error::DocumentConflict {
            message: "x".into(),
            doc_id: None,
            largest_etag: 0,
        };
        assert!(conflict.is_conflict());
        assert!(!conflict.is_concurrency());
    }

    // Each helper mirrors a C# base class; `is_raven` mirrors `RavenException`.
    #[test]
    fn base_class_helpers_match_the_csharp_hierarchy() {
        let m = || "x".to_owned();
        assert!(Error::CertificateNameMismatch { message: m() }.is_authentication());
        assert!(Error::CertificateNameMismatch { message: m() }.is_security());
        assert!(
            Error::IndexCompilation {
                message: m(),
                index_definition_property: None,
                problematic_text: None
            }
            .is_compilation()
        );
        assert!(Error::SorterCompilation { message: m() }.is_compilation());
        assert!(Error::JavaScriptParse { message: m() }.is_javascript());
        assert!(Error::BulkInsertInvalidOperation { message: m() }.is_bulk_insert_client());
        assert!(!Error::BulkInsertAborted { message: m() }.is_bulk_insert_client());
        assert!(
            Error::SubscriptionClosed {
                message: m(),
                can_reconnect: false,
                no_docs_left: false,
            }
            .is_subscription()
        );
        assert!(!Error::ChangeProcessing { message: m() }.is_subscription());

        assert!(Error::DatabaseDoesNotExist { message: m() }.is_raven());
        assert!(
            Error::Server {
                type_name: m(),
                message: m(),
                status: http::StatusCode::INTERNAL_SERVER_ERROR
            }
            .is_raven()
        );
        assert!(!Error::invalid_operation("x").is_raven());
        assert!(!Error::RequestedNodeUnavailable { message: m() }.is_raven());
        assert!(
            !Error::AllTopologyNodesDown {
                message: m(),
                failed_topology: None,
                inner: Vec::new()
            }
            .is_raven()
        );
    }

    // AiExceptions.cs: AiException > UnsuccessfulAiRequestException > TooManyRequestsException.
    #[test]
    fn ai_helpers_match_the_csharp_hierarchy() {
        let m = || "x".to_owned();
        let rate_limit = Error::RateLimit {
            message: m(),
            status_code: Some(http::StatusCode::TOO_MANY_REQUESTS),
            retry_after: None,
        };
        assert!(rate_limit.is_too_many_requests());
        assert!(rate_limit.is_unsuccessful_ai_request());
        assert!(rate_limit.is_ai());
        assert!(rate_limit.is_raven());
        let unsuccessful = Error::UnsuccessfulAiRequest {
            message: m(),
            status_code: None,
        };
        assert!(!unsuccessful.is_too_many_requests());
        assert!(unsuccessful.is_unsuccessful_ai_request());
        assert!(unsuccessful.is_ai());
        let refused = Error::RefusedToAnswer {
            message: m(),
            refusal: None,
            finish_reason: None,
        };
        assert!(refused.is_ai());
        assert!(!refused.is_unsuccessful_ai_request());
        assert!(Error::QueryToolFailed { message: m() }.is_ai());
        assert!(!Error::MissingAiAgentParameter { message: m() }.is_ai());
        assert!(Error::MissingAiAgentParameter { message: m() }.is_raven());
        assert!(!Error::SchemaValidation { message: m() }.is_ai());
        assert!(Error::SchemaValidation { message: m() }.is_raven());
    }

    #[test]
    fn violation_types_parse_names_and_numbers() {
        assert_eq!(
            ViolationOnType::parse("Document"),
            ViolationOnType::Document
        );
        assert_eq!(
            ViolationOnType::parse("CompareExchange"),
            ViolationOnType::CompareExchange
        );
        assert_eq!(
            ViolationOnType::parse("1"),
            ViolationOnType::CompareExchange
        );
        assert_eq!(
            ViolationOnType::parse("Other"),
            ViolationOnType::Unknown("Other".into())
        );
    }

    #[test]
    fn messages_match_csharp() {
        assert_eq!(
            Error::database_does_not_exist("Northwind").to_string(),
            "Database 'Northwind' does not exist."
        );
        assert_eq!(
            Error::invalid_response().to_string(),
            "Response is invalid."
        );
        assert_eq!(
            Error::unsuccessful_request("http://a", None).to_string(),
            "http://a Request to a server has failed."
        );
        let inner = Error::Timeout {
            message: "slow".into(),
        };
        assert_eq!(
            Error::unsuccessful_request("http://a", Some(inner)).to_string(),
            "http://a Request to a server has failed. Reason: slow"
        );
    }
}
