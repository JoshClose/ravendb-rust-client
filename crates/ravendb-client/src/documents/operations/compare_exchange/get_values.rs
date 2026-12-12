//! Port of `Raven.Client/Documents/Operations/CompareExchange/GetCompareExchangeValuesOperation.cs`.

use super::value::{CompareExchangeValue, get_values};
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::marker::PhantomData;

/// Which values a [`GetCompareExchangeValuesCommand`] reads.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Query {
    Keys(Vec<String>),
    StartsWith {
        prefix: String,
        start: Option<i32>,
        page_size: Option<i32>,
    },
}

/// Reads several compare exchange values in one request: by key, or by key prefix with
/// paging. The result maps each key the server returned to its value.
///
/// When reading by key, a key that doesn't exist comes back with index `-1` and no value.
/// C# keys the result dictionary case-insensitively; the keys here are the ones the server
/// sent.
///
/// ```no_run
/// # async fn example(store: &ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::compare_exchange::GetCompareExchangeValuesOperation;
///
/// let by_key = store
///     .operations()
///     .send(GetCompareExchangeValuesOperation::<String>::new(["users/1", "users/2"])?)
///     .await?;
/// let by_prefix = store
///     .operations()
///     .send(GetCompareExchangeValuesOperation::<String>::starts_with("users/").page_size(50))
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct GetCompareExchangeValuesOperation<T> {
    query: Query,
    _value: PhantomData<fn() -> T>,
}

impl<T> GetCompareExchangeValuesOperation<T> {
    /// Port of `GetCompareExchangeValuesOperation(keys)`: fails if there are no keys.
    pub fn new<I, S>(keys: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Ok(Self {
            query: keys_query(keys)?,
            _value: PhantomData,
        })
    }

    /// Port of `GetCompareExchangeValuesOperation(startWith, start, pageSize)`: the values
    /// whose key starts with `prefix` (all values for an empty prefix). Set
    /// [`start`](Self::start) and [`page_size`](Self::page_size) to page through them.
    pub fn starts_with(prefix: impl Into<String>) -> Self {
        Self {
            query: Query::StartsWith {
                prefix: prefix.into(),
                start: None,
                page_size: None,
            },
            _value: PhantomData,
        }
    }

    /// Port of `start`: how many values to skip. Ignored when reading by key.
    pub fn start(mut self, value: i32) -> Self {
        if let Query::StartsWith { start, .. } = &mut self.query {
            *start = Some(value);
        }
        self
    }

    /// Port of `pageSize`: how many values to return at most. Ignored when reading by key.
    pub fn page_size(mut self, value: i32) -> Self {
        if let Query::StartsWith { page_size, .. } = &mut self.query {
            *page_size = Some(value);
        }
        self
    }
}

fn keys_query<I, S>(keys: I) -> Result<Query>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let keys: Vec<String> = keys.into_iter().map(Into::into).collect();
    if keys.is_empty() {
        return Err(Error::invalid_argument(
            "Value cannot be null. (Parameter 'keys')",
        ));
    }
    Ok(Query::Keys(keys))
}

impl<T: DeserializeOwned + Send> Operation for GetCompareExchangeValuesOperation<T> {
    type Command = GetCompareExchangeValuesCommand<T>;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<Self::Command> {
        Ok(GetCompareExchangeValuesCommand {
            query: self.query.clone(),
            result: None,
        })
    }
}

/// `GET /databases/{db}/cmpxchg?&key=…&key=…` or `?&startsWith=…&start=…&pageSize=…`: the
/// command of [`GetCompareExchangeValuesOperation`].
#[derive(Debug)]
pub struct GetCompareExchangeValuesCommand<T> {
    query: Query,
    result: Option<HashMap<String, CompareExchangeValue<T>>>,
}

impl<T: DeserializeOwned> GetCompareExchangeValuesCommand<T> {
    /// A command reading the values of `keys`; fails if there are no keys.
    pub fn new<I, S>(keys: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Ok(Self {
            query: keys_query(keys)?,
            result: None,
        })
    }

    /// A command reading the values whose key starts with `prefix`, with optional paging.
    pub fn starts_with(
        prefix: impl Into<String>,
        start: Option<i32>,
        page_size: Option<i32>,
    ) -> Self {
        Self {
            query: Query::StartsWith {
                prefix: prefix.into(),
                start,
                page_size,
            },
            result: None,
        }
    }
}

impl<T: DeserializeOwned + Send> RavenCommand for GetCompareExchangeValuesCommand<T> {
    type Result = HashMap<String, CompareExchangeValue<T>>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/cmpxchg?", node.url, node.database);
        match &self.query {
            Query::Keys(keys) => {
                for key in keys {
                    url.push_str("&key=");
                    url.push_str(&escape_data_string(key));
                }
            }
            Query::StartsWith {
                prefix,
                start,
                page_size,
            } => {
                if !prefix.is_empty() {
                    url.push_str("&startsWith=");
                    url.push_str(&escape_data_string(prefix));
                }
                if let Some(start) = start {
                    let _ = write!(url, "&start={start}");
                }
                if let Some(page_size) = page_size {
                    let _ = write!(url, "&pageSize={page_size}");
                }
            }
        }
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(get_values(response)?);
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        take_result(self.result, "GetCompareExchangeValuesCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_keys() {
        match GetCompareExchangeValuesOperation::<String>::new(Vec::<String>::new()) {
            Err(Error::InvalidArgument { message }) => {
                assert_eq!(message, "Value cannot be null. (Parameter 'keys')")
            }
            other => panic!("{other:?}"),
        }
        let mut command = GetCompareExchangeValuesCommand::<String>::new(["a"]).unwrap();
        command.set_response(None, false).unwrap();
        assert!(command.into_result().is_empty());
    }
}
