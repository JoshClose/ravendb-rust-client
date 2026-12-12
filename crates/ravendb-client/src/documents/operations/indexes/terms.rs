//! Port of `Raven.Client/Documents/Operations/Indexes/GetTermsOperation.cs`.

use super::read;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;
use serde::Deserialize;

/// Gets the terms an index stored for a field, in order (C#'s `GetTermsOperation`).
///
/// ```no_run
/// # async fn example(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::indexes::GetTermsOperation;
///
/// let terms = store
///     .maintenance()
///     .send(GetTermsOperation::new("Users/ByName", "Name").page_size(10))
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct GetTermsOperation {
    index_name: String,
    field: String,
    from_value: Option<String>,
    page_size: Option<i32>,
}

impl GetTermsOperation {
    /// An operation getting the terms of `field` in the index named `index_name`.
    pub fn new(index_name: impl Into<String>, field: impl Into<String>) -> Self {
        Self {
            index_name: index_name.into(),
            field: field.into(),
            from_value: None,
            page_size: None,
        }
    }

    /// Port of `fromValue`: starts after this term (for paging).
    pub fn from_value(mut self, from_value: impl Into<String>) -> Self {
        self.from_value = Some(from_value.into());
        self
    }

    /// Port of `pageSize`: how many terms to get (the server's default when unset).
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.page_size = Some(page_size);
        self
    }
}

impl MaintenanceOperation for GetTermsOperation {
    type Command = GetTermsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetTermsCommand {
            index_name: self.index_name.clone(),
            field: self.field.clone(),
            from_value: self.from_value.clone(),
            page_size: self.page_size,
            result: None,
        })
    }
}

/// `GET /databases/{database}/indexes/terms?name=…&field=…&fromValue=…&pageSize=…` (C#'s
/// `GetTermsOperation.GetTermsCommand`).
#[derive(Debug, Clone)]
pub struct GetTermsCommand {
    index_name: String,
    field: String,
    from_value: Option<String>,
    page_size: Option<i32>,
    result: Option<Vec<String>>,
}

/// Port of `TermsQueryResult`, the response.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct TermsQueryResult {
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    terms: Vec<String>,
}

impl RavenCommand for GetTermsCommand {
    type Result = Vec<String>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/indexes/terms?name={}&field={}&fromValue={}&pageSize={}",
            node.url,
            node.database,
            escape_data_string(&self.index_name),
            escape_data_string(&self.field),
            self.from_value
                .as_deref()
                .map(escape_data_string)
                .unwrap_or_default(),
            self.page_size.map(|p| p.to_string()).unwrap_or_default()
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let result: TermsQueryResult = read(response, "the terms")?;
        self.result = Some(result.terms);
        Ok(())
    }

    fn into_result(self) -> Vec<String> {
        take_result(self.result, "GetTermsCommand")
    }
}
