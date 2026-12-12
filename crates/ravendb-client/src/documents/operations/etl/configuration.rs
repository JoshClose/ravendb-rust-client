//! Port of `Raven.Client/Documents/Operations/ETL/EtlConfiguration.cs`: what every ETL
//! configuration has.
//!
//! C#'s abstract generic `EtlConfiguration<T>` becomes the [`EtlConfiguration`] trait,
//! implemented by each configuration type, and the `etl_configuration!` macro, which declares
//! a configuration struct with the base fields after its own, in the order C#'s serializer
//! writes them (the commands send that form). C#'s computed `EtlType` property and its
//! internal `TestMode` are written too (`TestMode` is always `false` here).
//!
//! Not ported: `Initialize` and the internal `Connection` (the server attaches the connection
//! string; [`EtlConfiguration::validate`] takes it as an argument instead), `GetDestination`
//! and `UsingEncryptedCommunicationChannel` (server-side, they need the connection),
//! `GetTaskKey`, `IsResourceIntensive`, `ToAuditJson`, the internal `Compare` and
//! `GetEtlType`.

use super::{EtlType, Transformation};
use crate::documents::operations::connection_strings::ConnectionString;
use crate::exceptions::{Error, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::HashSet;

/// An ETL configuration (C#'s abstract `EtlConfiguration<T>`), implemented by
/// [`RavenEtlConfiguration`](super::RavenEtlConfiguration),
/// [`SqlEtlConfiguration`](super::sql::SqlEtlConfiguration),
/// [`OlapEtlConfiguration`](super::olap::OlapEtlConfiguration),
/// [`ElasticSearchEtlConfiguration`](super::elastic_search::ElasticSearchEtlConfiguration) and
/// [`QueueEtlConfiguration`](super::queue::QueueEtlConfiguration).
pub trait EtlConfiguration: Serialize + DeserializeOwned + Clone + Send + Sync + 'static {
    /// The connection string type the task uses (C#'s `T`).
    type Connection: ConnectionString;

    /// Port of `EtlType`.
    fn etl_type(&self) -> EtlType;

    /// Port of `TaskId`.
    fn task_id(&self) -> i64;

    /// Port of `Name`.
    fn name(&self) -> Option<&str>;

    /// Port of `MentorNode` (C#'s `GetMentorNode`).
    fn mentor_node(&self) -> Option<&str>;

    /// Port of `PinToMentorNode` (C#'s `IsPinnedToMentorNode`).
    fn pin_to_mentor_node(&self) -> bool;

    /// Port of `ConnectionStringName`.
    fn connection_string_name(&self) -> Option<&str>;

    /// Port of `Transforms`.
    fn transforms(&self) -> &[Transformation];

    /// Port of `Disabled`.
    fn disabled(&self) -> bool;

    /// Port of `AllowEtlOnNonEncryptedChannel`.
    fn allow_etl_on_non_encrypted_channel(&self) -> bool;

    /// Port of `GetDefaultTaskName`: for example `RavenDB ETL to {connection string name}`.
    fn default_task_name(&self) -> String;

    /// The checks a configuration type adds to the base ones (C#'s `Validate` overrides).
    #[doc(hidden)]
    fn validate_specific(&self, _connection: Option<&Self::Connection>, _errors: &mut Vec<String>) {
    }

    /// Port of `Validate`: what is wrong with the configuration (an empty list when it is
    /// valid). `validate_name` checks that the task has a name; `connection`, when given, is
    /// validated too (C#'s `validateConnection` with an initialized configuration; like C#,
    /// this trims its URLs); `existing` is the configuration this one replaces, whose name must
    /// not change.
    ///
    /// Fails where C# throws: no transformation at all, or a connection string or script the
    /// checks can't handle.
    fn validate(
        &self,
        validate_name: bool,
        mut connection: Option<&mut Self::Connection>,
        existing: Option<&Self>,
    ) -> Result<Vec<String>> {
        let mut errors = Vec::new();
        let name = self.name();

        if existing.is_some_and(|existing| existing.name() != name) {
            errors.push("Changing Name of ETL is not supported.".to_owned());
        }

        if validate_name && name.is_none_or(str::is_empty) {
            errors.push("Name of ETL configuration cannot be empty".to_owned());
        }

        if self.connection_string_name().is_none_or(str::is_empty) {
            errors.push("ConnectionStringName cannot be empty".to_owned());
        }

        if let Some(connection) = connection.as_deref_mut() {
            connection.validate(&mut errors)?;
        }

        if self.transforms().is_empty() {
            return Err(Error::invalid_operation(
                "'Transforms' list cannot be empty.",
            ));
        }

        let etl_type = self.etl_type();
        let mut unique_names = HashSet::new();
        for script in self.transforms() {
            script.validate(&mut errors, &etl_type)?;
            if !unique_names.insert(script.name.as_deref().map(str::to_lowercase)) {
                errors.push(format!(
                    "Script name '{}' name is already defined. The script names need to be unique",
                    script.name.as_deref().unwrap_or_default()
                ));
            }
        }

        self.validate_specific(connection.as_deref(), &mut errors);
        Ok(errors)
    }
}

