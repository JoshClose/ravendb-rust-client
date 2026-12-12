//! Port of `Raven.Client.ServerWide.Operations.ConnectionStrings` (RavenDB 7.2):
//! `ServerWideConnectionString.cs`, `GetServerWideConnectionStringsOperation.cs`,
//! `PutServerWideConnectionStringOperation.cs` and
//! `RemoveServerWideConnectionStringOperation.cs`.
//!
//! A server-wide connection string is defined once for the server, and the server copies it
//! into the record of every database not in its excluded databases (under the name
//! `Server Wide Connection String, {name}`).
//!
//! C#'s `ServerWideConnectionString` holds a polymorphic `ConnectionString`; here that is
//! [`AnyConnectionString`]. On the wire the connection string is flattened: its own properties
//! sit next to `Type` and `ExcludedDatabases`. C# writes it with the connection string's
//! `ToJson`, which leaves out some unset settings that the serializer writes as `null`; this
//! port writes the connection string as [`PutConnectionStringOperation`] does, without the
//! empty `UsedBy` list, and the server reads both alike.
//!
//! Not ported: the internal `UsedBy` list (with `ServerWideConnectionStringUsage`), which the
//! server fills in for the Studio, and the internal name helpers.
//!
//! [`PutConnectionStringOperation`]: crate::documents::operations::connection_strings::PutConnectionStringOperation

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::ai::AiConnectionString;
use crate::documents::operations::connection_strings::{ConnectionString, ConnectionStringType};
use crate::documents::operations::etl::RavenConnectionString;
use crate::documents::operations::etl::elastic_search::ElasticSearchConnectionString;
use crate::documents::operations::etl::olap::OlapConnectionString;
use crate::documents::operations::etl::queue::QueueConnectionString;
use crate::documents::operations::etl::snowflake::SnowflakeConnectionString;
use crate::documents::operations::etl::sql::SqlConnectionString;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::parse;
use crate::util::{RaftIdGenerator, escape_data_string};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A connection string of any type: what C# holds in a `ConnectionString` reference.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum AnyConnectionString {
    /// A [`RavenConnectionString`].
    Raven(RavenConnectionString),
    /// A [`SqlConnectionString`].
    Sql(SqlConnectionString),
    /// An [`OlapConnectionString`].
    Olap(OlapConnectionString),
    /// An [`ElasticSearchConnectionString`].
    ElasticSearch(ElasticSearchConnectionString),
    /// A [`QueueConnectionString`].
    Queue(QueueConnectionString),
    /// A [`SnowflakeConnectionString`].
    Snowflake(SnowflakeConnectionString),
    /// An [`AiConnectionString`].
    Ai(AiConnectionString),
}

macro_rules! any_connection_string {
    ($($variant:ident($ty:ty)),* $(,)?) => {
        impl AnyConnectionString {
            /// Port of `ConnectionString.Name`.
            pub fn name(&self) -> Option<&str> {
                match self {
                    $(Self::$variant(c) => c.name(),)*
                }
            }

            /// Port of `ConnectionString.Type`.
            pub fn connection_string_type(&self) -> ConnectionStringType {
                match self {
                    $(Self::$variant(c) => c.connection_string_type(),)*
                }
            }

            fn to_value(&self) -> serde_json::Result<Value> {
                match self {
                    $(Self::$variant(c) => serde_json::to_value(c),)*
                }
            }

            /// Port of `ServerWideConnectionString.DeserializeConnectionString`.
            fn from_value(
                connection_string_type: &ConnectionStringType,
                value: Value,
            ) -> Result<Self> {
                let what = "a server-wide connection string";
                match connection_string_type {
                    $(ConnectionStringType::$variant => Ok(Self::$variant(
                        serde_json::from_value(value).map_err(|e| Error::deserialization(what, e))?,
                    )),)*
                    other => Err(Error::not_supported(format!(
                        "Unknown connection string type: {other}"
                    ))),
                }
            }
        }

        $(
            impl From<$ty> for AnyConnectionString {
                fn from(connection_string: $ty) -> Self {
                    Self::$variant(connection_string)
                }
            }
        )*
    };
}

any_connection_string!(
    Raven(RavenConnectionString),
    Sql(SqlConnectionString),
    Olap(OlapConnectionString),
    ElasticSearch(ElasticSearchConnectionString),
    Queue(QueueConnectionString),
    Snowflake(SnowflakeConnectionString),
    Ai(AiConnectionString),
);

