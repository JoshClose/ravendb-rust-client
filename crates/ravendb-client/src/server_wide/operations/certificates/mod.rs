//! Port of `Raven.Client.ServerWide.Operations.Certificates`: the client certificates
//! registered on a secured server.
//!
//! Not ported: `SecurityClearanceAttribute` (internal, server-side). C# loads certificates as
//! `X509Certificate2`; here certificates are PEM or DER bytes.

mod definition;
mod get;
mod manage;
mod register;
mod zip;

pub use definition::{
    CertificateDefinition, CertificateMetadata, CertificateRawData,
    ClientCertificateGenerationResult, DatabaseAccess, SecurityClearance,
};
pub use get::{
    GetCertificateCommand, GetCertificateMetadataCommand, GetCertificateMetadataOperation,
    GetCertificateOperation, GetCertificatesCommand, GetCertificatesMetadataCommand,
    GetCertificatesMetadataOperation, GetCertificatesOperation,
};
pub use manage::{
    DeleteCertificateCommand, DeleteCertificateOperation, EditClientCertificateCommand,
    EditClientCertificateOperation, EditClientCertificateParameters,
    ReplaceClusterCertificateCommand, ReplaceClusterCertificateOperation,
};
pub use register::{
    CreateClientCertificateCommand, CreateClientCertificateOperation, PutClientCertificateCommand,
    PutClientCertificateOperation,
};