/// Declares an ETL configuration struct: its own fields (with their defaults), then C#'s
/// computed `EtlType`, then the fields of `EtlConfiguration<T>`, in the order C#'s serializer
/// writes them. Also implements `Default`, `new` and [`EtlConfiguration`]; the module
/// declaring the struct adds `fn validate_own(&self, Option<&Connection>, &mut Vec<String>)`
/// with the checks the type adds.
macro_rules! etl_configuration {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            etl_type: $etl_type:expr,
            connection: $connection:ty,
            default_task_name: $default_task_name:literal,
            $(
                $(#[$fmeta:meta])*
                pub $field:ident: $fty:ty = $default:expr,
            )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, ::serde::Serialize, ::serde::Deserialize)]
        #[serde(rename_all = "PascalCase", default)]
        #[non_exhaustive]
        pub struct $name {
            $(
                $(#[$fmeta])*
                pub $field: $fty,
            )*
            /// C#'s computed `EtlType`, written but never read.
            #[serde(skip_deserializing)]
            etl_type: $crate::documents::operations::etl::EtlType,
            /// Port of `TaskId`: set by the server.
            pub task_id: i64,
            /// Port of `Name`: the task's name.
            pub name: Option<String>,
            /// Port of `MentorNode`: the node the task prefers.
            pub mentor_node: Option<String>,
            /// Port of `PinToMentorNode`: whether the task stays on its mentor node.
            pub pin_to_mentor_node: bool,
            /// Port of `ConnectionStringName`: the connection string the task uses.
            pub connection_string_name: Option<String>,
            /// Port of the internal `TestMode` (always `false` here).
            #[serde(skip_deserializing)]
            test_mode: bool,
            /// Port of `Transforms`: the task's scripts.
            #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
            pub transforms: Vec<$crate::documents::operations::etl::Transformation>,
            /// Port of `Disabled`.
            pub disabled: bool,
            /// Port of `AllowEtlOnNonEncryptedChannel`: allow an `http` destination from a
            /// secured server.
            pub allow_etl_on_non_encrypted_channel: bool,
        }

        impl ::std::default::Default for $name {
            fn default() -> Self {
                Self {
                    $( $field: $default, )*
                    etl_type: $etl_type,
                    task_id: 0,
                    name: None,
                    mentor_node: None,
                    pin_to_mentor_node: false,
                    connection_string_name: None,
                    test_mode: false,
                    transforms: Vec::new(),
                    disabled: false,
                    allow_etl_on_non_encrypted_channel: false,
                }
            }
        }

        impl $name {
            /// A configuration named `name`, using the connection string
            /// `connection_string_name`, running `transforms`.
            pub fn new<I>(
                name: impl Into<String>,
                connection_string_name: impl Into<String>,
                transforms: I,
            ) -> Self
            where
                I: IntoIterator<Item = $crate::documents::operations::etl::Transformation>,
            {
                Self {
                    name: Some(name.into()),
                    connection_string_name: Some(connection_string_name.into()),
                    transforms: transforms.into_iter().collect(),
                    ..Self::default()
                }
            }
        }

        impl $crate::documents::operations::etl::EtlConfiguration for $name {
            type Connection = $connection;

            fn etl_type(&self) -> $crate::documents::operations::etl::EtlType {
                self.etl_type.clone()
            }

            fn task_id(&self) -> i64 {
                self.task_id
            }

            fn name(&self) -> Option<&str> {
                self.name.as_deref()
            }

            fn mentor_node(&self) -> Option<&str> {
                self.mentor_node.as_deref()
            }

            fn pin_to_mentor_node(&self) -> bool {
                self.pin_to_mentor_node
            }

            fn connection_string_name(&self) -> Option<&str> {
                self.connection_string_name.as_deref()
            }

            fn transforms(&self) -> &[$crate::documents::operations::etl::Transformation] {
                &self.transforms
            }

            fn disabled(&self) -> bool {
                self.disabled
            }

            fn allow_etl_on_non_encrypted_channel(&self) -> bool {
                self.allow_etl_on_non_encrypted_channel
            }

            fn default_task_name(&self) -> String {
                format!(
                    $default_task_name,
                    self.connection_string_name.as_deref().unwrap_or_default()
                )
            }

            fn validate_specific(
                &self,
                connection: Option<&Self::Connection>,
                errors: &mut Vec<String>,
            ) {
                self.validate_own(connection, errors);
            }
        }
    };
}

pub(crate) use etl_configuration;