/// Port of `ServerWideConnectionString`: a connection string the server copies into the
/// record of each database, except the excluded ones.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct ServerWideConnectionString {
    /// Port of `ConnectionString`.
    pub connection_string: Option<AnyConnectionString>,
    /// Port of `ExcludedDatabases`: the databases that don't get the connection string.
    pub excluded_databases: Option<Vec<String>>,
}

impl ServerWideConnectionString {
    /// A server-wide connection string for `connection_string`, for every database.
    pub fn new(connection_string: impl Into<AnyConnectionString>) -> Self {
        Self {
            connection_string: Some(connection_string.into()),
            excluded_databases: None,
        }
    }

    /// Sets the databases that don't get the connection string.
    pub fn excluding<I, S>(mut self, databases: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.excluded_databases = Some(databases.into_iter().map(Into::into).collect());
        self
    }

    /// Port of `Name`: the name of the connection string.
    pub fn name(&self) -> Option<&str> {
        self.connection_string
            .as_ref()
            .and_then(AnyConnectionString::name)
    }

    /// Port of `Type`: the type of the connection string, `None` without one.
    pub fn connection_string_type(&self) -> ConnectionStringType {
        self.connection_string.as_ref().map_or(
            ConnectionStringType::None,
            AnyConnectionString::connection_string_type,
        )
    }

    /// Port of `ToJson`: the connection string's properties, then `Type` and
    /// `ExcludedDatabases`.
    fn to_value(&self) -> serde_json::Result<Value> {
        let mut json = match &self.connection_string {
            Some(connection_string) => match connection_string.to_value()? {
                Value::Object(map) => map,
                _ => Map::new(),
            },
            None => Map::new(),
        };
        json.remove("UsedBy");
        json.remove("Type");
        json.insert(
            "Type".to_owned(),
            Value::String(self.connection_string_type().to_string()),
        );
        json.insert(
            "ExcludedDatabases".to_owned(),
            serde_json::to_value(&self.excluded_databases)?,
        );
        Ok(Value::Object(json))
    }

    /// Port of `CreateFromBlittableJson`: `None` for an object without a `Type`, as C# reads
    /// it as `null`.
    fn from_value(value: Value) -> Result<Option<Self>> {
        let Value::Object(mut json) = value else {
            return Ok(None);
        };
        let Some(Value::String(type_name)) = json.get("Type") else {
            return Ok(None);
        };
        let connection_string_type: ConnectionStringType =
            serde_json::from_value(Value::String(type_name.clone()))
                .map_err(|e| Error::deserialization("a connection string type", e))?;
        let excluded_databases = match json.remove("ExcludedDatabases") {
            Some(Value::Array(items)) => Some(
                items
                    .into_iter()
                    .map(|item| match item {
                        Value::String(s) => s,
                        other => other.to_string(),
                    })
                    .collect(),
            ),
            _ => None,
        };
        json.remove("UsedBy");
        let connection_string =
            AnyConnectionString::from_value(&connection_string_type, Value::Object(json))?;
        Ok(Some(Self {
            connection_string: Some(connection_string),
            excluded_databases,
        }))
    }
}

impl Serialize for ServerWideConnectionString {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        self.to_value()
            .map_err(serde::ser::Error::custom)?
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ServerWideConnectionString {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Self::from_value(value)
            .map_err(serde::de::Error::custom)?
            .ok_or_else(|| {
                serde::de::Error::custom("a server-wide connection string without a Type")
            })
    }
}

/// Port of `GetServerWideConnectionStringsResult`.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct GetServerWideConnectionStringsResult {
    /// Port of `Results`. An entry without a `Type`, which C# reads as `null`, is left out.
    pub results: Vec<ServerWideConnectionString>,
}

impl<'de> Deserialize<'de> for GetServerWideConnectionStringsResult {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Raw {
            #[serde(default)]
            results: Option<Vec<Value>>,
        }
        let raw = Raw::deserialize(deserializer)?;
        let mut results = Vec::new();
        for item in raw.results.unwrap_or_default() {
            if let Some(connection_string) =
                ServerWideConnectionString::from_value(item).map_err(serde::de::Error::custom)?
            {
                results.push(connection_string);
            }
        }
        Ok(Self { results })
    }
}

/// Reads the server-wide connection strings: all of them, or one by name (C#'s
/// `GetServerWideConnectionStringsOperation`).
#[derive(Debug, Clone, Default)]
pub struct GetServerWideConnectionStringsOperation {
    connection_string_name: Option<String>,
    connection_string_type: ConnectionStringType,
}

