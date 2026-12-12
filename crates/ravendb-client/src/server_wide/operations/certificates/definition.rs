//! Port of `Raven.Client/ServerWide/Operations/Certificates/CertificateDefinition.cs` (with
//! `CertificateMetadata`, `DatabaseAccess`, `SecurityClearance`, `CertificateRawData` and
//! 7.2's `SsoProvider`, `SsoIdentifier` and `CertificateUsage`) and
//! `ClientCertificateGenerationResult.cs`.

use super::zip;
use crate::exceptions::{Error, Result};
use crate::util::macros::server_enum;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::ops::{Deref, DerefMut};

server_enum! {
    /// Port of `DatabaseAccess`: what a certificate may do on a database.
    pub enum DatabaseAccess {
        /// `ReadWrite`.
        ReadWrite,
        /// `Admin`: also database administration.
        Admin,
        /// `Read`.
        Read,
    }
}

server_enum! {
    /// Port of `SecurityClearance`: the clearance of a certificate.
    pub enum SecurityClearance {
        /// `UnauthenticatedClients`.
        UnauthenticatedClients,
        /// `ClusterAdmin`: everything.
        ClusterAdmin,
        /// `ClusterNode`: a node of the cluster.
        ClusterNode,
        /// `Operator`: server administration, except security.
        Operator,
        /// `ValidUser`: the databases in the certificate's permissions.
        ValidUser,
    }
}

server_enum! {
    /// Port of `SsoProvider`: the identity provider of a single sign-on identifier.
    pub enum SsoProvider {
        /// `Github`.
        Github,
        /// `Google`.
        Google,
        /// `Microsoft`.
        Microsoft,
        /// `Windows`.
        Windows,
    }
}

server_enum! {
    /// Port of `CertificateUsage`: what a registered certificate is for.
    pub enum CertificateUsage {
        /// `RavenServer`: the server's own certificate.
        RavenServer,
        /// `RavenServerForCommunication`.
        RavenServerForCommunication,
        /// `Client`: a client certificate.
        Client,
        /// `SsoServer`: a single sign-on server.
        SsoServer,
        /// `SsoClient`: a user who signs in through single sign-on.
        SsoClient,
        /// `WellKnownIssuer`.
        WellKnownIssuer,
    }
}

/// Port of `SsoIdentifier`: a user of an identity provider, for single sign-on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SsoIdentifier {
    /// Port of `Provider`.
    #[serde(default)]
    pub provider: SsoProvider,
    /// Port of `Domain`: the domain of the user, for providers that have one.
    #[serde(default)]
    pub domain: Option<String>,
    /// Port of `Identifier`: the user, such as an email address or a user name.
    #[serde(default)]
    pub identifier: Option<String>,
}

impl SsoIdentifier {
    /// The user `identifier` of `provider`.
    pub fn new(provider: SsoProvider, identifier: impl Into<String>) -> Self {
        Self {
            provider,
            domain: None,
            identifier: Some(identifier.into()),
        }
    }

    /// Sets the domain of the user.
    pub fn domain(mut self, domain: impl Into<String>) -> Self {
        self.domain = Some(domain.into());
        self
    }
}

/// Port of `CertificateMetadata`: a certificate registered on the server, without the
/// certificate itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CertificateMetadata {
    /// Port of `Name`.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `SecurityClearance`.
    #[serde(default)]
    pub security_clearance: SecurityClearance,
    /// Port of `Thumbprint`.
    #[serde(default)]
    pub thumbprint: Option<String>,
    /// Port of `NotAfter`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub not_after: Option<DateTime<Utc>>,
    /// Port of `NotBefore`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub not_before: Option<DateTime<Utc>>,
    /// Port of `Permissions`: the access to each database (C# compares the names
    /// case-insensitively).
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub permissions: BTreeMap<String, DatabaseAccess>,
    /// Port of `CollectionSecondaryKeys`: the thumbprints of the other certificates with the
    /// same public key (renewed certificates).
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub collection_secondary_keys: Vec<String>,
    /// Port of `CollectionPrimaryKey`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub collection_primary_key: String,
    /// Port of `PublicKeyPinningHash`.
    #[serde(default)]
    pub public_key_pinning_hash: Option<String>,
    /// Port of `Disabled` (RavenDB 7.2): a disabled certificate can't connect.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `Usage` (RavenDB 7.2).
    #[serde(default)]
    pub usage: Option<CertificateUsage>,
    /// Port of `SsoServerPublicKeyPinningHashes` (RavenDB 7.2): the single sign-on servers
    /// that may sign in as this user.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub sso_server_public_key_pinning_hashes: Vec<String>,
    /// Port of `AllowAnySsoServer` (RavenDB 7.2).
    #[serde(default)]
    pub allow_any_sso_server: bool,
    /// Port of `SsoIdentifiers` (RavenDB 7.2): the identities of the user at the identity
    /// providers.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub sso_identifiers: Vec<SsoIdentifier>,
}

impl Default for CertificateMetadata {
    fn default() -> Self {
        Self {
            name: None,
            security_clearance: SecurityClearance::UnauthenticatedClients,
            thumbprint: None,
            not_after: None,
            not_before: None,
            permissions: BTreeMap::new(),
            collection_secondary_keys: Vec::new(),
            collection_primary_key: String::new(),
            public_key_pinning_hash: None,
            disabled: false,
            usage: None,
            sso_server_public_key_pinning_hashes: Vec::new(),
            allow_any_sso_server: false,
            sso_identifiers: Vec::new(),
        }
    }
}

