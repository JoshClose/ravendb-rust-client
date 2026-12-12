//! Port of `Raven.Client/Documents/Conventions/DocumentConventions.cs`.
//!
//! Not ported here:
//!
//! - `FindIdentityProperty` and `GetIdentityProperty` are decided at compile time by
//!   `#[derive(Document)]` (`#[ravendb(id)]` picks the field).
//! - `BulkInsert.TrySerializeEntityToJsonStream`, a custom serializer for bulk insert: an
//!   entity's `Serialize` implementation is that hook.
//! - LINQ and Newtonsoft conventions (`FindPropertyNameForIndex` and its variants,
//!   `PropertyNameConverter`, `ShouldApplyPropertyNameConverter`, `TypeIsKnownServerSide`,
//!   `RegisterQueryValueConverter`, `RegisterCustomQueryTranslator`, `Serialization`), the
//!   .NET HTTP-client hooks (`HttpClientType`, `CreateHttpClient`,
//!   `ConfigureHttpMessageHandler`), `ResolveTypeFromClrTypeName` (reflection),
//!   `MaxContextSizeToKeep` (blittable memory) and `DisposeCertificate` are n/a, as is the
//!   obsolete `FindPropertyNameForIndexDefinition` (LINQ index definitions).

use super::change_tracking::ChangeTracking;
use super::collection_name::{default_collection_name, default_document_id_prefix};
use super::entity::{EntityRef, EntityType};
use super::session_patch_behavior::SessionPatchBehavior;
use crate::constants::documents::metadata;
use crate::documents::operations::OperationStatusFetchMode;
use crate::documents::session::{OptimisticConcurrencyMode, ShardedBatchBehavior};
use crate::exceptions::{Error, Result};
use crate::http::{
    AggressiveCacheMode, AggressiveCacheOptions, HttpCompressionAlgorithm, LoadBalanceBehavior,
    ReadBalanceBehavior,
};
use futures_util::future::BoxFuture;
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// The conventions of a document store: how the client talks to the server and maps
/// documents. Immutable once built, which gives C#'s "frozen after `Initialize()`" rule by
/// construction, and cheap to clone.
///
/// ```
/// use ravendb_client::DocumentConventions;
/// use std::time::Duration;
///
/// let conventions = DocumentConventions::builder()
///     .max_number_of_requests_per_session(50)
///     .request_timeout(Duration::from_secs(30))
///     .build()?;
/// assert_eq!(conventions.max_number_of_requests_per_session(), 50);
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct DocumentConventions {
    inner: Arc<Conventions>,
}

#[derive(Debug, Clone)]
struct Conventions {
    read_balance_behavior: ReadBalanceBehavior,
    load_balance_behavior: LoadBalanceBehavior,
    load_balancer_context_seed: i32,
    max_number_of_requests_per_session: i32,
    identity_parts_separator: char,
    max_http_cache_size: u64,
    use_http_compression: bool,
    use_http_decompression: bool,
    http_compression_algorithm: HttpCompressionAlgorithm,
    request_timeout: Option<Duration>,
    global_http_client_timeout: Duration,
    first_broadcast_attempt_timeout: Duration,
    second_broadcast_attempt_timeout: Duration,
    wait_for_indexes_after_save_changes_timeout: Duration,
    wait_for_non_stale_results_timeout: Duration,
    wait_for_replication_after_save_changes_timeout: Duration,
    http_pooled_connection_lifetime: Option<Duration>,
    http_pooled_connection_idle_timeout: Option<Duration>,
    disable_topology_updates: bool,
    disable_topology_cache: bool,
    topology_cache_location: Option<PathBuf>,
    send_application_identifier: bool,
    aggressive_cache: AggressiveCacheOptions,
    optimistic_concurrency_mode: OptimisticConcurrencyMode,
    /// C#'s `_useOptimisticConcurrencyWasSet`: the obsolete setter was used.
    use_optimistic_concurrency_was_set: bool,
    /// C#'s `_optimisticConcurrencyModeWasSet`.
    optimistic_concurrency_mode_was_set: bool,
    session_patch_behavior: SessionPatchBehavior,
    preserve_document_properties_not_found_on_model: bool,
    add_id_field_to_dynamic_objects: bool,
    save_enums_as_integers: bool,
    save_enums_as_integers_for_patching: bool,
    disable_tcp_compression: bool,
    bulk_insert_time_series_batch_size: i32,
    sharding_batch_behavior: ShardedBatchBehavior,
    operation_status_fetch_mode: OperationStatusFetchMode,
    disable_atomic_document_writes_in_cluster_wide_transaction: Option<bool>,
    find_collection_name: Option<Hook<FindCollectionName>>,
    find_collection_name_for_dynamic: Option<Hook<FindCollectionNameForDynamic>>,
    transform_type_collection_name_to_document_id_prefix: Option<Hook<TransformCollectionName>>,
    find_identity_property_name_from_collection_name: Option<Hook<TransformCollectionName>>,
    async_document_id_generator: Option<Hook<DocumentIdGenerator>>,
    id_conventions: Vec<(TypeId, Hook<DocumentIdGenerator>)>,
    find_rust_type_name: Option<Hook<FindTypeName>>,
    clr_type_names: HashMap<TypeId, String>,
    load_balancer_per_session_context_selector: Option<Hook<TransformCollectionName>>,
    change_tracking: ChangeTracking,
    should_ignore_entity_changes: Option<Hook<ShouldIgnoreEntityChanges>>,
    find_clr_type: Option<Hook<FindClrType>>,
}

