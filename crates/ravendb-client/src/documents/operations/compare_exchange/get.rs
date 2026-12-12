//! Port of `Raven.Client/Documents/Operations/CompareExchange/GetCompareExchangeValueOperation.cs`.

use super::value::{CompareExchangeValue, get_value};
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;
use serde::de::DeserializeOwned;
use std::marker::PhantomData;

/// Reads a compare exchange value; `None` if the key doesn't exist.
///
/// ```no_run
/// # async fn example(store: &ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::compare_exchange::GetCompareExchangeValueOperation;
///
/// if let Some(entry) = store
///     .operations()
///     .send(GetCompareExchangeValueOperation::<String>::new("emails/john@example.com")?)
///     .await?
/// {
///     println!("{} = {:?} (index {})", entry.key, entry.value, entry.index);
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct GetCompareExchangeValueOperation<T> {
    key: String,
    node_tag: Option<String>,
    _value: PhantomData<fn() -> T>,
}

impl<T> GetCompareExchangeValueOperation<T> {
    /// Port of `GetCompareExchangeValueOperation(key)`: fails if `key` is empty.
    pub fn new(key: impl Into<String>) -> Result<Self> {
        let key = key.into();
        validate_key(&key)?;
        Ok(Self {
            key,
            node_tag: None,
            _value: PhantomData,
        })
    }

    /// Port of the internal `GetCompareExchangeValueOperation(key, nodeTag)`: reads from the
    /// given node only.
    pub fn node_tag(mut self, node_tag: impl Into<String>) -> Self {
        self.node_tag = Some(node_tag.into());
        self
    }
}

fn validate_key(key: &str) -> Result<()> {
    if key.is_empty() {
        return Err(Error::invalid_argument(
            "The key argument must have value (Parameter 'key')",
        ));
    }
    Ok(())
}

impl<T: DeserializeOwned + Send> Operation for GetCompareExchangeValueOperation<T> {
    type Command = GetCompareExchangeValueCommand<T>;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<Self::Command> {
        let mut command = GetCompareExchangeValueCommand::new(self.key.clone())?;
        command.selected_node_tag = self.node_tag.clone();
        Ok(command)
    }
}

/// `GET /databases/{db}/cmpxchg?key=…`: the command of
/// [`GetCompareExchangeValueOperation`].
#[derive(Debug)]
pub struct GetCompareExchangeValueCommand<T> {
    key: String,
    selected_node_tag: Option<String>,
    result: Option<Option<CompareExchangeValue<T>>>,
}

impl<T: DeserializeOwned> GetCompareExchangeValueCommand<T> {
    /// A command reading the value of `key`; fails if `key` is empty.
    pub fn new(key: impl Into<String>) -> Result<Self> {
        let key = key.into();
        validate_key(&key)?;
        Ok(Self {
            key,
            selected_node_tag: None,
            result: None,
        })
    }

    /// Port of `SelectedNodeTag`: reads from the given node only.
    pub fn with_selected_node_tag(mut self, node_tag: impl Into<String>) -> Self {
        self.selected_node_tag = Some(node_tag.into());
        self
    }
}

impl<T: DeserializeOwned + Send> RavenCommand for GetCompareExchangeValueCommand<T> {
    type Result = Option<CompareExchangeValue<T>>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/cmpxchg?key={}",
            node.url,
            node.database,
            escape_data_string(&self.key)
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(get_value(response)?);
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        take_result(self.result, "GetCompareExchangeValueCommand")
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.selected_node_tag.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_missing_key_as_none() {
        let mut command = GetCompareExchangeValueCommand::<String>::new("k").unwrap();
        command.set_response(None, false).unwrap();
        assert!(command.into_result().is_none());
        assert!(GetCompareExchangeValueOperation::<String>::new("").is_err());
    }
}
