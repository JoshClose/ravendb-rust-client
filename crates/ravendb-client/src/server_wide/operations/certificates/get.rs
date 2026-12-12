//! Port of `Raven.Client/ServerWide/Operations/Certificates/GetCertificateOperation.cs`,
//! `GetCertificatesOperation.cs`, `GetCertificateMetadataOperation.cs` and
//! `GetCertificatesMetadataOperation.cs`.

use super::{CertificateDefinition, CertificateMetadata};
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::parse_optional;
use crate::util::escape_data_string;
use serde::Deserialize;
use serde::de::DeserializeOwned;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CertificatesResponse<T> {
    #[serde(default = "Vec::new")]
    results: Vec<T>,
}

fn parse_list<T: DeserializeOwned>(response: Option<&[u8]>) -> Result<Option<Vec<T>>> {
    Ok(parse_optional::<CertificatesResponse<T>>(response, "the certificates")?.map(|r| r.results))
}

/// C#: no response is no result; anything but exactly one result is an invalid response.
fn parse_one<T: DeserializeOwned>(response: Option<&[u8]>) -> Result<Option<T>> {
    let Some(mut results) = parse_list(response)? else {
        return Ok(None);
    };
    if results.len() != 1 {
        return Err(Error::invalid_response());
    }
    Ok(results.pop())
}

macro_rules! certificate_command {
    (
        $(#[$op_meta:meta])* $operation:ident,
        $(#[$cmd_meta:meta])* $command:ident,
        result = $result:ty,
        read = $read:expr,
        parse = $parse:ident,
        fields = { $($field:ident : $ty:ty),* },
        url = |$self_:ident, $node:ident| $url:expr
    ) => {
        $(#[$op_meta])*
        #[derive(Debug, Clone)]
        pub struct $operation {
            $($field: $ty,)*
        }

        impl ServerOperation for $operation {
            type Command = $command;

            fn get_command(&self, _conventions: &DocumentConventions) -> Result<$command> {
                Ok($command {
                    $($field: self.$field.clone(),)*
                    result: None,
                })
            }
        }

        $(#[$cmd_meta])*
        #[derive(Debug, Clone)]
        pub struct $command {
            $($field: $ty,)*
            result: $result,
        }

        impl RavenCommand for $command {
            type Result = $result;

            fn is_read_request(&self) -> bool {
                $read
            }

            fn create_request(&$self_, $node: &ServerNode) -> Result<RavenRequest> {
                Ok(RavenRequest::get($url))
            }

            fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
                self.result = $parse(response)?;
                Ok(())
            }

            fn into_result(self) -> $result {
                self.result
            }
        }
    };
}

certificate_command! {
    /// Gets a registered certificate by thumbprint (C#'s `GetCertificateOperation`). `None` if
    /// the server sent nothing.
    GetCertificateOperation,
    /// `GET /admin/certificates?thumbprint=…` (C#'s private `GetCertificateCommand`).
    GetCertificateCommand,
    result = Option<CertificateDefinition>,
    read = false,
    parse = parse_one,
    fields = { thumbprint: String },
    url = |self, node| format!(
        "{}/admin/certificates?thumbprint={}",
        node.url,
        escape_data_string(&self.thumbprint)
    )
}

impl GetCertificateOperation {
    /// Port of `GetCertificateOperation(thumbprint)`.
    pub fn new(thumbprint: impl Into<String>) -> Self {
        Self {
            thumbprint: thumbprint.into(),
        }
    }
}

certificate_command! {
    /// Gets a page of the registered certificates (C#'s `GetCertificatesOperation`). `None` if
    /// the server sent nothing.
    GetCertificatesOperation,
    /// `GET /admin/certificates?start=…&pageSize=…` (C#'s private `GetCertificatesCommand`).
    GetCertificatesCommand,
    result = Option<Vec<CertificateDefinition>>,
    read = false,
    parse = parse_list,
    fields = { start: i32, page_size: i32 },
    url = |self, node| format!(
        "{}/admin/certificates?start={}&pageSize={}",
        node.url, self.start, self.page_size
    )
}

impl GetCertificatesOperation {
    /// Port of `GetCertificatesOperation(start, pageSize)`.
    pub fn new(start: i32, page_size: i32) -> Self {
        Self { start, page_size }
    }
}

certificate_command! {
    /// Gets the metadata of a registered certificate by thumbprint (C#'s
    /// `GetCertificateMetadataOperation`). `None` if the server sent nothing.
    GetCertificateMetadataOperation,
    /// `GET /admin/certificates?thumbprint=…&metadataOnly=true` (C#'s private
    /// `GetCertificateMetadataCommand`).
    GetCertificateMetadataCommand,
    result = Option<CertificateMetadata>,
    read = true,
    parse = parse_one,
    fields = { thumbprint: String },
    url = |self, node| format!(
        "{}/admin/certificates?thumbprint={}&metadataOnly=true",
        node.url,
        escape_data_string(&self.thumbprint)
    )
}

impl GetCertificateMetadataOperation {
    /// Port of `GetCertificateMetadataOperation(thumbprint)`.
    pub fn new(thumbprint: impl Into<String>) -> Self {
        Self {
            thumbprint: thumbprint.into(),
        }
    }
}

certificate_command! {
    /// Gets the metadata of the registered certificates, optionally only those with a name
    /// (C#'s `GetCertificatesMetadataOperation`). `None` if the server sent nothing.
    GetCertificatesMetadataOperation,
    /// `GET /admin/certificates?metadataOnly=true&name=…` (C#'s private
    /// `GetCertificatesMetadataCommand`).
    GetCertificatesMetadataCommand,
    result = Option<Vec<CertificateMetadata>>,
    read = true,
    parse = parse_list,
    fields = { name: Option<String> },
    url = |self, node| {
        let mut url = format!("{}/admin/certificates?metadataOnly=true", node.url);
        if let Some(name) = self.name.as_deref().filter(|n| !n.is_empty()) {
            url.push_str("&name=");
            url.push_str(&escape_data_string(name));
        }
        url
    }
}

impl GetCertificatesMetadataOperation {
    /// Port of `GetCertificatesMetadataOperation()`: every certificate.
    pub fn new() -> Self {
        Self { name: None }
    }

    /// Port of `GetCertificatesMetadataOperation(name)`: the certificates with this name.
    pub fn with_name(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
        }
    }
}

impl Default for GetCertificatesMetadataOperation {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_single_results() {
        let conventions = DocumentConventions::default();
        let mut command = GetCertificateOperation::new("ABC")
            .get_command(&conventions)
            .unwrap();
        command.set_response(None, false).unwrap();
        assert!(command.into_result().is_none());

        let mut command = GetCertificateMetadataOperation::new("ABC")
            .get_command(&conventions)
            .unwrap();
        assert!(
            command
                .set_response(Some(br#"{"Results":[]}"#), false)
                .is_err()
        );
        command
            .set_response(
                Some(br#"{"Results":[{"Name":"a","SecurityClearance":"ValidUser","Thumbprint":"ABC","Permissions":{"db":"Read"}}]}"#),
                false,
            )
            .unwrap();
        assert_eq!(
            command.into_result().unwrap().thumbprint.as_deref(),
            Some("ABC")
        );

        let mut command = GetCertificatesOperation::new(0, 10)
            .get_command(&conventions)
            .unwrap();
        command
            .set_response(Some(br#"{"Results":[{"Name":"a"},{"Name":"b"}]}"#), false)
            .unwrap();
        assert_eq!(command.into_result().unwrap().len(), 2);
    }
}