type FindCollectionName = dyn Fn(&EntityType) -> Option<String> + Send + Sync;
type FindCollectionNameForDynamic = dyn Fn(&serde_json::Value) -> Option<String> + Send + Sync;
type TransformCollectionName = dyn Fn(&str) -> String + Send + Sync;
type DocumentIdGenerator =
    dyn Fn(&str, EntityRef<'_>) -> BoxFuture<'static, Result<Option<String>>> + Send + Sync;
type FindTypeName = dyn Fn(&EntityType) -> Option<String> + Send + Sync;
type ShouldIgnoreEntityChanges = dyn Fn(EntityRef<'_>, &str) -> bool + Send + Sync;
type FindClrType = dyn Fn(&str, &serde_json::Value) -> Option<String> + Send + Sync;

/// A convention closure (C#'s `Func<…>` properties).
struct Hook<F: ?Sized>(Arc<F>);

impl<F: ?Sized> Clone for Hook<F> {
    fn clone(&self) -> Self {
        Hook(self.0.clone())
    }
}

impl<F: ?Sized> fmt::Debug for Hook<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Fn")
    }
}

impl Default for Conventions {
    fn default() -> Self {
        Self {
            read_balance_behavior: ReadBalanceBehavior::None,
            load_balance_behavior: LoadBalanceBehavior::None,
            load_balancer_context_seed: 0,
            max_number_of_requests_per_session: 30,
            identity_parts_separator: '/',
            // C#: 128 MB on 64-bit platforms, 32 MB on 32-bit ones.
            max_http_cache_size: if cfg!(target_pointer_width = "64") {
                128 * 1024 * 1024
            } else {
                32 * 1024 * 1024
            },
            use_http_compression: true,
            use_http_decompression: true,
            // C# 7.2 defaults to zstd wherever it is available (FEATURE_ZSTD_SUPPORT); this
            // client always has it.
            http_compression_algorithm: HttpCompressionAlgorithm::Zstd,
            request_timeout: None,
            global_http_client_timeout: Duration::from_secs(12 * 60 * 60),
            first_broadcast_attempt_timeout: Duration::from_secs(5),
            second_broadcast_attempt_timeout: Duration::from_secs(30),
            wait_for_indexes_after_save_changes_timeout: Duration::from_secs(15),
            wait_for_non_stale_results_timeout: Duration::from_secs(15),
            wait_for_replication_after_save_changes_timeout: Duration::from_secs(15),
            http_pooled_connection_lifetime: None,
            http_pooled_connection_idle_timeout: None,
            disable_topology_updates: false,
            disable_topology_cache: false,
            topology_cache_location: None,
            send_application_identifier: true,
            aggressive_cache: AggressiveCacheOptions::new(
                Duration::from_secs(24 * 60 * 60),
                AggressiveCacheMode::TrackChanges,
            ),
            optimistic_concurrency_mode: OptimisticConcurrencyMode::None,
            use_optimistic_concurrency_was_set: false,
            optimistic_concurrency_mode_was_set: false,
            session_patch_behavior: SessionPatchBehavior::JsonPatch,
            preserve_document_properties_not_found_on_model: true,
            add_id_field_to_dynamic_objects: true,
            save_enums_as_integers: false,
            save_enums_as_integers_for_patching: false,
            disable_tcp_compression: false,
            bulk_insert_time_series_batch_size: 1024,
            sharding_batch_behavior: ShardedBatchBehavior::Default,
            operation_status_fetch_mode: OperationStatusFetchMode::ChangesApi,
            disable_atomic_document_writes_in_cluster_wide_transaction: None,
            find_collection_name: None,
            find_collection_name_for_dynamic: None,
            transform_type_collection_name_to_document_id_prefix: None,
            find_identity_property_name_from_collection_name: None,
            async_document_id_generator: None,
            id_conventions: Vec::new(),
            find_rust_type_name: None,
            clr_type_names: HashMap::new(),
            load_balancer_per_session_context_selector: None,
            change_tracking: ChangeTracking::DirtyFlags,
            should_ignore_entity_changes: None,
            find_clr_type: None,
        }
    }
}

impl Default for DocumentConventions {
    fn default() -> Self {
        Self {
            inner: Arc::new(Conventions::default()),
        }
    }
}

/// Builds [`DocumentConventions`]; see [`DocumentConventions::builder`].
#[derive(Debug, Clone, Default)]
#[must_use]
pub struct DocumentConventionsBuilder {
    conventions: Conventions,
    /// The first error a setter ran into (C# throws from the setter); `build` returns it.
    error: Option<&'static str>,
}

