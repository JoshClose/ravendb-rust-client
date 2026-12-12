//! Port of `Raven.Client/ServerWide/Operations/Certificates/CreateClientCertificateOperation.cs`
//! and `PutClientCertificateOperation.cs`.

use super::{CertificateRawData, DatabaseAccess, SecurityClearance};
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{
    RavenCommand, RavenRequest, RavenResponse, RequestBody, ResponseType, ServerNode,
};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::base64_encode;
use crate::util::RaftIdGenerator;
use bytes::Bytes;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use std::fmt;

/// Writes a JSON string.
fn json_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

/// The `Permissions` object as C# writes it: `{"db","ReadWrite",…}` — C# calls `WriteComma`
/// where a colon belongs, and the server's JSON parser accepts it, so it is kept as is.
fn write_permissions(out: &mut String, permissions: &[(String, DatabaseAccess)]) {
    out.push_str("\"Permissions\":{");
    for (i, (database, access)) in permissions.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&json_string(database));
        out.push(',');
        out.push_str(&json_string(access.as_str()));
    }
    out.push('}');
}

fn collect_permissions<I, S>(permissions: I) -> Vec<(String, DatabaseAccess)>
where
    I: IntoIterator<Item = (S, DatabaseAccess)>,
    S: Into<String>,
{
    permissions
        .into_iter()
        .map(|(d, a)| (d.into(), a))
        .collect()
}

/// Has the server generate a client certificate (C#'s `CreateClientCertificateOperation`).
/// The result is a zip archive with the certificate and its private key; read it with
/// [`CertificateRawData::certificate_pem`].
#[derive(Clone)]
pub struct CreateClientCertificateOperation {
    name: String,
    permissions: Vec<(String, DatabaseAccess)>,
    clearance: SecurityClearance,
    password: Option<String>,
}

impl fmt::Debug for CreateClientCertificateOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateClientCertificateOperation")
            .field("name", &self.name)
            .field("permissions", &self.permissions)
            .field("clearance", &self.clearance)
            .field("password", &self.password.as_ref().map(|_| "***"))
            .finish()
    }
}

impl CreateClientCertificateOperation {
    /// Port of `CreateClientCertificateOperation(name, permissions, clearance)`. The
    /// permissions are sent in the given order.
    pub fn new<I, S>(name: impl Into<String>, permissions: I, clearance: SecurityClearance) -> Self
    where
        I: IntoIterator<Item = (S, DatabaseAccess)>,
        S: Into<String>,
    {
        Self {
            name: name.into(),
            permissions: collect_permissions(permissions),
            clearance,
            password: None,
        }
    }

    /// Port of the `password` argument: protects the archive's `.pfx` file.
    #[must_use]
    pub fn password(mut self, password: impl Into<String>) -> Self {
        self.password = Some(password.into());
        self
    }
}

