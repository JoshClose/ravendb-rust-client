//! Port of `Raven.Client.Documents.Changes`: the Changes API, change notifications pushed by
//! the server over a WebSocket.
//!
//! [`DocumentStore::changes`](crate::DocumentStore::changes) returns the store's
//! [`DatabaseChanges`] for a database: one WebSocket, opened on first use, reconnected with a
//! back-off when it drops, closed with the store. Each `for_*` method returns a
//! [`ChangesSubscription`], a [`Stream`](futures_util::Stream) of changes (ADR-0008):
//!
//! ```no_run
//! use futures_util::StreamExt;
//!
//! # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
//! let changes = store.changes(None)?;
//! let mut users = changes.for_documents_in_collection("Users")?;
//! users.ensure_subscribed_now().await?;
//! while let Some(change) = users.next().await {
//!     let change = change?;
//!     println!("{} {:?}", change.change_type, change.id);
//! }
//! # Ok(()) }
//! ```
//!
//! | C# | Rust |
//! |---|---|
//! | `IDatabaseChanges`, `DatabaseChanges`, `AbstractDatabaseChanges` | [`DatabaseChanges`] |
//! | `ISingleNodeDatabaseChanges` (`IOperationChanges`) | [`SingleNodeDatabaseChanges`] |
//! | `IDocumentChanges`, `IIndexChanges`, `ICounterChanges`, `ITimeSeriesChanges`, `IConnectableChanges` | methods of [`DatabaseChanges`] |
//! | `IChangesObservable<T>`, `ChangesObservable<T>` | [`ChangesSubscription<T>`] |
//! | `DatabaseConnectionState`, `AbstractDatabaseConnectionState`, `IChangesConnectionState` | crate-private (`connection_state`) |
//! | `DocumentChange`, `IndexChange`, `CounterChange`, `TimeSeriesChange`, `TopologyChange` and their `…ChangeTypes` | same names |
//! | `OperationStatusChange` (`Documents.Operations`) | [`OperationStatusChange`] |
//! | `AggressiveCacheDatabaseChanges`, `EvictItemsFromCacheBasedOnChanges` | crate-private (`evict_items`) |
//!
//! Differences from C#:
//!
//! - Observables are streams, not `IObserver` callbacks. A subscription is subscribed when it
//!   is created and unsubscribed when it is dropped: the server is sent `watch-…` once per
//!   key and `unwatch-…` when the last subscription for the key goes, as C#'s reference
//!   counting does.
//! - A stream yields `Err` items for errors the connection reports (C#'s `OnError`), and keeps
//!   going: the connection reconnects. It ends when the changes are closed.
//! - Server error notifications are mapped to [`Error`] variants by their .NET
//!   type name, as the exception dispatcher maps HTTP errors (C# raises a plain `Exception`).

mod change_notification;
mod connection;
mod connection_state;
mod database_changes;
mod evict_items;
mod observable;

pub use crate::documents::operations::OperationStatusChange;
pub use change_notification::{
    CounterChange, CounterChangeTypes, DocumentChange, DocumentChangeTypes, IndexChange,
    IndexChangeTypes, TimeSeriesChange, TimeSeriesChangeTypes, TopologyChange,
    TrafficWatchChangeType, TrafficWatchType,
};
pub use database_changes::{DatabaseChanges, SingleNodeDatabaseChanges};
pub use observable::{ChangesSubscription, DatabaseChange};

pub(crate) use database_changes::DatabaseChangesOptions;
pub(crate) use evict_items::EvictItemsFromCacheBasedOnChanges;

use crate::exceptions::dispatcher::RAVEN_TYPES;
use crate::exceptions::{Error, Result};
use std::fmt;
use std::sync::Arc;

/// How the store hands its Changes API to the operation handles of a request executor: given
/// a node tag, the store's [`SingleNodeDatabaseChanges`] for the executor's database (C#'s
/// `Func<ISingleNodeDatabaseChanges>` argument of `Operation`).
#[derive(Clone)]
pub(crate) struct ChangesFactory(Arc<CreateChanges>);

type CreateChanges = dyn Fn(&str) -> Result<SingleNodeDatabaseChanges> + Send + Sync;