macro_rules! getters {
    ($($(#[$doc:meta])* $name:ident: Option<$ty:ty> ?;)*) => {
        impl DocumentConventions {
            $(
                $(#[$doc])*
                pub fn $name(&self) -> Option<$ty> {
                    self.inner.$name.clone()
                }
            )*
        }
        impl DocumentConventionsBuilder {
            $(
                $(#[$doc])*
                pub fn $name(mut self, value: $ty) -> Self {
                    self.conventions.$name = Some(value);
                    self
                }
            )*
        }
    };
    ($($(#[$doc:meta])* $name:ident: $ty:ty;)*) => {
        impl DocumentConventions {
            $(
                $(#[$doc])*
                pub fn $name(&self) -> $ty {
                    self.inner.$name.clone()
                }
            )*
        }
        impl DocumentConventionsBuilder {
            $(
                $(#[$doc])*
                pub fn $name(mut self, value: $ty) -> Self {
                    self.conventions.$name = value;
                    self
                }
            )*
        }
    };
}

getters! {
    /// Port of `ReadBalanceBehavior` (default `None`).
    read_balance_behavior: ReadBalanceBehavior;
    /// Port of `LoadBalanceBehavior` (default `None`).
    load_balance_behavior: LoadBalanceBehavior;
    /// Port of `LoadBalancerContextSeed` (default 0).
    load_balancer_context_seed: i32;
    /// Port of `MaxNumberOfRequestsPerSession` (default 30).
    max_number_of_requests_per_session: i32;
    /// Port of `IdentityPartsSeparator` (default `/`; `|` is rejected by `build`).
    identity_parts_separator: char;
    /// Port of `MaxHttpCacheSize`, in bytes (default 128 MiB on 64-bit platforms).
    max_http_cache_size: u64;
    /// Port of `UseHttpCompression`: compress request bodies and ask for compressed
    /// responses (default true).
    use_http_compression: bool;
    /// Port of `UseHttpDecompression`: accept gzip and deflate responses (default true).
    use_http_decompression: bool;
    /// Port of `HttpCompressionAlgorithm` (default zstd).
    http_compression_algorithm: HttpCompressionAlgorithm;
    /// Port of `GlobalHttpClientTimeout`: the longest any request may take (default 12
    /// hours).
    global_http_client_timeout: Duration;
    /// Port of `FirstBroadcastAttemptTimeout` (default 5 seconds).
    first_broadcast_attempt_timeout: Duration;
    /// Port of `SecondBroadcastAttemptTimeout` (default 30 seconds).
    second_broadcast_attempt_timeout: Duration;
    /// Port of `WaitForIndexesAfterSaveChangesTimeout` (default 15 seconds).
    wait_for_indexes_after_save_changes_timeout: Duration;
    /// Port of `WaitForNonStaleResultsTimeout` (default 15 seconds).
    wait_for_non_stale_results_timeout: Duration;
    /// Port of `WaitForReplicationAfterSaveChangesTimeout` (default 15 seconds).
    wait_for_replication_after_save_changes_timeout: Duration;
    /// Port of `DisableTopologyUpdates`: talk to the given URLs only (default false).
    disable_topology_updates: bool;
    /// Port of `DisableTopologyCache` (default false).
    disable_topology_cache: bool;
    /// Port of `SendApplicationIdentifier` (default true).
    send_application_identifier: bool;
    /// Port of `AggressiveCache` (default one day, tracking changes).
    aggressive_cache: AggressiveCacheOptions;
    /// Port of `PreserveDocumentPropertiesNotFoundOnModel` (default true).
    preserve_document_properties_not_found_on_model: bool;
    /// Port of `AddIdFieldToDynamicObjects` (default true).
    add_id_field_to_dynamic_objects: bool;
    /// Port of `SaveEnumsAsIntegers` (default false).
    save_enums_as_integers: bool;
    /// Port of `SaveEnumsAsIntegersForPatching` (default false).
    save_enums_as_integers_for_patching: bool;
    /// Port of `SessionPatchBehavior`: whether the session's `patch` methods send JSON Patch
    /// (the default) or JavaScript patches.
    session_patch_behavior: SessionPatchBehavior;
    /// Port of `DisableTcpCompression`: don't compress TCP connections (subscriptions,
    /// replication) (default false).
    disable_tcp_compression: bool;
    /// Port of `BulkInsert.TimeSeriesBatchSize`: how many time-series entries bulk insert
    /// sends at once (default 1024; `build` rejects values below 1).
    bulk_insert_time_series_batch_size: i32;
    /// Port of `Sharding.BatchBehavior`: the [`ShardedBatchBehavior`] of sessions whose
    /// [`SessionOptions`](crate::documents::session::SessionOptions) don't set one (default
    /// [`Default`](ShardedBatchBehavior::Default), which leaves it to the server).
    sharding_batch_behavior: ShardedBatchBehavior;
    /// Port of `OperationStatusFetchMode`: how operation handles learn that their operation
    /// completed (default [`ChangesApi`](OperationStatusFetchMode::ChangesApi), falling back
    /// to polling when the WebSocket can't connect).
    operation_status_fetch_mode: OperationStatusFetchMode;
    /// How sessions find changed entities (ADR-0001): [`ChangeTracking::DirtyFlags`] (the
    /// default) or [`ChangeTracking::FullDiff`], the C# behavior. Not a C# convention.
    change_tracking: ChangeTracking;
}

getters! {
    /// Port of `RequestTimeout`: the default timeout of each request (default none).
    request_timeout: Option<Duration>?;
    /// Port of `HttpPooledConnectionLifetime` (default none).
    http_pooled_connection_lifetime: Option<Duration>?;
    /// Port of `HttpPooledConnectionIdleTimeout` (default none).
    http_pooled_connection_idle_timeout: Option<Duration>?;
    /// Port of `TopologyCacheLocation`; `None` means the executable's directory.
    topology_cache_location: Option<PathBuf>?;
    /// Port of `DisableAtomicDocumentWritesInClusterWideTransaction` (default none).
    disable_atomic_document_writes_in_cluster_wide_transaction: Option<bool>?;
}

/// Optimistic concurrency.
impl DocumentConventions {
    /// Port of `OptimisticConcurrencyMode`: the default of every session opened from the
    /// store (default [`OptimisticConcurrencyMode::None`]).
    pub fn optimistic_concurrency_mode(&self) -> OptimisticConcurrencyMode {
        self.inner.optimistic_concurrency_mode
    }

    /// Port of the obsolete `UseOptimisticConcurrency`: whether
    /// [`optimistic_concurrency_mode`](Self::optimistic_concurrency_mode) is anything but
    /// [`OptimisticConcurrencyMode::None`].
    #[deprecated(note = "use `optimistic_concurrency_mode` instead")]
    pub fn use_optimistic_concurrency(&self) -> bool {
        self.inner.optimistic_concurrency_mode != OptimisticConcurrencyMode::None
    }
}

impl DocumentConventionsBuilder {
    /// Port of `OptimisticConcurrencyMode`. Can't be combined with the obsolete
    /// [`use_optimistic_concurrency`](Self::use_optimistic_concurrency): `build` fails when
    /// both are set.
    pub fn optimistic_concurrency_mode(mut self, value: OptimisticConcurrencyMode) -> Self {
        if self.conventions.use_optimistic_concurrency_was_set {
            self.fail(
                "OptimisticConcurrencyMode cannot be set when UseOptimisticConcurrency was set. \
                 Please use OptimisticConcurrencyMode instead of UseOptimisticConcurrency.",
            );
        }
        self.conventions.optimistic_concurrency_mode_was_set = true;
        self.conventions.optimistic_concurrency_mode = value;
        self
    }

    /// Port of the obsolete `UseOptimisticConcurrency`: true sets
    /// [`OptimisticConcurrencyMode::Writes`], false [`OptimisticConcurrencyMode::None`].
    /// Can't be combined with
    /// [`optimistic_concurrency_mode`](Self::optimistic_concurrency_mode).
    #[deprecated(note = "use `optimistic_concurrency_mode` instead")]
    pub fn use_optimistic_concurrency(mut self, value: bool) -> Self {
        if self.conventions.optimistic_concurrency_mode_was_set {
            self.fail(
                "UseOptimisticConcurrency cannot be set when OptimisticConcurrencyMode was set. \
                 Please use OptimisticConcurrencyMode instead of UseOptimisticConcurrency.",
            );
        }
        self.conventions.use_optimistic_concurrency_was_set = true;
        self.conventions.optimistic_concurrency_mode = if value {
            OptimisticConcurrencyMode::Writes
        } else {
            OptimisticConcurrencyMode::None
        };
        self
    }

    /// Keeps the first error for `build`.
    fn fail(&mut self, message: &'static str) {
        self.error.get_or_insert(message);
    }
}

impl DocumentConventions {
    /// A builder starting from the defaults.
    pub fn builder() -> DocumentConventionsBuilder {
        DocumentConventionsBuilder::default()
    }

    /// A builder starting from these conventions.
    pub fn to_builder(&self) -> DocumentConventionsBuilder {
        DocumentConventionsBuilder {
            conventions: (*self.inner).clone(),
            error: None,
        }
    }
}

/// Collection names and document ids.
impl DocumentConventions {
    /// Port of `GetCollectionName(Type)`: the collection documents of this type are stored in.
    ///
    /// The [`find_collection_name`](DocumentConventionsBuilder::find_collection_name)
    /// closure decides; when there is none or it returns `None`, the collection set with
    /// `#[ravendb(collection = "…")]` on a `#[derive(Document)]` type
    /// ([`EntityType::document_collection`]), and then
    /// [`default_get_collection_name`](Self::default_get_collection_name). `Ok(None)` means
    /// documents of the type have no collection.
    ///
    /// ```
    /// use ravendb_client::documents::conventions::EntityType;
    /// use ravendb_client::DocumentConventions;
    ///
    /// struct Person;
    /// let conventions = DocumentConventions::default();
    /// assert_eq!(
    ///     conventions.collection_name(&EntityType::of::<Person>())?.as_deref(),
    ///     Some("People")
    /// );
    /// # Ok::<(), ravendb_client::Error>(())
    /// ```
    pub fn collection_name(&self, entity_type: &EntityType) -> Result<Option<String>> {
        if let Some(Hook(find)) = &self.inner.find_collection_name
            && let Some(name) = find(entity_type)
        {
            return Ok(Some(name));
        }
        if let Some(collection) = entity_type.document_collection() {
            return Ok(Some(collection.to_owned()));
        }
        Self::default_get_collection_name(entity_type)
    }

    /// Port of `GetCollectionName(object)`: the collection of an entity. For a
    /// `serde_json::Value` (C#'s dynamic objects) the
    /// [`find_collection_name_for_dynamic`](DocumentConventionsBuilder::find_collection_name_for_dynamic)
    /// closure decides when there is one; otherwise this is
    /// [`collection_name`](Self::collection_name) of the entity's type.
    pub fn collection_name_for_entity(&self, entity: EntityRef<'_>) -> Result<Option<String>> {
        if let Some(Hook(find)) = &self.inner.find_collection_name_for_dynamic
            && let Some(value) = entity.downcast_ref::<serde_json::Value>()
        {
            return Ok(find(value));
        }
        self.collection_name(entity.entity_type())
    }

    /// Port of `DefaultGetCollectionName`: the pluralized type name (`User` → `Users`,
    /// `Person` → `People`), with `Of` and the argument collections for generic types
    /// (`Box<User>` → `BoxesOfUsers`).
    ///
    /// The name is the last path segment of [`EntityType::name`]. `serde_json::Value`,
    /// closures, tuples, arrays, slices and pointers have no collection (`Ok(None)`); trait
    /// objects fail with [`Error::InvalidOperation`], as C# fails for interfaces.
    pub fn default_get_collection_name(entity_type: &EntityType) -> Result<Option<String>> {
        default_collection_name(entity_type.name())
    }

    /// Port of `TransformTypeCollectionNameToDocumentIdPrefix`: the id prefix for a
    /// collection (`Users` → `users`). Uses the closure set on the builder, or
    /// [`default_transform_collection_name_to_document_id_prefix`](Self::default_transform_collection_name_to_document_id_prefix).
    pub fn transform_type_collection_name_to_document_id_prefix(
        &self,
        collection_name: &str,
    ) -> String {
        match &self
            .inner
            .transform_type_collection_name_to_document_id_prefix
        {
            Some(Hook(transform)) => transform(collection_name),
            None => Self::default_transform_collection_name_to_document_id_prefix(collection_name),
        }
    }

    /// Port of `DefaultTransformCollectionNameToDocumentIdPrefix`: a name with at most one
    /// upper-case letter is lower-cased (`Users` → `users`); other names are kept as they are
    /// (`OrderLines`).
    ///
    /// ```
    /// use ravendb_client::DocumentConventions;
    ///
    /// assert_eq!(DocumentConventions::default_transform_collection_name_to_document_id_prefix("Users"), "users");
    /// assert_eq!(DocumentConventions::default_transform_collection_name_to_document_id_prefix("OrderLines"), "OrderLines");
    /// ```
    pub fn default_transform_collection_name_to_document_id_prefix(
        collection_name: &str,
    ) -> String {
        default_document_id_prefix(collection_name)
    }

    /// Port of `FindIdentityPropertyNameFromCollectionName`: the name of the identity
    /// property for documents of a collection (default `Id`).
    pub fn find_identity_property_name_from_collection_name(
        &self,
        collection_name: &str,
    ) -> String {
        match &self.inner.find_identity_property_name_from_collection_name {
            Some(Hook(find)) => find(collection_name),
            None => "Id".to_owned(),
        }
    }

    /// Port of `GenerateDocumentIdAsync`: a new id for `entity` in `database`.
    ///
    /// An id convention registered for the entity's type
    /// ([`register_id_convention`](DocumentConventionsBuilder::register_id_convention))
    /// decides; otherwise the
    /// [`async_document_id_generator`](DocumentConventionsBuilder::async_document_id_generator),
    /// which [`DocumentStoreBuilder::initialize`](crate::DocumentStoreBuilder::initialize)
    /// sets to the store's HiLo generator unless one was configured. `None` means the entity
    /// gets no id (its type has no collection). Conventions without a generator (not built by
    /// a store) fail with [`Error::InvalidOperation`].
    pub fn generate_document_id(
        &self,
        database: &str,
        entity: EntityRef<'_>,
    ) -> impl Future<Output = Result<Option<String>>> + Send + use<> {
        let type_id = entity.entity_type().id();
        let generator = self
            .inner
            .id_conventions
            .iter()
            .find(|(registered, _)| *registered == type_id)
            .map(|(_, hook)| hook)
            .or(self.inner.async_document_id_generator.as_ref());
        let future = generator.map(|Hook(generate)| generate(database, entity));
        async move {
            match future {
                Some(future) => future.await,
                None => Err(Error::invalid_operation(
                    "The conventions have no document id generator. DocumentStoreBuilder::initialize sets one, or set async_document_id_generator.",
                )),
            }
        }
    }

    /// Whether an [`async_document_id_generator`](DocumentConventionsBuilder::async_document_id_generator)
    /// is set (C#'s `AsyncDocumentIdGenerator != null`).
    pub fn has_async_document_id_generator(&self) -> bool {
        self.inner.async_document_id_generator.is_some()
    }

    /// The type-name metadata written for documents of a type (ADR-0004): the metadata key
    /// and its value.
    ///
    /// A .NET type name registered with
    /// [`clr_type_name`](DocumentConventionsBuilder::clr_type_name) is written as
    /// `Raven-Clr-Type`, for documents shared with C# applications. Otherwise
    /// `Raven-Rust-Type` holds the name from the
    /// [`find_rust_type_name`](DocumentConventionsBuilder::find_rust_type_name) closure, by
    /// default the name `#[derive(Document)]` generated ([`EntityType::document_type_name`]) or
    /// else [`EntityType::name`]. `serde_json::Value` documents get none by default, like C#'s
    /// dynamic objects.
    ///
    /// ```
    /// use ravendb_client::documents::conventions::EntityType;
    /// use ravendb_client::DocumentConventions;
    ///
    /// struct User;
    /// let conventions = DocumentConventions::builder()
    ///     .clr_type_name::<User>("MyApp.Models.User, MyApp")
    ///     .build()?;
    /// assert_eq!(
    ///     conventions.type_name_metadata(&EntityType::of::<User>()),
    ///     Some(("Raven-Clr-Type", "MyApp.Models.User, MyApp".to_owned()))
    /// );
    /// # Ok::<(), ravendb_client::Error>(())
    /// ```
    pub fn type_name_metadata(&self, entity_type: &EntityType) -> Option<(&'static str, String)> {
        if let Some(name) = self.inner.clr_type_names.get(&entity_type.id()) {
            return Some((metadata::RAVEN_CLR_TYPE, name.clone()));
        }
        let name = match &self.inner.find_rust_type_name {
            Some(Hook(find)) => find(entity_type),
            None if entity_type.is::<serde_json::Value>() => None,
            None => Some(
                entity_type
                    .document_type_name()
                    .unwrap_or(entity_type.name())
                    .to_owned(),
            ),
        };
        name.map(|name| (metadata::RAVEN_RUST_TYPE, name))
    }

    /// Port of `LoadBalancerPerSessionContextSelector`: the load-balancing context for a
    /// session on `database`, when a selector is set.
    pub fn load_balancer_per_session_context_selector(&self, database: &str) -> Option<String> {
        self.inner
            .load_balancer_per_session_context_selector
            .as_ref()
            .map(|Hook(select)| select(database))
    }

    /// These conventions with `generator` as the document id generator, for the store's
    /// HiLo generator (C# assigns `AsyncDocumentIdGenerator` in `Initialize`).
    pub(crate) fn with_document_id_generator<F>(&self, generator: F) -> DocumentConventions
    where
        F: Fn(&str, EntityRef<'_>) -> BoxFuture<'static, Result<Option<String>>>
            + Send
            + Sync
            + 'static,
    {
        let mut conventions = (*self.inner).clone();
        conventions.async_document_id_generator = Some(Hook(Arc::new(generator)));
        DocumentConventions {
            inner: Arc::new(conventions),
        }
    }
}

/// Collection names and document ids.
impl DocumentConventionsBuilder {
    /// Port of `FindCollectionName`: decides the collection of a type. Return `None` to use
    /// [`DocumentConventions::default_get_collection_name`].
    ///
    /// ```
    /// use ravendb_client::DocumentConventions;
    /// use ravendb_client::documents::conventions::EntityType;
    ///
    /// struct Customer;
    /// let conventions = DocumentConventions::builder()
    ///     .find_collection_name(|t| t.is::<Customer>().then(|| "Clients".to_owned()))
    ///     .build()?;
    /// assert_eq!(
    ///     conventions.collection_name(&EntityType::of::<Customer>())?.as_deref(),
    ///     Some("Clients")
    /// );
    /// # Ok::<(), ravendb_client::Error>(())
    /// ```
    pub fn find_collection_name<F>(mut self, find: F) -> Self
    where
        F: Fn(&EntityType) -> Option<String> + Send + Sync + 'static,
    {
        self.conventions.find_collection_name = Some(Hook(Arc::new(find)));
        self
    }

    /// Port of `FindCollectionNameForDynamic`: decides the collection of a
    /// `serde_json::Value` entity, typically from one of its properties. `None` means no
    /// collection.
    pub fn find_collection_name_for_dynamic<F>(mut self, find: F) -> Self
    where
        F: Fn(&serde_json::Value) -> Option<String> + Send + Sync + 'static,
    {
        self.conventions.find_collection_name_for_dynamic = Some(Hook(Arc::new(find)));
        self
    }

    /// Port of `TransformTypeCollectionNameToDocumentIdPrefix`: turns a collection name into
    /// the id prefix (default
    /// [`DocumentConventions::default_transform_collection_name_to_document_id_prefix`]).
    pub fn transform_type_collection_name_to_document_id_prefix<F>(mut self, transform: F) -> Self
    where
        F: Fn(&str) -> String + Send + Sync + 'static,
    {
        self.conventions
            .transform_type_collection_name_to_document_id_prefix = Some(Hook(Arc::new(transform)));
        self
    }

    /// Port of `FindIdentityPropertyNameFromCollectionName` (default `Id` for every
    /// collection).
    pub fn find_identity_property_name_from_collection_name<F>(mut self, find: F) -> Self
    where
        F: Fn(&str) -> String + Send + Sync + 'static,
    {
        self.conventions
            .find_identity_property_name_from_collection_name = Some(Hook(Arc::new(find)));
        self
    }

    /// Port of `AsyncDocumentIdGenerator`: generates ids for new documents, given the
    /// database and the entity. A store built with these conventions uses it in place of its
    /// HiLo generator. The closure returns a future that doesn't borrow its arguments; take
    /// what it needs from the entity first. `Ok(None)` means no id.
    pub fn async_document_id_generator<F, Fut>(mut self, generate: F) -> Self
    where
        F: Fn(&str, EntityRef<'_>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Option<String>>> + Send + 'static,
    {
        self.conventions.async_document_id_generator = Some(Hook(Arc::new(
            move |database: &str, entity: EntityRef<'_>| {
                Box::pin(generate(database, entity)) as BoxFuture<'static, _>
            },
        )));
        self
    }

    /// Port of `RegisterAsyncIdConvention<T>`: generates the ids of new `T` documents. A
    /// convention registered again for the same type replaces the earlier one. (C# also
    /// applies it to derived types; Rust types have none.)
    ///
    /// ```
    /// use ravendb_client::DocumentConventions;
    ///
    /// struct User { email: String }
    /// let conventions = DocumentConventions::builder()
    ///     .register_id_convention(|_database, user: &User| {
    ///         let id = format!("users/{}", user.email);
    ///         async move { Ok(id) }
    ///     })
    ///     .build()?;
    /// # Ok::<(), ravendb_client::Error>(())
    /// ```
    pub fn register_id_convention<T, F, Fut>(mut self, generate: F) -> Self
    where
        T: Any,
        F: Fn(&str, &T) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<String>> + Send + 'static,
    {
        let type_id = TypeId::of::<T>();
        let hook: Arc<DocumentIdGenerator> =
            Arc::new(move |database: &str, entity: EntityRef<'_>| {
                match entity.downcast_ref::<T>() {
                    Some(entity) => {
                        let future = generate(database, entity);
                        Box::pin(async move { future.await.map(Some) }) as BoxFuture<'static, _>
                    }
                    None => Box::pin(async {
                        Err(Error::invalid_argument(
                            "The entity doesn't have the type its id convention was registered for",
                        ))
                    }),
                }
            });
        self.conventions
            .id_conventions
            .retain(|(registered, _)| *registered != type_id);
        self.conventions.id_conventions.push((type_id, Hook(hook)));
        self
    }

    /// Writes `Raven-Clr-Type` with this .NET type name (such as
    /// `MyApp.Models.User, MyApp`) for `T` documents, in place of `Raven-Rust-Type`, so C#
    /// applications load them as that type (ADR-0004). See
    /// [`DocumentConventions::type_name_metadata`].
    pub fn clr_type_name<T: ?Sized + Any>(mut self, dotnet_type_name: impl Into<String>) -> Self {
        self.conventions
            .clr_type_names
            .insert(TypeId::of::<T>(), dotnet_type_name.into());
        self
    }

    /// Decides the `Raven-Rust-Type` metadata of a type (default [`EntityType::name`]);
    /// `None` writes no type name (C#'s `FindClrTypeName`, ADR-0004).
    pub fn find_rust_type_name<F>(mut self, find: F) -> Self
    where
        F: Fn(&EntityType) -> Option<String> + Send + Sync + 'static,
    {
        self.conventions.find_rust_type_name = Some(Hook(Arc::new(find)));
        self
    }

    /// Port of `LoadBalancerPerSessionContextSelector`: picks a session's load-balancing
    /// context from its database name, for
    /// [`LoadBalanceBehavior::UseSessionContext`](crate::http::LoadBalanceBehavior).
    pub fn load_balancer_per_session_context_selector<F>(mut self, select: F) -> Self
    where
        F: Fn(&str) -> String + Send + Sync + 'static,
    {
        self.conventions.load_balancer_per_session_context_selector = Some(Hook(Arc::new(select)));
        self
    }
}

/// Session conventions.
impl DocumentConventions {
    /// Port of `ShouldIgnoreEntityChanges`: whether `save_changes` skips the changes of this
    /// entity (with id `id`). `false` when no closure is set.
    pub fn should_ignore_entity_changes(&self, entity: EntityRef<'_>, id: &str) -> bool {
        self.inner
            .should_ignore_entity_changes
            .as_ref()
            .is_some_and(|Hook(should_ignore)| should_ignore(entity, id))
    }

    /// Whether a [`should_ignore_entity_changes`](DocumentConventionsBuilder::should_ignore_entity_changes)
    /// closure is set.
    pub fn has_should_ignore_entity_changes(&self) -> bool {
        self.inner.should_ignore_entity_changes.is_some()
    }

    /// Port of `GetClrType(id, document)`: the type name a stored document says it has. The
    /// [`find_clr_type`](DocumentConventionsBuilder::find_clr_type) closure decides; by default
    /// `@metadata.Raven-Rust-Type`, else `@metadata.Raven-Clr-Type` (C# reads only the latter).
    ///
    /// The session doesn't pick the Rust type from it (Rust has no `Type.GetType`, so C#'s
    /// `ResolveTypeFromClrTypeName` isn't ported); the caller always names the type to load.
    pub fn clr_type(&self, id: &str, document: &serde_json::Value) -> Option<String> {
        if let Some(Hook(find)) = &self.inner.find_clr_type {
            return find(id, document);
        }
        let metadata = document.get(metadata::KEY)?;
        metadata
            .get(metadata::RAVEN_RUST_TYPE)
            .or_else(|| metadata.get(metadata::RAVEN_CLR_TYPE))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    }
}

/// Session conventions.
impl DocumentConventionsBuilder {
    /// Port of `ShouldIgnoreEntityChanges`: return `true` to make `save_changes` skip the
    /// changes of an entity, given the entity and its id. (C# also passes the session; the
    /// closure runs while the session is busy saving, so it can't use it here.)
    ///
    /// ```
    /// use ravendb_client::DocumentConventions;
    ///
    /// struct AuditEntry;
    /// let conventions = DocumentConventions::builder()
    ///     .should_ignore_entity_changes(|entity, _id| entity.entity_type().is::<AuditEntry>())
    ///     .build()?;
    /// # Ok::<(), ravendb_client::Error>(())
    /// ```
    pub fn should_ignore_entity_changes<F>(mut self, should_ignore: F) -> Self
    where
        F: Fn(EntityRef<'_>, &str) -> bool + Send + Sync + 'static,
    {
        self.conventions.should_ignore_entity_changes = Some(Hook(Arc::new(should_ignore)));
        self
    }

    /// Port of `FindClrType`: reads the type name of a stored document (given its id and the
    /// document with its `@metadata`). See [`DocumentConventions::clr_type`].
    pub fn find_clr_type<F>(mut self, find: F) -> Self
    where
        F: Fn(&str, &serde_json::Value) -> Option<String> + Send + Sync + 'static,
    {
        self.conventions.find_clr_type = Some(Hook(Arc::new(find)));
        self
    }
}

impl DocumentConventionsBuilder {
    /// Validates the settings and builds the conventions.
    pub fn build(self) -> Result<DocumentConventions> {
        if let Some(message) = self.error {
            return Err(Error::invalid_operation(message));
        }
        if self.conventions.identity_parts_separator == '|' {
            return Err(Error::invalid_operation(
                "Cannot set identity parts separator to '|'.",
            ));
        }
        if self.conventions.bulk_insert_time_series_batch_size <= 0 {
            return Err(Error::invalid_operation(
                "TimeSeriesBatchSize must be positive",
            ));
        }
        Ok(DocumentConventions {
            inner: Arc::new(self.conventions),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_csharp() {
        let c = DocumentConventions::default();
        assert_eq!(c.max_number_of_requests_per_session(), 30);
        assert_eq!(c.identity_parts_separator(), '/');
        assert_eq!(c.read_balance_behavior(), ReadBalanceBehavior::None);
        assert!(c.use_http_compression());
        assert!(c.use_http_decompression());
        assert_eq!(
            c.http_compression_algorithm(),
            HttpCompressionAlgorithm::Zstd
        );
        assert_eq!(
            c.optimistic_concurrency_mode(),
            OptimisticConcurrencyMode::None
        );
        assert_eq!(c.session_patch_behavior(), SessionPatchBehavior::JsonPatch);
        assert_eq!(c.request_timeout(), None);
        assert_eq!(c.global_http_client_timeout(), Duration::from_secs(43_200));
        assert_eq!(c.first_broadcast_attempt_timeout(), Duration::from_secs(5));
        assert_eq!(
            c.second_broadcast_attempt_timeout(),
            Duration::from_secs(30)
        );
        assert_eq!(c.aggressive_cache().duration, Duration::from_secs(86_400));
        assert!(c.send_application_identifier());
        assert!(!c.disable_topology_updates());
        assert!(!c.save_enums_as_integers_for_patching());
        assert!(!c.disable_tcp_compression());
        assert_eq!(c.bulk_insert_time_series_batch_size(), 1024);
        assert_eq!(c.sharding_batch_behavior(), ShardedBatchBehavior::Default);
        assert_eq!(
            c.operation_status_fetch_mode(),
            OperationStatusFetchMode::ChangesApi
        );
        assert_eq!(
            c.find_identity_property_name_from_collection_name("Users"),
            "Id"
        );
        assert!(!c.has_async_document_id_generator());
        assert_eq!(c.load_balancer_per_session_context_selector("db"), None);
    }

    #[test]
    fn time_series_batch_size_must_be_positive() {
        assert!(matches!(
            DocumentConventions::builder().bulk_insert_time_series_batch_size(0).build(),
            Err(Error::InvalidOperation { message, .. }) if message == "TimeSeriesBatchSize must be positive"
        ));
    }

    #[test]
    #[allow(deprecated)]
    fn optimistic_concurrency_mode_and_its_obsolete_flag() {
        let c = DocumentConventions::builder()
            .optimistic_concurrency_mode(OptimisticConcurrencyMode::WritesAndReads)
            .session_patch_behavior(SessionPatchBehavior::JavaScript)
            .build()
            .unwrap();
        assert_eq!(
            c.optimistic_concurrency_mode(),
            OptimisticConcurrencyMode::WritesAndReads
        );
        assert!(c.use_optimistic_concurrency());
        assert_eq!(c.session_patch_behavior(), SessionPatchBehavior::JavaScript);

        // The obsolete flag maps to Writes and None.
        let c = DocumentConventions::builder()
            .use_optimistic_concurrency(true)
            .build()
            .unwrap();
        assert_eq!(
            c.optimistic_concurrency_mode(),
            OptimisticConcurrencyMode::Writes
        );
        assert!(c.use_optimistic_concurrency());
        let c = c
            .to_builder()
            .use_optimistic_concurrency(false)
            .build()
            .unwrap();
        assert_eq!(
            c.optimistic_concurrency_mode(),
            OptimisticConcurrencyMode::None
        );
        assert!(!c.use_optimistic_concurrency());

        // Mixing the two fails, even across to_builder (C# copies the flags with Clone).
        assert!(matches!(
            c.to_builder()
                .optimistic_concurrency_mode(OptimisticConcurrencyMode::Writes)
                .build(),
            Err(Error::InvalidOperation { message, .. }) if message == "OptimisticConcurrencyMode cannot be set when UseOptimisticConcurrency was set. Please use OptimisticConcurrencyMode instead of UseOptimisticConcurrency."
        ));
        assert!(matches!(
            DocumentConventions::builder()
                .optimistic_concurrency_mode(OptimisticConcurrencyMode::None)
                .use_optimistic_concurrency(true)
                .optimistic_concurrency_mode(OptimisticConcurrencyMode::Writes)
                .build(),
            Err(Error::InvalidOperation { message, .. }) if message == "UseOptimisticConcurrency cannot be set when OptimisticConcurrencyMode was set. Please use OptimisticConcurrencyMode instead of UseOptimisticConcurrency."
        ));
    }

    struct User {
        email: String,
    }
    struct Order;

    #[test]
    fn collection_names_use_the_closure_then_the_default() {
        let c = DocumentConventions::builder()
            .find_collection_name(|t| t.is::<Order>().then(|| "Purchases".to_owned()))
            .build()
            .unwrap();
        assert_eq!(
            c.collection_name(&EntityType::of::<Order>())
                .unwrap()
                .as_deref(),
            Some("Purchases")
        );
        assert_eq!(
            c.collection_name(&EntityType::of::<User>())
                .unwrap()
                .as_deref(),
            Some("Users")
        );
        let user = User {
            email: "a@b".into(),
        };
        assert_eq!(
            c.collection_name_for_entity(EntityRef::new(&user))
                .unwrap()
                .as_deref(),
            Some("Users")
        );
        assert_eq!(
            c.transform_type_collection_name_to_document_id_prefix("Users"),
            "users"
        );
    }

    #[test]
    fn dynamic_entities_use_their_closure() {
        let value = serde_json::json!({ "Type": "Dogs" });
        let plain = DocumentConventions::default();
        assert_eq!(
            plain
                .collection_name_for_entity(EntityRef::new(&value))
                .unwrap(),
            None
        );
        let c = DocumentConventions::builder()
            .find_collection_name_for_dynamic(|v| v["Type"].as_str().map(str::to_owned))
            .transform_type_collection_name_to_document_id_prefix(|name| name.to_uppercase())
            .find_identity_property_name_from_collection_name(|name| format!("{name}Id"))
            .build()
            .unwrap();
        assert_eq!(
            c.collection_name_for_entity(EntityRef::new(&value))
                .unwrap()
                .as_deref(),
            Some("Dogs")
        );
        assert_eq!(
            c.transform_type_collection_name_to_document_id_prefix("Dogs"),
            "DOGS"
        );
        assert_eq!(
            c.find_identity_property_name_from_collection_name("Dogs"),
            "DogsId"
        );
    }

    #[tokio::test]
    async fn id_conventions_win_over_the_generator() {
        let c = DocumentConventions::builder()
            .async_document_id_generator(|database, entity| {
                let id = format!("{database}/{}", entity.entity_type().short_name());
                async move { Ok(Some(id)) }
            })
            .register_id_convention(|_, user: &User| {
                let id = format!("first/{}", user.email);
                async move { Ok(id) }
            })
            .register_id_convention(|_, user: &User| {
                let id = format!("users/{}", user.email);
                async move { Ok(id) }
            })
            .build()
            .unwrap();
        let user = User {
            email: "a@b".into(),
        };
        assert_eq!(
            c.generate_document_id("db", EntityRef::new(&user))
                .await
                .unwrap()
                .as_deref(),
            Some("users/a@b")
        );
        assert_eq!(
            c.generate_document_id("db", EntityRef::new(&Order))
                .await
                .unwrap()
                .as_deref(),
            Some("db/Order")
        );
        assert!(c.has_async_document_id_generator());
        assert!(matches!(
            DocumentConventions::default()
                .generate_document_id("db", EntityRef::new(&Order))
                .await,
            Err(Error::InvalidOperation { .. })
        ));
    }

    #[test]
    fn type_name_metadata_follows_adr_0004() {
        let plain = DocumentConventions::default();
        let (key, name) = plain.type_name_metadata(&EntityType::of::<User>()).unwrap();
        assert_eq!(key, "Raven-Rust-Type");
        assert!(name.ends_with("::User"), "{name}");
        assert_eq!(
            plain.type_name_metadata(&EntityType::of::<serde_json::Value>()),
            None
        );
        let c = DocumentConventions::builder()
            .clr_type_name::<User>("App.User, App")
            .find_rust_type_name(|t| Some(t.short_name().to_owned()))
            .load_balancer_per_session_context_selector(|db| format!("ctx-{db}"))
            .build()
            .unwrap();
        assert_eq!(
            c.type_name_metadata(&EntityType::of::<User>()),
            Some(("Raven-Clr-Type", "App.User, App".to_owned()))
        );
        assert_eq!(
            c.type_name_metadata(&EntityType::of::<Order>()),
            Some(("Raven-Rust-Type", "Order".to_owned()))
        );
        assert_eq!(
            c.load_balancer_per_session_context_selector("db")
                .as_deref(),
            Some("ctx-db")
        );
        // Cloned builders keep the closures.
        let rebuilt = c.to_builder().build().unwrap();
        assert_eq!(
            rebuilt.type_name_metadata(&EntityType::of::<Order>()),
            Some(("Raven-Rust-Type", "Order".to_owned()))
        );
    }

    #[test]
    fn builder_sets_and_validates() {
        let c = DocumentConventions::builder()
            .disable_topology_updates(true)
            .operation_status_fetch_mode(OperationStatusFetchMode::Polling)
            .build()
            .unwrap();
        assert!(c.disable_topology_updates());
        assert_eq!(
            c.operation_status_fetch_mode(),
            OperationStatusFetchMode::Polling
        );
        assert!(c.to_builder().build().unwrap().disable_topology_updates());
        assert!(matches!(
            DocumentConventions::builder().identity_parts_separator('|').build(),
            Err(Error::InvalidOperation { message, .. }) if message == "Cannot set identity parts separator to '|'."
        ));
    }
}