impl CertificateMetadata {
    /// The access the certificate has to `database_name` (case-insensitive, as C#'s
    /// dictionary compares).
    pub fn access_to(&self, database_name: &str) -> Option<&DatabaseAccess> {
        self.permissions
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(database_name))
            .map(|(_, access)| access)
    }
}

/// Port of `CertificateDefinition`: a registered certificate, with the certificate (base64
/// DER). Derefs to its [`CertificateMetadata`].
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CertificateDefinition {
    /// Port of `Certificate`: the certificate, base64 encoded.
    #[serde(default)]
    pub certificate: Option<String>,
    /// Port of `Password`.
    #[serde(default)]
    pub password: Option<String>,
    /// The metadata.
    #[serde(flatten)]
    pub metadata: CertificateMetadata,
}

impl fmt::Debug for CertificateDefinition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CertificateDefinition")
            .field("certificate", &self.certificate)
            .field("password", &self.password.as_ref().map(|_| "***"))
            .field("metadata", &self.metadata)
            .finish()
    }
}

impl Deref for CertificateDefinition {
    type Target = CertificateMetadata;

    fn deref(&self) -> &CertificateMetadata {
        &self.metadata
    }
}

impl DerefMut for CertificateDefinition {
    fn deref_mut(&mut self) -> &mut CertificateMetadata {
        &mut self.metadata
    }
}

/// Port of `CertificateRawData`: what the server returns for a created client certificate,
/// a zip archive with the certificate in several formats.
#[derive(Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct CertificateRawData {
    /// Port of `RawData`: the zip archive.
    pub raw_data: Vec<u8>,
}

impl fmt::Debug for CertificateRawData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CertificateRawData")
            .field("raw_data", &format_args!("{} bytes", self.raw_data.len()))
            .finish()
    }
}

impl CertificateRawData {
    /// The files of the archive (name and content), such as `name.crt`, `name.key` and
    /// `name.pfx`.
    pub fn files(&self) -> Result<Vec<(String, Vec<u8>)>> {
        zip::entries(&self.raw_data)
    }

    /// The certificate and its private key as one PEM (the archive's `.crt` and `.key`
    /// files), ready for [`Certificate::from_pem`](crate::Certificate::from_pem).
    pub fn certificate_pem(&self) -> Result<Vec<u8>> {
        let files = self.files()?;
        let find = |extension: &str| {
            files
                .iter()
                .find(|(name, _)| name.to_ascii_lowercase().ends_with(extension))
                .map(|(_, content)| content.as_slice())
        };
        let (Some(certificate), Some(key)) = (find(".crt"), find(".key")) else {
            return Err(Error::invalid_argument(
                "The certificate archive has no .crt and .key files",
            ));
        };
        let mut pem = certificate.to_vec();
        if !pem.ends_with(b"\n") {
            pem.push(b'\n');
        }
        pem.extend_from_slice(key);
        Ok(pem)
    }
}

/// Port of `ClientCertificateGenerationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ClientCertificateGenerationResult {
    /// Port of `Message`: `Client certificate was generated.`.
    #[serde(default)]
    pub message: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_definitions() {
        let json = r#"{"Certificate":"MIIB","Password":"pw","Name":"cert","SecurityClearance":"Operator","Thumbprint":"ABC","NotAfter":"2024-01-02T03:04:05.0000000Z","NotBefore":null,"Permissions":{"Db":"Admin"},"CollectionSecondaryKeys":["B"],"CollectionPrimaryKey":"A","PublicKeyPinningHash":"hash"}"#;
        let definition: CertificateDefinition = serde_json::from_str(json).unwrap();
        assert_eq!(definition.security_clearance, SecurityClearance::Operator);
        assert_eq!(definition.access_to("db"), Some(&DatabaseAccess::Admin));
        assert!(!format!("{definition:?}").contains("pw"));
        let metadata: CertificateMetadata = serde_json::from_str(
            r#"{"Name":"x","SecurityClearance":"Future","Permissions":null,"CollectionSecondaryKeys":null,"CollectionPrimaryKey":null}"#,
        )
        .unwrap();
        assert_eq!(
            metadata.security_clearance,
            SecurityClearance::Unknown("Future".into())
        );
        assert!(metadata.permissions.is_empty());
    }

    #[test]
    fn extracts_the_pem_from_the_archive() {
        let raw = CertificateRawData {
            raw_data: zip::tests::build(&[
                ("admin.pfx", b"pfx", false),
                (
                    "admin.crt",
                    b"-----BEGIN CERTIFICATE-----\nA\n-----END CERTIFICATE-----",
                    true,
                ),
                (
                    "admin.key",
                    b"-----BEGIN RSA PRIVATE KEY-----\nB\n-----END RSA PRIVATE KEY-----\n",
                    true,
                ),
            ]),
        };
        let pem = String::from_utf8(raw.certificate_pem().unwrap()).unwrap();
        assert!(pem.starts_with("-----BEGIN CERTIFICATE-----"));
        assert!(pem.contains("-----END CERTIFICATE-----\n-----BEGIN RSA PRIVATE KEY-----"));
        assert_eq!(raw.files().unwrap().len(), 3);
        let empty = CertificateRawData {
            raw_data: zip::tests::build(&[("a.txt", b"x", false)]),
        };
        assert!(empty.certificate_pem().is_err());
    }
}