impl ChangesFactory {
    pub(crate) fn new(
        factory: impl Fn(&str) -> Result<SingleNodeDatabaseChanges> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(factory))
    }

    /// The changes of `node_tag`.
    pub(crate) fn changes(&self, node_tag: &str) -> Result<SingleNodeDatabaseChanges> {
        (self.0)(node_tag)
    }
}

impl fmt::Debug for ChangesFactory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChangesFactory")
    }
}

/// A copy of an error for one more receiver: one connection error is delivered to every
/// subscription, a subscription worker's failure is both its status and its run's result,
/// and [`Error`] can't be cloned (it may hold a boxed source).
///
/// Every variant the Changes API and the subscription workers produce is copied exactly;
/// errors the dispatcher creates from a message are re-created with their message; sources
/// become their text.
pub(crate) fn replicate(error: &Error) -> Error {
    match error {
        Error::InvalidArgument { message } => Error::InvalidArgument {
            message: message.clone(),
        },
        Error::InvalidOperation { message } => Error::InvalidOperation {
            message: message.clone(),
        },
        Error::OperationCanceled { message } => Error::OperationCanceled {
            message: message.clone(),
        },
        Error::NotSupported { message } => Error::NotSupported {
            message: message.clone(),
        },
        Error::Timeout { message } => Error::Timeout {
            message: message.clone(),
        },
        Error::ChangeProcessing { message } => Error::ChangeProcessing {
            message: message.clone(),
        },
        Error::Server {
            type_name,
            message,
            status,
        } => Error::Server {
            type_name: type_name.clone(),
            message: message.clone(),
            status: *status,
        },
        Error::Transport {
            url,
            message,
            source,
        } => Error::Transport {
            url: url.clone(),
            message: message.clone(),
            source: Box::new(std::io::Error::other(source.to_string())),
        },
        Error::InvalidData { message, source } => Error::InvalidData {
            message: message.clone(),
            source: source.as_ref().map(|s| -> crate::exceptions::BoxError {
                Box::new(std::io::Error::other(s.to_string()))
            }),
        },
        Error::Serialization { message, source } => Error::Serialization {
            message: message.clone(),
            source: source.as_ref().map(|s| -> crate::exceptions::BoxError {
                Box::new(std::io::Error::other(s.to_string()))
            }),
        },
        Error::UnsuccessfulRequest { message, source } => Error::UnsuccessfulRequest {
            message: message.clone(),
            source: source.as_ref().map(|s| Box::new(replicate(s))),
        },
        Error::AllTopologyNodesDown {
            message,
            failed_topology,
            inner,
        } => Error::AllTopologyNodesDown {
            message: message.clone(),
            failed_topology: failed_topology.clone(),
            inner: inner.iter().map(replicate).collect(),
        },
        Error::Aggregate { message, inner } => Error::Aggregate {
            message: message.clone(),
            inner: inner.iter().map(replicate).collect(),
        },
        Error::SubscriberError { message, source } => Error::SubscriberError {
            message: message.clone(),
            source: source.as_ref().map(|s| -> crate::exceptions::BoxError {
                Box::new(std::io::Error::other(s.to_string()))
            }),
        },
        Error::SubscriptionClosed {
            message,
            can_reconnect,
            no_docs_left,
        } => Error::SubscriptionClosed {
            message: message.clone(),
            can_reconnect: *can_reconnect,
            no_docs_left: *no_docs_left,
        },
        Error::SubscriptionDoesNotBelongToNode {
            message,
            appropriate_node,
            reasons,
        } => Error::SubscriptionDoesNotBelongToNode {
            message: message.clone(),
            appropriate_node: appropriate_node.clone(),
            reasons: reasons.clone(),
        },
        other => {
            // The dispatcher's errors are created from a message, which is what they display.
            let discriminant = std::mem::discriminant(other);
            RAVEN_TYPES
                .iter()
                .find(|(_, create)| std::mem::discriminant(&create(String::new())) == discriminant)
                .map(|(_, create)| create(other.to_string()))
                .unwrap_or_else(|| Error::InvalidOperation {
                    message: other.to_string(),
                })
        }
    }
}

