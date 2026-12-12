//! Port of `Raven.Client/Documents/Operations/ETL/Queue/AzureServiceBusConnectionSettings.cs`
//! (`AzureServiceBusConnectionSettings`, `AzureServiceBusEntraId` and
//! `AzureServiceBusPasswordless`).
//!
//! Not ported: `ToJson`, which leaves out unset settings (the server's form, which reads back
//! the same), and `ToAuditJson` (server-side logging).

use crate::exceptions::{Error, Result};
use crate::util::macros::debug_with_secrets;
use serde::{Deserialize, Serialize};

fn is_blank(value: &Option<String>) -> bool {
    value.as_deref().is_none_or(|v| v.trim().is_empty())
}

/// Port of `AzureServiceBusConnectionSettings`: how to reach an Azure Service Bus namespace,
/// with exactly one of a connection string, Entra ID credentials or passwordless (managed
/// identity) access. `Debug` hides the connection string.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AzureServiceBusConnectionSettings {
    /// Port of `ConnectionString`: a Service Bus connection string
    /// (`Endpoint=sb://…;SharedAccessKeyName=…;SharedAccessKey=…`).
    pub connection_string: Option<String>,
    /// Port of `EntraId`.
    pub entra_id: Option<AzureServiceBusEntraId>,
    /// Port of `Passwordless`.
    pub passwordless: Option<AzureServiceBusPasswordless>,
}

debug_with_secrets!(AzureServiceBusConnectionSettings {
    entra_id,
    passwordless,
} secrets {
    connection_string,
});

impl AzureServiceBusConnectionSettings {
    /// Settings with a Service Bus connection string.
    pub fn with_connection_string(connection_string: impl Into<String>) -> Self {
        Self {
            connection_string: Some(connection_string.into()),
            ..Self::default()
        }
    }

    /// Settings with Entra ID credentials.
    pub fn with_entra_id(entra_id: AzureServiceBusEntraId) -> Self {
        Self {
            entra_id: Some(entra_id),
            ..Self::default()
        }
    }

    /// Settings with passwordless access to the namespace `namespace` (for example
    /// `mynamespace.servicebus.windows.net`).
    pub fn passwordless(namespace: impl Into<String>) -> Self {
        Self {
            passwordless: Some(AzureServiceBusPasswordless::new(namespace)),
            ..Self::default()
        }
    }

    /// Port of `IsValidConnection`: exactly one way to connect is set, and it is complete. A
    /// connection string only has to contain an `sb://` endpoint; the server checks the rest
    /// when it connects.
    pub fn is_valid_connection(&self) -> bool {
        let provided = usize::from(self.entra_id.is_some())
            + usize::from(!is_blank(&self.connection_string))
            + usize::from(self.passwordless.is_some());
        if provided != 1 {
            return false;
        }
        if self
            .entra_id
            .as_ref()
            .is_some_and(AzureServiceBusEntraId::is_valid)
            || self
                .passwordless
                .as_ref()
                .is_some_and(AzureServiceBusPasswordless::is_valid)
        {
            return true;
        }
        self.endpoint().is_some()
    }

    /// Port of `GetServiceBusUrl`: the endpoint of the connection string, or
    /// `sb://{namespace}/`. Fails, as C# throws, when the connection string has no `sb://`
    /// endpoint or nothing names a namespace.
    pub fn service_bus_url(&self) -> Result<String> {
        if !is_blank(&self.connection_string) {
            return self
                .endpoint()
                .map(str::to_owned)
                .ok_or_else(|| Error::invalid_operation("No endpoint provided"));
        }
        let namespace = if let Some(entra_id) = &self.entra_id {
            entra_id.namespace.as_deref()
        } else if let Some(passwordless) = &self.passwordless {
            passwordless.namespace.as_deref()
        } else {
            return Err(Error::invalid_operation("No namespace provided"));
        };
        Ok(format!("sb://{}/", namespace.unwrap_or_default()))
    }

    // Port of TryExtractEndpoint: from `sb://` (any case) to the next `;`.
    fn endpoint(&self) -> Option<&str> {
        let connection_string = self
            .connection_string
            .as_deref()
            .filter(|s| !s.is_empty())?;
        let start = connection_string.to_ascii_lowercase().find("sb://")?;
        let rest = &connection_string[start..];
        Some(rest.find(';').map_or(rest, |end| &rest[..end]))
    }
}