impl GetServerWideConnectionStringsOperation {
    /// Port of `GetServerWideConnectionStringsOperation()`: every server-wide connection string.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `GetServerWideConnectionStringsOperation(connectionStringName, type)`: the
    /// connection strings with this name, of this type unless it is
    /// [`ConnectionStringType::None`]. Fails for a blank name, as C# throws.
    pub fn by_name(
        connection_string_name: impl Into<String>,
        connection_string_type: ConnectionStringType,
    ) -> Result<Self> {
        let connection_string_name = connection_string_name.into();
        if connection_string_name.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Connection string name must not be null or empty. (Parameter 'connectionStringName')",
            ));
        }
        Ok(Self {
            connection_string_name: Some(connection_string_name),
            connection_string_type,
        })
    }
}

impl ServerOperation for GetServerWideConnectionStringsOperation {
    type Command = GetServerWideConnectionStringsCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<GetServerWideConnectionStringsCommand> {
        Ok(GetServerWideConnectionStringsCommand {
            connection_string_name: self.connection_string_name.clone(),
            connection_string_type: self.connection_string_type.clone(),
            result: None,
        })
    }
}

/// `GET /admin/configuration/server-wide/connection-strings[?name=…&type=…]` (C#'s private
/// `GetServerWideConnectionStringsCommand`).
#[derive(Debug, Clone)]
pub struct GetServerWideConnectionStringsCommand {
    connection_string_name: Option<String>,
    connection_string_type: ConnectionStringType,
    result: Option<GetServerWideConnectionStringsResult>,
}

impl RavenCommand for GetServerWideConnectionStringsCommand {
    type Result = GetServerWideConnectionStringsResult;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut query = Vec::new();
        if let Some(name) = &self.connection_string_name {
            query.push(format!("name={}", escape_data_string(name)));
        }
        if self.connection_string_type != ConnectionStringType::None {
            query.push(format!("type={}", self.connection_string_type));
        }
        let mut url = format!(
            "{}/admin/configuration/server-wide/connection-strings",
            node.url
        );
        if !query.is_empty() {
            url.push('?');
            url.push_str(&query.join("&"));
        }
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the server-wide connection strings")?);
        Ok(())
    }

    fn into_result(self) -> GetServerWideConnectionStringsResult {
        take_result(self.result, "GetServerWideConnectionStringsCommand")
    }
}

/// Port of `PutServerWideConnectionStringResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct PutServerWideConnectionStringResult {
    /// Port of `RaftCommandIndex`.
    pub raft_command_index: i64,
}

/// Adds or replaces a server-wide connection string (C#'s
/// `PutServerWideConnectionStringOperation`).
#[derive(Debug, Clone)]
pub struct PutServerWideConnectionStringOperation {
    connection_string: ServerWideConnectionString,
}

impl PutServerWideConnectionStringOperation {
    /// Port of `PutServerWideConnectionStringOperation(connectionString)`. Fails without a
    /// connection string, as C# throws.
    pub fn new(connection_string: ServerWideConnectionString) -> Result<Self> {
        if connection_string.connection_string.is_none() {
            return Err(Error::invalid_argument(
                "ConnectionString must not be null. (Parameter 'connectionString')",
            ));
        }
        Ok(Self { connection_string })
    }
}

