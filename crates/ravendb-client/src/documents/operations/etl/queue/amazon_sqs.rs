//! Port of `Raven.Client/Documents/Operations/ETL/Queue/AmazonSqsConnectionSettings.cs`
//! (`AmazonSqsConnectionSettings` and `AmazonSqsCredentials`).
//!
//! Not ported: `ToAuditJson` (server-side logging).

use crate::util::macros::debug_with_secrets;
use serde::{Deserialize, Serialize};

fn is_blank(value: &Option<String>) -> bool {
    value.as_deref().is_none_or(|v| v.trim().is_empty())
}

/// Port of `AmazonSqsConnectionSettings`: how to reach Amazon SQS, with exactly one of basic
/// credentials or passwordless access (the server's AWS identity).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AmazonSqsConnectionSettings {
    /// Port of `Basic`: an access key, a secret key and a region.
    pub basic: Option<AmazonSqsCredentials>,
    /// Port of `Passwordless`: use the server's AWS identity.
    pub passwordless: bool,
    /// Port of the internal `UseEmulator` (RavenDB's own tests), written as C# writes it.
    use_emulator: bool,
}

impl AmazonSqsConnectionSettings {
    /// Settings with basic credentials.
    pub fn with_basic(credentials: AmazonSqsCredentials) -> Self {
        Self {
            basic: Some(credentials),
            ..Self::default()
        }
    }

    /// Settings that use the server's AWS identity.
    pub fn passwordless() -> Self {
        Self {
            passwordless: true,
            ..Self::default()
        }
    }

    /// Port of `IsValidConnection`: exactly one way to connect is set, and it is complete.
    pub fn is_valid_connection(&self) -> bool {
        let provided = usize::from(self.basic.is_some())
            + usize::from(self.passwordless)
            + usize::from(self.use_emulator);
        provided == 1
            && self
                .basic
                .as_ref()
                .is_none_or(AmazonSqsCredentials::is_valid)
    }

    /// Port of `GetQueueUrl`: the fixed part of the queue URLs (`https://queue.amazonaws.com/`),
    /// or, for the internal emulator setting, the URL in the `RAVEN_AMAZON_SQS_EMULATOR_URL`
    /// environment variable (`None` when it isn't set).
    pub fn queue_url(&self) -> Option<String> {
        if self.use_emulator {
            std::env::var("RAVEN_AMAZON_SQS_EMULATOR_URL").ok()
        } else {
            Some("https://queue.amazonaws.com/".to_owned())
        }
    }
}

/// Port of `AmazonSqsCredentials`. `Debug` hides the secret key.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AmazonSqsCredentials {
    /// Port of `AccessKey`.
    pub access_key: Option<String>,
    /// Port of `SecretKey`.
    pub secret_key: Option<String>,
    /// Port of `RegionName`: for example `us-east-1`.
    pub region_name: Option<String>,
}

debug_with_secrets!(AmazonSqsCredentials {
    access_key,
    region_name,
} secrets {
    secret_key,
});

impl AmazonSqsCredentials {
    /// Credentials with the access key `access_key` and its secret, in `region_name`.
    pub fn new(
        access_key: impl Into<String>,
        secret_key: impl Into<String>,
        region_name: impl Into<String>,
    ) -> Self {
        Self {
            access_key: Some(access_key.into()),
            secret_key: Some(secret_key.into()),
            region_name: Some(region_name.into()),
        }
    }

    /// Port of `IsValid`: every field is set.
    pub fn is_valid(&self) -> bool {
        !is_blank(&self.access_key) && !is_blank(&self.secret_key) && !is_blank(&self.region_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_exactly_one_complete_way_to_connect() {
        let credentials = AmazonSqsCredentials::new("access", "secret", "us-east-1");
        assert!(AmazonSqsConnectionSettings::with_basic(credentials.clone()).is_valid_connection());
        assert!(AmazonSqsConnectionSettings::passwordless().is_valid_connection());
        assert!(!AmazonSqsConnectionSettings::default().is_valid_connection());

        let mut both = AmazonSqsConnectionSettings::with_basic(credentials);
        both.passwordless = true;
        assert!(!both.is_valid_connection());

        let incomplete = AmazonSqsCredentials {
            region_name: Some(" ".to_owned()),
            ..AmazonSqsCredentials::new("access", "secret", "")
        };
        assert!(!AmazonSqsConnectionSettings::with_basic(incomplete).is_valid_connection());
    }

    #[test]
    fn queue_url_is_the_fixed_part() {
        assert_eq!(
            AmazonSqsConnectionSettings::passwordless()
                .queue_url()
                .as_deref(),
            Some("https://queue.amazonaws.com/")
        );
    }

    #[test]
    fn debug_hides_the_secret_key() {
        let credentials = AmazonSqsCredentials::new("access", "very-secret", "us-east-1");
        let debug = format!("{credentials:?}");
        assert!(debug.contains("access"));
        assert!(!debug.contains("very-secret"));
    }
}
