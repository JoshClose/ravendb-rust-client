//! Port of `Raven.Client/Documents/Operations/ETL/Queue/AzureQueueStorageConnectionSettings.cs`
//! (`AzureQueueStorageConnectionSettings`, `EntraId` and `Passwordless`).

use crate::documents::operations::etl::sql::connection_string_value;
use crate::exceptions::{Error, Result};
use crate::util::macros::debug_with_secrets;
use serde::{Deserialize, Serialize};

fn is_blank(value: &Option<String>) -> bool {
    value.as_deref().is_none_or(|v| v.trim().is_empty())
}

/// Port of `AzureQueueStorageConnectionSettings`: how to reach Azure Queue Storage, with
/// exactly one of a connection string, Entra ID credentials or passwordless (managed
/// identity) access. `Debug` hides the connection string and the client secret.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AzureQueueStorageConnectionSettings {
    /// Port of `EntraId`.
    pub entra_id: Option<EntraId>,
    /// Port of `ConnectionString`: a storage account connection string.
    pub connection_string: Option<String>,
    /// Port of `Passwordless`.
    pub passwordless: Option<Passwordless>,
}

debug_with_secrets!(AzureQueueStorageConnectionSettings {
    entra_id,
    passwordless,
} secrets {
    connection_string,
});

impl AzureQueueStorageConnectionSettings {
    /// Settings with a storage account connection string.
    pub fn with_connection_string(connection_string: impl Into<String>) -> Self {
        Self {
            connection_string: Some(connection_string.into()),
            ..Self::default()
        }
    }

    /// Settings with Entra ID credentials.
    pub fn with_entra_id(entra_id: EntraId) -> Self {
        Self {
            entra_id: Some(entra_id),
            ..Self::default()
        }
    }

    /// Settings with passwordless access to the storage account `storage_account_name`.
    pub fn passwordless(storage_account_name: impl Into<String>) -> Self {
        Self {
            passwordless: Some(Passwordless::new(storage_account_name)),
            ..Self::default()
        }
    }

    /// Port of `IsValidConnection`: exactly one way to connect is set, and it is complete.
    pub fn is_valid_connection(&self) -> bool {
        let provided = usize::from(self.entra_id.is_some())
            + usize::from(!is_blank(&self.connection_string))
            + usize::from(self.passwordless.is_some());
        if provided != 1 {
            return false;
        }
        if self.entra_id.as_ref().is_some_and(|e| !e.is_valid()) {
            return false;
        }
        if self.passwordless.as_ref().is_some_and(|p| !p.is_valid()) {
            return false;
        }
        match self.connection_string.as_deref() {
            Some(cs) if !cs.trim().is_empty() => storage_url_of(cs).is_ok(),
            _ => true,
        }
    }

    /// Port of `GetStorageUrl`: the queue service URL, from the connection string or the
    /// storage account name. Fails, as C# throws, when the connection string lacks the
    /// protocol, the queue endpoint (for `http`) or the account name.
    pub fn storage_url(&self) -> Result<String> {
        if let Some(connection_string) = &self.connection_string {
            return storage_url_of(connection_string);
        }
        let account = if let Some(entra_id) = &self.entra_id {
            entra_id.storage_account_name.as_deref()
        } else if let Some(passwordless) = &self.passwordless {
            passwordless.storage_account_name.as_deref()
        } else {
            None
        };
        Ok(format!(
            "https://{}.queue.core.windows.net/",
            account.unwrap_or_default()
        ))
    }
}

// Port of AssertValidConnectionStringAndGetUrl.
fn storage_url_of(connection_string: &str) -> Result<String> {
    let error = |message: &str| {
        Error::invalid_argument(format!("{message} (Parameter 'ConnectionString')"))
    };
    let value = |key: &str| {
        connection_string_value(connection_string, &[key]).filter(|v| !v.trim().is_empty())
    };
    let protocol = value("DefaultEndpointsProtocol")
        .ok_or_else(|| error("Protocol not found in the connection string"))?;
    if protocol == "http" {
        return value("QueueEndpoint")
            .ok_or_else(|| error("Queue endpoint not found in the connection string"));
    }
    let account = value("AccountName")
        .ok_or_else(|| error("Storage account name not found in the connection string"))?;
    Ok(format!("https://{account}.queue.core.windows.net/"))
}