impl ServerOperation for PutServerWideConnectionStringOperation {
    type Command = PutServerWideConnectionStringCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<PutServerWideConnectionStringCommand> {
        Ok(PutServerWideConnectionStringCommand {
            body: RequestBody::json(&self.connection_string)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `PUT /admin/configuration/server-wide/connection-strings` (C#'s private
/// `PutServerWideConnectionStringCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct PutServerWideConnectionStringCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<PutServerWideConnectionStringResult>,
}

impl RavenCommand for PutServerWideConnectionStringCommand {
    type Result = PutServerWideConnectionStringResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/admin/configuration/server-wide/connection-strings",
            node.url
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the server-wide connection string result")?);
        Ok(())
    }

    fn into_result(self) -> PutServerWideConnectionStringResult {
        take_result(self.result, "PutServerWideConnectionStringCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `RemoveServerWideConnectionStringResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct RemoveServerWideConnectionStringResult {
    /// Port of `RaftCommandIndex`.
    pub raft_command_index: i64,
}

/// Removes a server-wide connection string, found by its name and type (C#'s
/// `RemoveServerWideConnectionStringOperation<T>`).
#[derive(Debug, Clone)]
pub struct RemoveServerWideConnectionStringOperation {
    name: String,
    connection_string_type: ConnectionStringType,
}

impl RemoveServerWideConnectionStringOperation {
    /// Port of `RemoveServerWideConnectionStringOperation(connectionString)`: only the name and
    /// the type of `connection_string` are sent. Fails for a connection string without a name,
    /// as C# throws.
    pub fn new<C: ConnectionString>(connection_string: &C) -> Result<Self> {
        let name = connection_string.name().unwrap_or_default();
        if name.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Connection string name must not be null or empty. (Parameter 'connectionString')",
            ));
        }
        Ok(Self {
            name: name.to_owned(),
            connection_string_type: connection_string.connection_string_type(),
        })
    }
}

impl ServerOperation for RemoveServerWideConnectionStringOperation {
    type Command = RemoveServerWideConnectionStringCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<RemoveServerWideConnectionStringCommand> {
        Ok(RemoveServerWideConnectionStringCommand {
            name: self.name.clone(),
            connection_string_type: self.connection_string_type.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `DELETE /admin/configuration/server-wide/connection-strings?name=…&type=…` (C#'s private
/// `RemoveServerWideConnectionStringCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct RemoveServerWideConnectionStringCommand {
    name: String,
    connection_string_type: ConnectionStringType,
    raft_unique_request_id: String,
    result: Option<RemoveServerWideConnectionStringResult>,
}

impl RavenCommand for RemoveServerWideConnectionStringCommand {
    type Result = RemoveServerWideConnectionStringResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/admin/configuration/server-wide/connection-strings?name={}&type={}",
            node.url,
            escape_data_string(&self.name),
            self.connection_string_type
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the server-wide connection string result")?);
        Ok(())
    }

    fn into_result(self) -> RemoveServerWideConnectionStringResult {
        take_result(self.result, "RemoveServerWideConnectionStringCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from the Java client's ServerWideConnectionStringsTest.

    fn raven(name: &str, excluded: Option<&[&str]>) -> ServerWideConnectionString {
        let connection_string = RavenConnectionString::new(name, "db1", ["http://localhost:8080"]);
        let server_wide = ServerWideConnectionString::new(connection_string);
        match excluded {
            Some(databases) => server_wide.excluding(databases.iter().copied()),
            None => server_wide,
        }
    }

    #[test]
    fn is_flattened_on_the_wire() {
        let json = serde_json::to_value(raven("swcs/1", Some(&["excluded1"]))).unwrap();
        assert!(json.get("ConnectionString").is_none());
        assert!(json.get("UsedBy").is_none());
        assert_eq!(json["Name"], "swcs/1");
        assert_eq!(json["Database"], "db1");
        assert_eq!(json["Type"], "Raven");
        assert_eq!(json["TopologyDiscoveryUrls"][0], "http://localhost:8080");
        assert_eq!(json["ExcludedDatabases"][0], "excluded1");
    }

    #[test]
    fn round_trips_every_type() {
        let all: Vec<AnyConnectionString> = vec![
            raven("cs/raven", None).connection_string.unwrap(),
            SqlConnectionString::new("cs/sql", "Server=localhost;", "Npgsql").into(),
            OlapConnectionString::default().into(),
            QueueConnectionString::default().into(),
            SnowflakeConnectionString::new("cs/snowflake", "account=acc;user=usr;").into(),
        ];
        for connection_string in all {
            let server_wide = ServerWideConnectionString::new(connection_string.clone());
            let json = serde_json::to_string(&server_wide).unwrap();
            let parsed: ServerWideConnectionString = serde_json::from_str(&json).unwrap();
            assert_eq!(
                parsed.connection_string_type(),
                connection_string.connection_string_type()
            );
            assert_eq!(parsed.name(), connection_string.name());
            assert_eq!(parsed, server_wide);
        }
    }

    #[test]
    fn an_object_without_a_type_reads_as_nothing() {
        let result: GetServerWideConnectionStringsResult =
            serde_json::from_str(r#"{"Results":[{"Name":"x","ExcludedDatabases":null}]}"#).unwrap();
        assert!(result.results.is_empty());
    }

    #[test]
    fn operations_validate_their_arguments() {
        assert!(
            GetServerWideConnectionStringsOperation::by_name("", ConnectionStringType::Raven)
                .is_err()
        );
        assert!(
            PutServerWideConnectionStringOperation::new(ServerWideConnectionString::default())
                .is_err()
        );
        assert!(
            RemoveServerWideConnectionStringOperation::new(&RavenConnectionString::default())
                .is_err()
        );
    }
}
