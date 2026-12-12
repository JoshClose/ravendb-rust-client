//! Port of `Raven.Client/Documents/Operations/CompareExchange/DeleteCompareExchangeValueOperation.cs`.

use super::value::CompareExchangeResult;
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, ServerNode};
use crate::util::{RaftIdGenerator, escape_data_string};
use serde::de::DeserializeOwned;
use std::marker::PhantomData;

/// Deletes a compare exchange value: succeeds only if `index` is the entry's current index.
/// When it doesn't, the result holds the entry's current value and index.
#[derive(Debug, Clone)]
pub struct DeleteCompareExchangeValueOperation<T> {
    key: String,
    index: i64,
    _value: PhantomData<fn() -> T>,
}

impl<T> DeleteCompareExchangeValueOperation<T> {
    /// Port of `DeleteCompareExchangeValueOperation(key, index)`.
    pub fn new(key: impl Into<String>, index: i64) -> Self {
        Self {
            key: key.into(),
            index,
            _value: PhantomData,
        }
    }
}

impl<T: DeserializeOwned + Send> Operation for DeleteCompareExchangeValueOperation<T> {
    type Command = DeleteCompareExchangeValueCommand<T>;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<Self::Command> {
        DeleteCompareExchangeValueCommand::new(self.key.clone(), self.index)
    }
}

/// `DELETE /databases/{db}/cmpxchg?key=…&index=…` (Raft): the command of
/// [`DeleteCompareExchangeValueOperation`].
#[derive(Debug)]
pub struct DeleteCompareExchangeValueCommand<T> {
    key: String,
    index: i64,
    raft_unique_request_id: String,
    result: Option<CompareExchangeResult<T>>,
}

impl<T: DeserializeOwned> DeleteCompareExchangeValueCommand<T> {
    /// Port of the command's constructor: fails if `key` is empty.
    pub fn new(key: impl Into<String>, index: i64) -> Result<Self> {
        let key = key.into();
        if key.is_empty() {
            return Err(Error::invalid_argument(
                "The key argument must have value (Parameter 'key')",
            ));
        }
        Ok(Self {
            key,
            index,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

impl<T: DeserializeOwned + Send> RavenCommand for DeleteCompareExchangeValueCommand<T> {
    type Result = CompareExchangeResult<T>;

    // C# marks the delete as a read request too.
    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/databases/{}/cmpxchg?key={}&index={}",
            node.url,
            node.database,
            escape_data_string(&self.key),
            self.index
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(CompareExchangeResult::parse(response)?);
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        take_result(self.result, "DeleteCompareExchangeValueCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
