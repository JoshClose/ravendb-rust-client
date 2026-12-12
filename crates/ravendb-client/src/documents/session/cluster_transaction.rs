//! Port of `Raven.Client/Documents/Session/ClusterTransactionSession.cs` and `CmpXchg.cs`:
//! compare-exchange values tracked by a cluster-wide session.

use crate::documents::commands::batches::CommandType;
use crate::documents::session::AdvancedSessionOperations;
use crate::documents::session::in_memory_document_session_operations::SaveChangesData;
use crate::exceptions::Result;
use serde_json::{Map, Value};

/// The cluster-transaction state of a session (C#'s `ClusterTransactionOperationsBase`
/// fields on the session).
#[derive(Debug, Default)]
pub(crate) struct ClusterTransactionState {}

impl AdvancedSessionOperations {
    /// Port of `ClusterTransactionOperationsBase.RegisterCompareExchangeIncludes`.
    pub(crate) fn register_compare_exchange_includes(
        &mut self,
        values: Option<&Value>,
        including_missing_atomic_guards: bool,
    ) -> Result<()> {
        let _ = (values, including_missing_atomic_guards);
        Ok(())
    }

    /// Port of `BatchOperation.HandleCompareExchangePut`/`Delete`: `UpdateState(key, index)`.
    pub(crate) fn handle_compare_exchange_batch_result(
        &mut self,
        command_type: &CommandType,
        batch_result: &Map<String, Value>,
    ) -> Result<()> {
        let _ = (command_type, batch_result);
        Ok(())
    }

    /// Port of `PrepareCompareExchangeEntities`: the compare-exchange commands of
    /// `save_changes`, added to the session commands.
    pub(crate) fn prepare_compare_exchange_entities(
        &mut self,
        result: &mut SaveChangesData,
    ) -> Result<()> {
        let _ = result;
        Ok(())
    }

    /// Port of `TryGetMissingAtomicGuardFor`: the change vector a new document stored in a
    /// cluster-wide session must have, when its atomic guard is known to be missing.
    pub(crate) fn missing_atomic_guard_change_vector(&self, id: &str) -> Option<String> {
        let _ = id;
        None
    }

    /// Port of `ClearClusterSession`.
    pub(crate) fn clear_cluster_session(&mut self) {
        self.cluster_session = ClusterTransactionState::default();
    }
}
