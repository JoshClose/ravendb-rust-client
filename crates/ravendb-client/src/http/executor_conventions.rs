//! The request executor's own conventions: C#'s executor works on a clone of the store's
//! conventions (`conventions.Clone()`) and applies the server's client configuration to it
//! (`DocumentConventions.UpdateFrom`).
//!
//! [`DocumentConventions`] is immutable, so applying a configuration builds new conventions.
//! [`RequestExecutor::conventions`](crate::http::RequestExecutor::conventions) still hands
//! out a plain reference: every version is kept in an append-only chain owned by the
//! executor, and readers follow it to the newest. Versions are added only when the server's
//! configuration changes a value, which is rare.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::configuration::ClientConfiguration;
use std::fmt;
use std::sync::OnceLock;

struct Version {
    conventions: DocumentConventions,
    next: OnceLock<Box<Version>>,
}

/// The conventions an executor started with and the versions the server's client
/// configuration produced since.
pub(crate) struct ExecutorConventions {
    original: Version,
}

impl fmt::Debug for ExecutorConventions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExecutorConventions")
            .field("current", self.current())
            .finish_non_exhaustive()
    }
}

impl ExecutorConventions {
    pub(crate) fn new(conventions: DocumentConventions) -> Self {
        Self {
            original: Version {
                conventions,
                next: OnceLock::new(),
            },
        }
    }

    /// The conventions the executor was created with.
    pub(crate) fn original(&self) -> &DocumentConventions {
        &self.original.conventions
    }

    fn tail(&self) -> &Version {
        let mut version = &self.original;
        while let Some(next) = version.next.get() {
            version = next;
        }
        version
    }

    /// The conventions in effect.
    pub(crate) fn current(&self) -> &DocumentConventions {
        &self.tail().conventions
    }

    fn push(&self, conventions: DocumentConventions) {
        let mut version = Box::new(Version {
            conventions,
            next: OnceLock::new(),
        });
        loop {
            match self.tail().next.set(version) {
                Ok(()) => return,
                // Another update won the race; append after it.
                Err(rejected) => version = rejected,
            }
        }
    }

    /// Port of `DocumentConventions.UpdateFrom`: the configured values replace the original
    /// ones; values the configuration leaves unset, and every value once the configuration
    /// is disabled, come from the original conventions. `None` changes nothing. Returns
    /// whether the conventions in effect changed.
    pub(crate) fn update_from(&self, configuration: Option<&ClientConfiguration>) -> bool {
        let Some(configuration) = configuration else {
            return false;
        };
        let original = self.original();
        let updated = if configuration.disabled {
            original.clone()
        } else {
            let mut builder = original.to_builder();
            if let Some(value) = configuration.max_number_of_requests_per_session {
                builder = builder.max_number_of_requests_per_session(value);
            }
            if let Some(value) = &configuration.read_balance_behavior {
                builder = builder.read_balance_behavior(value.clone());
            }
            if let Some(value) = &configuration.load_balance_behavior {
                builder = builder.load_balance_behavior(value.clone());
            }
            if let Some(value) = configuration.load_balancer_context_seed {
                builder = builder.load_balancer_context_seed(value);
            }
            if let Some(value) = configuration.identity_parts_separator() {
                builder = builder.identity_parts_separator(value);
            }
            match builder.build() {
                Ok(conventions) => conventions,
                Err(e) => {
                    tracing::info!(error = %e, "ignoring an invalid client configuration");
                    return false;
                }
            }
        };
        if same_configurable_values(self.current(), &updated) {
            return false;
        }
        self.push(updated);
        true
    }
}

/// Whether the values a client configuration can change are equal.
fn same_configurable_values(a: &DocumentConventions, b: &DocumentConventions) -> bool {
    a.max_number_of_requests_per_session() == b.max_number_of_requests_per_session()
        && a.read_balance_behavior() == b.read_balance_behavior()
        && a.load_balance_behavior() == b.load_balance_behavior()
        && a.load_balancer_context_seed() == b.load_balancer_context_seed()
        && a.identity_parts_separator() == b.identity_parts_separator()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{LoadBalanceBehavior, ReadBalanceBehavior};

    fn configuration(max: Option<i32>) -> ClientConfiguration {
        let mut configuration = ClientConfiguration::default();
        configuration.max_number_of_requests_per_session = max;
        configuration.read_balance_behavior = Some(ReadBalanceBehavior::RoundRobin);
        configuration
    }

    #[test]
    fn applies_and_reverts_client_configurations_like_update_from() {
        let original = DocumentConventions::builder()
            .max_number_of_requests_per_session(99)
            .load_balancer_context_seed(4)
            .build()
            .unwrap();
        let conventions = ExecutorConventions::new(original);
        assert!(!conventions.update_from(None));

        assert!(conventions.update_from(Some(&configuration(Some(100)))));
        let current = conventions.current();
        assert_eq!(current.max_number_of_requests_per_session(), 100);
        assert_eq!(
            current.read_balance_behavior(),
            ReadBalanceBehavior::RoundRobin
        );
        // Unset values keep the original ones.
        assert_eq!(current.load_balancer_context_seed(), 4);
        assert_eq!(current.load_balance_behavior(), LoadBalanceBehavior::None);
        // The same configuration again changes nothing.
        assert!(!conventions.update_from(Some(&configuration(Some(100)))));

        // Unset values come from the original conventions, not the previous configuration.
        assert!(conventions.update_from(Some(&configuration(None))));
        assert_eq!(
            conventions.current().max_number_of_requests_per_session(),
            99
        );

        assert!(conventions.update_from(Some(&configuration(Some(101)))));
        let mut disabled = configuration(Some(5));
        disabled.disabled = true;
        assert!(conventions.update_from(Some(&disabled)));
        assert_eq!(
            conventions.current().max_number_of_requests_per_session(),
            99
        );
        assert_eq!(
            conventions.current().read_balance_behavior(),
            ReadBalanceBehavior::None
        );
        assert_eq!(
            conventions.original().max_number_of_requests_per_session(),
            99
        );

        let mut separator = ClientConfiguration::default();
        separator.set_identity_parts_separator(Some('-')).unwrap();
        assert!(conventions.update_from(Some(&separator)));
        assert_eq!(conventions.current().identity_parts_separator(), '-');
    }

    #[test]
    fn concurrent_updates_all_land() {
        let conventions = ExecutorConventions::new(DocumentConventions::default());
        std::thread::scope(|scope| {
            for i in 0..8 {
                let conventions = &conventions;
                scope.spawn(move || {
                    conventions.update_from(Some(&configuration(Some(200 + i))));
                });
            }
        });
        let value = conventions.current().max_number_of_requests_per_session();
        assert!((200..208).contains(&value), "{value}");
    }
}
