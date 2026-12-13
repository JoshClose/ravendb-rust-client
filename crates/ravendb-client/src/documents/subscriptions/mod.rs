//! Port of `Raven.Client.Documents.Subscriptions`: data subscriptions, batches of documents
//! the server pushes to a worker over TCP until the worker acknowledges them (ADR-0011).
//!
//! [`DocumentSubscriptions`] (from [`DocumentStore::subscriptions`](crate::DocumentStore::subscriptions))
//! creates and manages subscriptions and opens [`SubscriptionWorker`]s on them; a worker's
//! batch processor gets a [`SubscriptionBatch`] per batch.
//!
//! | C# | Rust |
//! |---|---|
//! | `DocumentSubscriptions` | [`DocumentSubscriptions`] |
//! | `SubscriptionCreationOptions`, `SubscriptionCreationOptions<T>` | [`SubscriptionCreationOptions`] (RQL instead of LINQ) |
//! | `SubscriptionUpdateOptions` | [`SubscriptionUpdateOptions`] |
//! | `Revision<T>` | [`Revision`] |
//! | `ISubscriptionIncludeBuilder` | [`SubscriptionIncludeBuilder`] |
//! | `SubscriptionState`, `SubscriptionShardingState` | [`SubscriptionState`], [`SubscriptionShardingState`] |
//! | `CreateSubscriptionResult`, `UpdateSubscriptionResult`, `GetSubscriptionsResult` | [`CreateSubscriptionResult`], [`UpdateSubscriptionResult`], [`GetSubscriptionsResult`] |
//! | `SubscriptionOpeningStrategy`, `SubscriptionMode` | [`SubscriptionOpeningStrategy`], [`SubscriptionMode`] |
//! | `SubscriptionWorkerOptions` | [`SubscriptionWorkerOptions`] |
//! | `SubscriptionWorker<T>`, `AbstractSubscriptionWorker` | [`SubscriptionWorker`], with [`SubscriptionRun`] for `Run`'s task |
//! | `SubscriptionWorkerState`, `SubscriptionWorkerStatus` (7.2) | [`SubscriptionWorkerState`], [`SubscriptionWorkerStatus`] |
//! | `PredicateSubscriptionCreationOptions` (7.2) | not ported: it's for LINQ predicates; see [`SubscriptionCreationOptions`] |
//! | `SubscriptionBatch<T>`, `SubscriptionBatchBase<T>.Item` | [`SubscriptionBatch`], [`SubscriptionBatchItem`] |
//! | `SubscriptionConnectionClientMessage`, `SubscriptionConnectionServerMessage` | internal |
//! | `SubscriptionTryout` (internal) | [`SubscriptionTryout`], the DTO only: no client sends it |
//! | `SubscriptionBatchBase.Initialize` for tests | not ported |

mod batch;
mod connection;
mod criteria;
mod document_subscriptions;
mod include_builder;
mod messages;
mod opening_strategy;
mod state;
mod worker;
mod worker_options;
mod worker_status;

pub use batch::{CounterIncludes, SubscriptionBatch, SubscriptionBatchItem};
pub use criteria::{
    Revision, SubscriptionCreationOptions, SubscriptionTryout, SubscriptionUpdateOptions,
};
pub use document_subscriptions::DocumentSubscriptions;
pub(crate) use document_subscriptions::SubscriptionRegistry;
pub use include_builder::{SubscriptionIncludeBuilder, TimeSeriesRangeType};
pub use opening_strategy::{SubscriptionMode, SubscriptionOpeningStrategy};
pub use state::{
    CreateSubscriptionResult, GetSubscriptionsResult, SubscriptionShardingState, SubscriptionState,
    UpdateSubscriptionResult,
};
pub use worker::{SubscriptionRun, SubscriptionWorker};
pub use worker_options::SubscriptionWorkerOptions;
pub use worker_status::{SubscriptionWorkerState, SubscriptionWorkerStatus};