/// Port of `AzureServiceBusEntraId`: an Entra ID (Azure AD) application's credentials.
/// `Debug` hides the client secret.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AzureServiceBusEntraId {
    /// Port of `Namespace`: the fully qualified namespace, for example
    /// `mynamespace.servicebus.windows.net`.
    pub namespace: Option<String>,
    /// Port of `TenantId`.
    pub tenant_id: Option<String>,
    /// Port of `ClientId`.
    pub client_id: Option<String>,
    /// Port of `ClientSecret`.
    pub client_secret: Option<String>,
}

debug_with_secrets!(AzureServiceBusEntraId {
    namespace,
    tenant_id,
    client_id,
} secrets {
    client_secret,
});

impl AzureServiceBusEntraId {
    /// Credentials of the application `client_id` in `tenant_id`, for `namespace`.
    pub fn new(
        namespace: impl Into<String>,
        tenant_id: impl Into<String>,
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
    ) -> Self {
        Self {
            namespace: Some(namespace.into()),
            tenant_id: Some(tenant_id.into()),
            client_id: Some(client_id.into()),
            client_secret: Some(client_secret.into()),
        }
    }

    /// Port of `IsValid`: every field is set.
    pub fn is_valid(&self) -> bool {
        !is_blank(&self.namespace)
            && !is_blank(&self.tenant_id)
            && !is_blank(&self.client_id)
            && !is_blank(&self.client_secret)
    }
}

/// Port of `AzureServiceBusPasswordless`: access with the machine's managed identity.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AzureServiceBusPasswordless {
    /// Port of `Namespace`: the fully qualified namespace.
    pub namespace: Option<String>,
}

impl AzureServiceBusPasswordless {
    /// Passwordless access to `namespace`.
    pub fn new(namespace: impl Into<String>) -> Self {
        Self {
            namespace: Some(namespace.into()),
        }
    }

    /// Port of `IsValid`: the namespace is set.
    pub fn is_valid(&self) -> bool {
        !is_blank(&self.namespace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONNECTION_STRING: &str =
        "Endpoint=sb://ns.servicebus.windows.net/;SharedAccessKeyName=root;SharedAccessKey=key";

    #[test]
    fn needs_exactly_one_complete_way_to_connect() {
        let cs = AzureServiceBusConnectionSettings::with_connection_string(CONNECTION_STRING);
        assert!(cs.is_valid_connection());
        assert!(
            !AzureServiceBusConnectionSettings::with_connection_string("Endpoint=https://x")
                .is_valid_connection()
        );
        assert!(AzureServiceBusConnectionSettings::passwordless("ns").is_valid_connection());
        let entra = AzureServiceBusEntraId::new("ns", "tenant", "client", "secret");
        assert!(
            AzureServiceBusConnectionSettings::with_entra_id(entra.clone()).is_valid_connection()
        );
        assert!(!AzureServiceBusConnectionSettings::default().is_valid_connection());

        let mut both = AzureServiceBusConnectionSettings::with_entra_id(entra);
        both.connection_string = Some(CONNECTION_STRING.to_owned());
        assert!(!both.is_valid_connection());

        // An incomplete Entra ID falls back to the (absent) connection string.
        let incomplete = AzureServiceBusEntraId::new("ns", "tenant", "client", " ");
        assert!(
            !AzureServiceBusConnectionSettings::with_entra_id(incomplete).is_valid_connection()
        );
    }

    #[test]
    fn finds_the_service_bus_url() {
        let cs = AzureServiceBusConnectionSettings::with_connection_string(CONNECTION_STRING);
        assert_eq!(
            cs.service_bus_url().unwrap(),
            "sb://ns.servicebus.windows.net/"
        );
        let no_semicolon =
            AzureServiceBusConnectionSettings::with_connection_string("Endpoint=SB://ns.host/");
        assert_eq!(no_semicolon.service_bus_url().unwrap(), "SB://ns.host/");
        assert_eq!(
            AzureServiceBusConnectionSettings::passwordless("ns.servicebus.windows.net")
                .service_bus_url()
                .unwrap(),
            "sb://ns.servicebus.windows.net/"
        );
        let no_endpoint = AzureServiceBusConnectionSettings::with_connection_string("x=y");
        assert!(no_endpoint.service_bus_url().is_err());
        assert!(
            AzureServiceBusConnectionSettings::default()
                .service_bus_url()
                .is_err()
        );
    }

    #[test]
    fn debug_hides_the_secrets() {
        let mut settings =
            AzureServiceBusConnectionSettings::with_connection_string(CONNECTION_STRING);
        settings.entra_id = Some(AzureServiceBusEntraId::new("ns", "t", "c", "very-secret"));
        let debug = format!("{settings:?}");
        assert!(!debug.contains("SharedAccessKey=key"));
        assert!(!debug.contains("very-secret"));
    }
}