/// Port of `EntraId`: an Entra ID (Azure AD) application's credentials. `Debug` hides the
/// client secret.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct EntraId {
    /// Port of `StorageAccountName`.
    pub storage_account_name: Option<String>,
    /// Port of `TenantId`.
    pub tenant_id: Option<String>,
    /// Port of `ClientId`.
    pub client_id: Option<String>,
    /// Port of `ClientSecret`.
    pub client_secret: Option<String>,
}

debug_with_secrets!(EntraId {
    storage_account_name,
    tenant_id,
    client_id,
} secrets {
    client_secret,
});

impl EntraId {
    /// Credentials of the application `client_id` in `tenant_id`, for the storage account
    /// `storage_account_name`.
    pub fn new(
        storage_account_name: impl Into<String>,
        tenant_id: impl Into<String>,
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
    ) -> Self {
        Self {
            storage_account_name: Some(storage_account_name.into()),
            tenant_id: Some(tenant_id.into()),
            client_id: Some(client_id.into()),
            client_secret: Some(client_secret.into()),
        }
    }

    /// Port of `IsValid`: every field is set.
    pub fn is_valid(&self) -> bool {
        !is_blank(&self.storage_account_name)
            && !is_blank(&self.tenant_id)
            && !is_blank(&self.client_id)
            && !is_blank(&self.client_secret)
    }
}

/// Port of `Passwordless`: access with the machine's identity.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct Passwordless {
    /// Port of `StorageAccountName`.
    pub storage_account_name: Option<String>,
}

impl Passwordless {
    /// Passwordless access to the storage account `storage_account_name`.
    pub fn new(storage_account_name: impl Into<String>) -> Self {
        Self {
            storage_account_name: Some(storage_account_name.into()),
        }
    }

    /// Port of `IsValid`: the account name is set.
    pub fn is_valid(&self) -> bool {
        !is_blank(&self.storage_account_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_connection_as_csharp() {
        let cs = "DefaultEndpointsProtocol=https;AccountName=acc;AccountKey=key";
        let settings = AzureQueueStorageConnectionSettings::with_connection_string(cs);
        assert!(settings.is_valid_connection());
        assert_eq!(
            settings.storage_url().unwrap(),
            "https://acc.queue.core.windows.net/"
        );

        let local = AzureQueueStorageConnectionSettings::with_connection_string(
            "DefaultEndpointsProtocol=http;QueueEndpoint=http://127.0.0.1:10001/devstoreaccount1",
        );
        assert_eq!(
            local.storage_url().unwrap(),
            "http://127.0.0.1:10001/devstoreaccount1"
        );

        let no_protocol =
            AzureQueueStorageConnectionSettings::with_connection_string("AccountName=acc");
        assert!(!no_protocol.is_valid_connection());
        assert_eq!(
            no_protocol.storage_url().unwrap_err().to_string(),
            Error::invalid_argument(
                "Protocol not found in the connection string (Parameter 'ConnectionString')"
            )
            .to_string()
        );

        let entra =
            AzureQueueStorageConnectionSettings::with_entra_id(EntraId::new("acc", "t", "c", "s"));
        assert!(entra.is_valid_connection());
        assert_eq!(
            entra.storage_url().unwrap(),
            "https://acc.queue.core.windows.net/"
        );
        let mut incomplete = entra.clone();
        incomplete.entra_id.as_mut().unwrap().client_secret = Some(" ".into());
        assert!(!incomplete.is_valid_connection());

        let both = AzureQueueStorageConnectionSettings {
            passwordless: Some(Passwordless::new("acc")),
            ..settings
        };
        assert!(!both.is_valid_connection());
        assert!(AzureQueueStorageConnectionSettings::passwordless("acc").is_valid_connection());
        assert!(!AzureQueueStorageConnectionSettings::default().is_valid_connection());
    }
}
