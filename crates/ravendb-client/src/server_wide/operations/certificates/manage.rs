//! Port of `Raven.Client/ServerWide/Operations/Certificates/DeleteCertificateOperation.cs`,
//! `EditClientCertificateOperation.cs` and `ReplaceClusterCertificateOperation.cs`.

use super::{DatabaseAccess, SecurityClearance, SsoIdentifier, SsoProvider};
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::{base64_encode, dotnet_bool};
use crate::util::{RaftIdGenerator, escape_data_string};
use serde::Serialize;
use std::collections::BTreeMap;

/// Removes a certificate from the server (C#'s `DeleteCertificateOperation`).
#[derive(Debug, Clone)]
pub struct DeleteCertificateOperation {
    thumbprint: String,
}

impl DeleteCertificateOperation {
    /// Port of `DeleteCertificateOperation(thumbprint)`.
    pub fn new(thumbprint: impl Into<String>) -> Self {
        Self {
            thumbprint: thumbprint.into(),
        }
    }
}

impl ServerOperation for DeleteCertificateOperation {
    type Command = DeleteCertificateCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<DeleteCertificateCommand> {
        Ok(DeleteCertificateCommand {
            thumbprint: self.thumbprint.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `DELETE /admin/certificates?thumbprint=…` (C#'s private `DeleteCertificateCommand`).
#[derive(Debug, Clone)]
pub struct DeleteCertificateCommand {
    thumbprint: String,
    raft_unique_request_id: String,
}

impl RavenCommand for DeleteCertificateCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/admin/certificates?thumbprint={}",
            node.url,
            escape_data_string(&self.thumbprint)
        )))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `EditClientCertificateOperation.Parameters`.
///
/// The single sign-on fields are opt-in, as in C#: `None` leaves the stored value as it is,
/// and `Some` (even an empty list) replaces it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct EditClientCertificateParameters {
    /// Port of `Thumbprint`: the certificate to change.
    pub thumbprint: String,
    /// Port of `Permissions`.
    pub permissions: BTreeMap<String, DatabaseAccess>,
    /// Port of `Name`.
    pub name: String,
    /// Port of `Clearance`.
    pub clearance: SecurityClearance,
    /// Port of `Disabled` (RavenDB 7.2): a disabled certificate can't connect.
    pub disabled: bool,
    /// Port of `SsoServerPublicKeyPinningHashes` (RavenDB 7.2): the single sign-on servers
    /// that may sign in as this user.
    pub sso_server_public_key_pinning_hashes: Option<Vec<String>>,
    /// Port of `AllowAnySsoServer` (RavenDB 7.2).
    pub allow_any_sso_server: Option<bool>,
    /// Port of `SsoIdentifiers` (RavenDB 7.2): the identities of the user at the providers.
    pub sso_identifiers: Option<Vec<SsoIdentifier>>,
}

impl EditClientCertificateParameters {
    /// Parameters giving the certificate `thumbprint` a new name, permissions and clearance.
    pub fn new<I, S>(
        thumbprint: impl Into<String>,
        name: impl Into<String>,
        permissions: I,
        clearance: SecurityClearance,
    ) -> Self
    where
        I: IntoIterator<Item = (S, DatabaseAccess)>,
        S: Into<String>,
    {
        Self {
            thumbprint: thumbprint.into(),
            permissions: permissions
                .into_iter()
                .map(|(d, a)| (d.into(), a))
                .collect(),
            name: name.into(),
            clearance,
            ..Self::default()
        }
    }

