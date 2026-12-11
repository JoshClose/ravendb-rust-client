//! Port of `Raven.Client/Documents/Conventions/DocumentConventions.cs`.
//!
//! Phase 1 has the transport and session-limit conventions. Collection names, id generation
//! (`find_collection_name`, `transform_type_collection_name_to_document_id_prefix`, …) and
//! the client-configuration overlay (`UpdateFrom`) are added by the conventions work
//! (agent b) and the request-executor work (agent a).

use crate::exceptions::{Error, Result};
use crate::http::{
    AggressiveCacheMode, AggressiveCacheOptions, HttpCompressionAlgorithm, LoadBalanceBehavior,
    ReadBalanceBehavior,
};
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
    use_optimistic_concurrency: bool,
    preserve_document_properties_not_found_on_model: bool,
    add_id_field_to_dynamic_objects: bool,
    save_enums_as_integers: bool,
    disable_atomic_document_writes_in_cluster_wide_transaction: Option<bool>,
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
            http_compression_algorithm: HttpCompressionAlgorithm::Gzip,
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
            use_optimistic_concurrency: false,
            preserve_document_properties_not_found_on_model: true,
            add_id_field_to_dynamic_objects: true,
            save_enums_as_integers: false,
            disable_atomic_document_writes_in_cluster_wide_transaction: None,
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
    /// Port of `HttpCompressionAlgorithm` (default gzip).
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
    /// Port of `UseOptimisticConcurrency` (default false).
    use_optimistic_concurrency: bool;
    /// Port of `PreserveDocumentPropertiesNotFoundOnModel` (default true).
    preserve_document_properties_not_found_on_model: bool;
    /// Port of `AddIdFieldToDynamicObjects` (default true).
    add_id_field_to_dynamic_objects: bool;
    /// Port of `SaveEnumsAsIntegers` (default false).
    save_enums_as_integers: bool;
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

impl DocumentConventions {
    /// A builder starting from the defaults.
    pub fn builder() -> DocumentConventionsBuilder {
        DocumentConventionsBuilder::default()
    }

    /// A builder starting from these conventions.
    pub fn to_builder(&self) -> DocumentConventionsBuilder {
        DocumentConventionsBuilder {
            conventions: (*self.inner).clone(),
        }
    }
}

impl DocumentConventionsBuilder {
    /// Validates the settings and builds the conventions.
    pub fn build(self) -> Result<DocumentConventions> {
        if self.conventions.identity_parts_separator == '|' {
            return Err(Error::invalid_operation(
                "Cannot set identity parts separator to '|'.",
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
            HttpCompressionAlgorithm::Gzip
        );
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
    }

    #[test]
    fn builder_sets_and_validates() {
        let c = DocumentConventions::builder()
            .disable_topology_updates(true)
            .build()
            .unwrap();
        assert!(c.disable_topology_updates());
        assert!(c.to_builder().build().unwrap().disable_topology_updates());
        assert!(matches!(
            DocumentConventions::builder().identity_parts_separator('|').build(),
            Err(Error::InvalidOperation { message, .. }) if message == "Cannot set identity parts separator to '|'."
        ));
    }
}
