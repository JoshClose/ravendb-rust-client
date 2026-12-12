//! Port of `Raven.Client/Documents/Operations/ConnectionStrings/GetConnectionStringsOperation.cs`
//! (with `GetConnectionStringsResult`).

use super::ConnectionStringType;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::ai::AiConnectionString;
use crate::documents::operations::etl::RavenConnectionString;
use crate::documents::operations::etl::elastic_search::ElasticSearchConnectionString;
use crate::documents::operations::etl::olap::OlapConnectionString;
use crate::documents::operations::etl::queue::QueueConnectionString;
use crate::documents::operations::etl::snowflake::SnowflakeConnectionString;
use crate::documents::operations::etl::sql::SqlConnectionString;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::server_node::null_as_default;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Reads the connection strings of the database: all of them, or one by name and type (C#'s
/// `GetConnectionStringsOperation`).
#[derive(Debug, Clone, Default)]
pub struct GetConnectionStringsOperation {
    connection_string_name: Option<String>,
    connection_string_type: ConnectionStringType,
}

impl GetConnectionStringsOperation {
    /// Port of `GetConnectionStringsOperation()`: every connection string.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `GetConnectionStringsOperation(connectionStringName, type)`: the connection
    /// string with this name and type.
    pub fn by_name(
        connection_string_name: impl Into<String>,
        connection_string_type: ConnectionStringType,
    ) -> Self {
        Self {
            connection_string_name: Some(connection_string_name.into()),
            connection_string_type,
        }
    }
}

impl MaintenanceOperation for GetConnectionStringsOperation {
    type Command = GetConnectionStringsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetConnectionStringsCommand {
            connection_string_name: self.connection_string_name.clone(),
            connection_string_type: self.connection_string_type.clone(),
            result: None,
        })
    }
}

/// `GET /databases/{database}/admin/connection-strings` (C#'s private
/// `GetConnectionStringsOperation.GetConnectionStringCommand`).
#[derive(Debug, Clone)]
pub struct GetConnectionStringsCommand {
    connection_string_name: Option<String>,
    connection_string_type: ConnectionStringType,
    result: Option<GetConnectionStringsResult>,
}

impl RavenCommand for GetConnectionStringsCommand {
    type Result = GetConnectionStringsResult;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/admin/connection-strings",
            node.url, node.database
        );
        if let Some(name) = &self.connection_string_name {
            url.push_str(&format!(
                "?connectionStringName={}&type={}",
                escape_data_string(name),
                self.connection_string_type
            ));
        }
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the connection strings", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> GetConnectionStringsResult {
        take_result(self.result, "GetConnectionStringsCommand")
    }
}

/// Port of `GetConnectionStringsResult`: the connection strings by type, keyed by name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GetConnectionStringsResult {
    /// Port of `RavenConnectionStrings`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub raven_connection_strings: HashMap<String, RavenConnectionString>,
    /// Port of `SqlConnectionStrings`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub sql_connection_strings: HashMap<String, SqlConnectionString>,
    /// Port of `OlapConnectionStrings`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub olap_connection_strings: HashMap<String, OlapConnectionString>,
    /// Port of `ElasticSearchConnectionStrings`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub elastic_search_connection_strings: HashMap<String, ElasticSearchConnectionString>,
    /// Port of `QueueConnectionStrings`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub queue_connection_strings: HashMap<String, QueueConnectionString>,
    /// Port of `SnowflakeConnectionStrings`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub snowflake_connection_strings: HashMap<String, SnowflakeConnectionString>,
    /// Port of `AiConnectionStrings`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub ai_connection_strings: HashMap<String, AiConnectionString>,
}
