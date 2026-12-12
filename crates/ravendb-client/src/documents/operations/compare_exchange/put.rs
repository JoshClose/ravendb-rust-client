//! Port of `Raven.Client/Documents/Operations/CompareExchange/PutCompareExchangeValueOperation.cs`.

use super::value::{CompareExchangeResult, validate_metadata_for_put};
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::{RaftIdGenerator, escape_data_string};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::marker::PhantomData;

/// Creates or updates a compare exchange value: succeeds only if `index` is the entry's
/// current index (`0` creates a new entry). The result says whether it succeeded and holds
/// the entry's value and index after the operation.
///
/// ```no_run
/// # async fn example(store: &ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::compare_exchange::PutCompareExchangeValueOperation;
///
/// let result = store
///     .operations()
///     .send(PutCompareExchangeValueOperation::new("emails/john@example.com", "users/1".to_owned(), 0))
///     .await?;
/// assert!(result.successful);
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct PutCompareExchangeValueOperation<T> {
    key: String,
    value: T,
    index: i64,
    metadata: Option<Map<String, Value>>,
}

impl<T> PutCompareExchangeValueOperation<T> {
    /// Port of `PutCompareExchangeValueOperation(key, value, index)`. Pass `0` as `index` to
    /// create a new entry, or the entry's current index to update it.
    pub fn new(key: impl Into<String>, value: T, index: i64) -> Self {
        Self {
            key: key.into(),
            value,
            index,
            metadata: None,
        }
    }

    /// Port of the `metadata` parameter: metadata stored with the value, such as `@expires`
    /// (a date string) to have the server delete the entry at that time.
    pub fn metadata(mut self, metadata: Map<String, Value>) -> Self {
        self.metadata = Some(metadata);
        self
    }
}

impl<T: Serialize + DeserializeOwned + Send + Sync> Operation
    for PutCompareExchangeValueOperation<T>
{
    type Command = PutCompareExchangeValueCommand<T>;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<Self::Command> {
        PutCompareExchangeValueCommand::new(
            self.key.clone(),
            &self.value,
            self.index,
            self.metadata.as_ref(),
        )
    }
}

/// `PUT /databases/{db}/cmpxchg?key=…&index=…` with `{"Object":…,"@metadata":…}` (Raft).
/// The command of [`PutCompareExchangeValueOperation`].
#[derive(Debug)]
pub struct PutCompareExchangeValueCommand<T> {
    key: String,
    index: i64,
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<CompareExchangeResult<T>>,
    _value: PhantomData<fn() -> T>,
}

/// The JSON C# builds: the value under `Object`, then `@metadata` when there is metadata.
#[derive(Serialize)]
struct PutBody<'a, T: ?Sized> {
    #[serde(rename = "Object")]
    object: &'a T,
    #[serde(rename = "@metadata", skip_serializing_if = "Option::is_none")]
    metadata: Option<&'a Map<String, Value>>,
}

impl<T: DeserializeOwned> PutCompareExchangeValueCommand<T> {
    /// Port of the command's constructor: fails if `key` is empty, `index` is negative or the
    /// `@expires` metadata is not a string.
    pub fn new<V: Serialize + ?Sized>(
        key: impl Into<String>,
        value: &V,
        index: i64,
        metadata: Option<&Map<String, Value>>,
    ) -> Result<Self> {
        let key = key.into();
        if key.is_empty() {
            return Err(Error::invalid_argument(
                "The key argument must have value (Parameter 'key')",
            ));
        }
        if index < 0 {
            // C# throws InvalidDataException.
            return Err(Error::invalid_argument(
                "Index must be a non-negative number",
            ));
        }
        if let Some(metadata) = metadata {
            validate_metadata_for_put(&key, metadata)?;
        }
        let body = RequestBody::json(&PutBody {
            object: value,
            metadata,
        })?;
        Ok(Self {
            key,
            index,
            body,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
            _value: PhantomData,
        })
    }
}

impl<T: DeserializeOwned + Send> RavenCommand for PutCompareExchangeValueCommand<T> {
    type Result = CompareExchangeResult<T>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/cmpxchg?key={}&index={}",
            node.url,
            node.database,
            escape_data_string(&self.key),
            self.index
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(CompareExchangeResult::parse(response)?);
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        take_result(self.result, "PutCompareExchangeValueCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_like_csharp() {
        match PutCompareExchangeValueCommand::<String>::new("", "x", 0, None) {
            Err(Error::InvalidArgument { message }) => {
                assert_eq!(
                    message,
                    "The key argument must have value (Parameter 'key')"
                )
            }
            other => panic!("{other:?}"),
        }
        match PutCompareExchangeValueCommand::<String>::new("k", "x", -1, None) {
            Err(Error::InvalidArgument { message }) => {
                assert_eq!(message, "Index must be a non-negative number")
            }
            other => panic!("{other:?}"),
        }
        let mut metadata = Map::new();
        metadata.insert("@expires".into(), Value::Bool(true));
        assert!(
            PutCompareExchangeValueCommand::<String>::new("k", "x", 0, Some(&metadata)).is_err()
        );
    }
}