/// C#'s `string.Equals(a, b, StringComparison.OrdinalIgnoreCase)`.
pub(crate) fn eq_ignore_case(a: &str, b: &str) -> bool {
    a.chars()
        .flat_map(char::to_uppercase)
        .eq(b.chars().flat_map(char::to_uppercase))
}

/// C#'s `a.StartsWith(prefix, StringComparison.OrdinalIgnoreCase)`.
pub(crate) fn starts_with_ignore_case(value: &str, prefix: &str) -> bool {
    let mut value = value.chars().flat_map(char::to_uppercase);
    prefix
        .chars()
        .flat_map(char::to_uppercase)
        .all(|expected| value.next() == Some(expected))
}

/// C#'s `string.IsNullOrWhiteSpace` check with `ArgumentException`'s message.
pub(crate) fn require_value(value: &str, parameter: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(Error::InvalidArgument {
            message: format!("Value cannot be null or whitespace. (Parameter '{parameter}')"),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_replicated_with_their_variant() {
        let error = Error::DatabaseDoesNotExist {
            message: "Database 'x' does not exist.".to_owned(),
        };
        let copy = replicate(&error);
        assert!(
            matches!(&copy, Error::DatabaseDoesNotExist { message } if message == "Database 'x' does not exist.")
        );

        let copy = replicate(&Error::ChangeProcessing {
            message: "bad".to_owned(),
        });
        assert!(matches!(copy, Error::ChangeProcessing { .. }));

        let transport = Error::Transport {
            url: "http://a".to_owned(),
            message: "refused".to_owned(),
            source: Box::new(std::io::Error::other("refused")),
        };
        let copy = replicate(&transport);
        assert!(
            matches!(&copy, Error::Transport { url, message, .. } if url == "http://a" && message == "refused")
        );

        let nested = Error::UnsuccessfulRequest {
            message: "node A".to_owned(),
            source: Some(Box::new(Error::Timeout {
                message: "slow".to_owned(),
            })),
        };
        assert!(matches!(
            replicate(&nested),
            Error::UnsuccessfulRequest { source: Some(inner), .. } if matches!(*inner, Error::Timeout { .. })
        ));
    }

    #[test]
    fn subscription_errors_are_replicated_with_their_fields() {
        let closed = Error::SubscriptionClosed {
            message: "closed".to_owned(),
            can_reconnect: true,
            no_docs_left: true,
        };
        assert!(matches!(
            replicate(&closed),
            Error::SubscriptionClosed { message, can_reconnect: true, no_docs_left: true } if message == "closed"
        ));
        let missing = Error::SubscriptionDoesNotExist {
            message: "gone".to_owned(),
        };
        assert!(
            matches!(replicate(&missing), Error::SubscriptionDoesNotExist { message } if message == "gone")
        );
        let subscriber = Error::SubscriberError {
            message: "Subscriber threw".to_owned(),
            source: Some("boom".into()),
        };
        assert!(matches!(
            replicate(&subscriber),
            Error::SubscriberError { source: Some(source), .. } if source.to_string() == "boom"
        ));
        let aggregate = Error::Aggregate {
            message: "One or more errors occurred.".to_owned(),
            inner: vec![missing, closed],
        };
        assert!(matches!(
            replicate(&aggregate),
            Error::Aggregate { inner, .. } if inner.len() == 2
                && matches!(inner[1], Error::SubscriptionClosed { can_reconnect: true, .. })
        ));
    }

    #[test]
    fn case_insensitive_comparisons_match_ordinal_ignore_case() {
        assert!(eq_ignore_case("Users/1", "users/1"));
        assert!(!eq_ignore_case("users/1", "users/10"));
        assert!(starts_with_ignore_case("Users/1", "users/"));
        assert!(!starts_with_ignore_case("use", "users/"));
        assert!(starts_with_ignore_case("anything", ""));
    }

    #[test]
    fn whitespace_values_are_rejected() {
        assert!(require_value("users/1", "docId").is_ok());
        let error = require_value("  ", "docId").unwrap_err();
        assert_eq!(
            error.to_string(),
            "Value cannot be null or whitespace. (Parameter 'docId')"
        );
    }
}