    /// Disables (or enables) the certificate.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// The body C# writes by hand: the SSO fields only when set, and an identifier's `Domain`
/// only when it isn't empty.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct EditClientCertificateBody<'a> {
    thumbprint: &'a str,
    name: &'a str,
    security_clearance: &'a SecurityClearance,
    disabled: bool,
    permissions: &'a BTreeMap<String, DatabaseAccess>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sso_server_public_key_pinning_hashes: Option<&'a Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    allow_any_sso_server: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sso_identifiers: Option<Vec<EditSsoIdentifier<'a>>>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct EditSsoIdentifier<'a> {
    provider: &'a SsoProvider,
    identifier: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    domain: Option<&'a str>,
}

/// Changes the name, permissions and clearance of a registered certificate (C#'s
/// `EditClientCertificateOperation`).
#[derive(Debug, Clone)]
pub struct EditClientCertificateOperation {
    parameters: EditClientCertificateParameters,
}

impl EditClientCertificateOperation {
    /// Port of `EditClientCertificateOperation(parameters)`.
    pub fn new(parameters: EditClientCertificateParameters) -> Self {
        Self { parameters }
    }
}

impl ServerOperation for EditClientCertificateOperation {
    type Command = EditClientCertificateCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<EditClientCertificateCommand> {
        let parameters = &self.parameters;
        let body = EditClientCertificateBody {
            thumbprint: &parameters.thumbprint,
            name: &parameters.name,
            security_clearance: &parameters.clearance,
            disabled: parameters.disabled,
            permissions: &parameters.permissions,
            sso_server_public_key_pinning_hashes: parameters
                .sso_server_public_key_pinning_hashes
                .as_ref(),
            allow_any_sso_server: parameters.allow_any_sso_server,
            sso_identifiers: parameters.sso_identifiers.as_ref().map(|identifiers| {
                identifiers
                    .iter()
                    .map(|id| EditSsoIdentifier {
                        provider: &id.provider,
                        identifier: id.identifier.as_deref(),
                        domain: id.domain.as_deref().filter(|d| !d.is_empty()),
                    })
                    .collect()
            }),
        };
        Ok(EditClientCertificateCommand {
            body: RequestBody::json(&body)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `POST /admin/certificates/edit` with the new name, clearance, state and permissions of the
/// certificate (C#'s private
/// `EditClientCertificateCommand`).
#[derive(Debug, Clone)]
pub struct EditClientCertificateCommand {
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for EditClientCertificateCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(
            RavenRequest::post(format!("{}/admin/certificates/edit", node.url))
                .with_body(self.body.clone()),
        )
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct ReplaceClusterCertificateBody {
    certificate: String,
}

/// Replaces the certificate of the whole cluster (C#'s `ReplaceClusterCertificateOperation`).
#[derive(Clone)]
pub struct ReplaceClusterCertificateOperation {
    certificate: Vec<u8>,
    replace_immediately: bool,
}

impl std::fmt::Debug for ReplaceClusterCertificateOperation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReplaceClusterCertificateOperation")
            .field(
                "certificate",
                &format_args!("{} bytes", self.certificate.len()),
            )
            .field("replace_immediately", &self.replace_immediately)
            .finish()
    }
}

impl ReplaceClusterCertificateOperation {
    /// Port of `ReplaceClusterCertificateOperation(certBytes, replaceImmediately)`: the new
    /// server certificate with its private key (PFX bytes, as the server expects). Without
    /// `replace_immediately` the nodes switch once all of them confirm.
    pub fn new(certificate: impl Into<Vec<u8>>, replace_immediately: bool) -> Self {
        Self {
            certificate: certificate.into(),
            replace_immediately,
        }
    }
}

impl ServerOperation for ReplaceClusterCertificateOperation {
    type Command = ReplaceClusterCertificateCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ReplaceClusterCertificateCommand> {
        Ok(ReplaceClusterCertificateCommand {
            replace_immediately: self.replace_immediately,
            body: RequestBody::json(&ReplaceClusterCertificateBody {
                certificate: base64_encode(&self.certificate),
            })?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `POST /admin/certificates/replace-cluster-cert?replaceImmediately=…` (C#'s private
/// `ReplaceClusterCertificateCommand`).
#[derive(Clone)]
pub struct ReplaceClusterCertificateCommand {
    replace_immediately: bool,
    body: RequestBody,
    raft_unique_request_id: String,
}

impl std::fmt::Debug for ReplaceClusterCertificateCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReplaceClusterCertificateCommand")
            .field("replace_immediately", &self.replace_immediately)
            .finish_non_exhaustive()
    }
}

impl RavenCommand for ReplaceClusterCertificateCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/admin/certificates/replace-cluster-cert?replaceImmediately={}",
            node.url,
            dotnet_bool(self.replace_immediately)
        ))
        .with_body(self.body.clone()))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