impl ServerOperation for CreateClientCertificateOperation {
    type Command = CreateClientCertificateCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<CreateClientCertificateCommand> {
        let mut body = String::from("{\"Name\":");
        body.push_str(&json_string(&self.name));
        body.push_str(",\"SecurityClearance\":");
        body.push_str(&json_string(self.clearance.as_str()));
        body.push(',');
        if let Some(password) = &self.password {
            body.push_str("\"Password\":");
            body.push_str(&json_string(password));
            body.push(',');
        }
        write_permissions(&mut body, &self.permissions);
        body.push('}');
        Ok(CreateClientCertificateCommand {
            body: RequestBody::Json(Bytes::from(body)),
            // C# uses Guid.NewGuid() here, which is what RaftIdGenerator.NewId returns.
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /admin/certificates` (C#'s private `CreateClientCertificateCommand`).
#[derive(Clone)]
pub struct CreateClientCertificateCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<CertificateRawData>,
}

impl fmt::Debug for CreateClientCertificateCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateClientCertificateCommand")
            .field("raft_unique_request_id", &self.raft_unique_request_id)
            .finish_non_exhaustive()
    }
}

impl RavenCommand for CreateClientCertificateCommand {
    type Result = CertificateRawData;

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Raw
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(
            RavenRequest::post(format!("{}/admin/certificates", node.url))
                .with_body(self.body.clone()),
        )
    }

    async fn set_response_raw(&mut self, response: Option<RavenResponse>) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(CertificateRawData {
            raw_data: response.bytes().await?.to_vec(),
        });
        Ok(())
    }

    fn into_result(self) -> CertificateRawData {
        take_result(self.result, "CreateClientCertificateCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Registers an existing client certificate on the server (C#'s
/// `PutClientCertificateOperation`). Only the certificate is sent, never a private key.
#[derive(Debug, Clone)]
pub struct PutClientCertificateOperation {
    name: String,
    certificate_der: Vec<u8>,
    permissions: Vec<(String, DatabaseAccess)>,
    clearance: SecurityClearance,
    two_factor_authentication_key: Option<String>,
}

impl PutClientCertificateOperation {
    /// Port of `PutClientCertificateOperation(name, certificate, permissions, clearance)`, with
    /// the certificate in DER. The permissions are sent in the given order.
    pub fn new<I, S>(
        name: impl Into<String>,
        certificate_der: impl Into<Vec<u8>>,
        permissions: I,
        clearance: SecurityClearance,
    ) -> Self
    where
        I: IntoIterator<Item = (S, DatabaseAccess)>,
        S: Into<String>,
    {
        Self {
            name: name.into(),
            certificate_der: certificate_der.into(),
            permissions: collect_permissions(permissions),
            clearance,
            two_factor_authentication_key: None,
        }
    }

    /// The same, with the certificate in PEM (the first certificate of the PEM; a private key
    /// in it is ignored). Fails if the PEM holds no certificate.
    pub fn from_pem<I, S>(
        name: impl Into<String>,
        certificate_pem: impl AsRef<[u8]>,
        permissions: I,
        clearance: SecurityClearance,
    ) -> Result<Self>
    where
        I: IntoIterator<Item = (S, DatabaseAccess)>,
        S: Into<String>,
    {
        let der = CertificateDer::from_pem_slice(certificate_pem.as_ref())
            .map_err(|e| Error::invalid_argument(format!("could not read the certificate: {e}")))?;
        Ok(Self::new(name, der.as_ref(), permissions, clearance))
    }

    /// Port of `TwoFactorAuthenticationKey`: require two-factor authentication with this
    /// TOTP key.
    #[must_use]
    pub fn two_factor_authentication_key(mut self, key: impl Into<String>) -> Self {
        self.two_factor_authentication_key = Some(key.into());
        self
    }
}

impl ServerOperation for PutClientCertificateOperation {
    type Command = PutClientCertificateCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<PutClientCertificateCommand> {
        let mut body = String::from("{\"Name\":");
        body.push_str(&json_string(&self.name));
        body.push_str(",\"Certificate\":");
        body.push_str(&json_string(&base64_encode(&self.certificate_der)));
        body.push_str(",\"SecurityClearance\":");
        body.push_str(&json_string(self.clearance.as_str()));
        body.push(',');
        if let Some(key) = &self.two_factor_authentication_key {
            body.push_str("\"TwoFactorAuthenticationKey\":");
            body.push_str(&json_string(key));
            body.push(',');
        }
        write_permissions(&mut body, &self.permissions);
        body.push('}');
        Ok(PutClientCertificateCommand {
            body: RequestBody::Json(Bytes::from(body)),
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `PUT /admin/certificates` (C#'s private `PutClientCertificateCommand`).
#[derive(Debug, Clone)]
pub struct PutClientCertificateCommand {
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for PutClientCertificateCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(
            RavenRequest::put(format!("{}/admin/certificates", node.url))
                .with_body(self.body.clone()),
        )
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_strings() {
        let command = CreateClientCertificateOperation::new(
            "a \"quoted\" name",
            [("d\\b", DatabaseAccess::Read)],
            SecurityClearance::ValidUser,
        )
        .get_command(&DocumentConventions::default())
        .unwrap();
        assert_eq!(
            &command.body.as_bytes()[..],
            br#"{"Name":"a \"quoted\" name","SecurityClearance":"ValidUser","Permissions":{"d\\b","Read"}}"#
        );
        assert!(
            PutClientCertificateOperation::from_pem(
                "x",
                "no pem",
                Vec::<(String, DatabaseAccess)>::new(),
                SecurityClearance::ValidUser
            )
            .is_err()
        );
    }
}
