//! Port of `Raven.Client/Documents/Operations/Backups/BackupEncryptionSettings.cs`.

use crate::util::macros::{debug_with_secrets, server_enum};
use serde::{Deserialize, Serialize};

server_enum! {
    /// Port of `EncryptionMode`: how a backup is encrypted.
    pub enum EncryptionMode {
        /// `None`: not encrypted.
        None,
        /// `UseDatabaseKey`: with the key of the (encrypted) database.
        UseDatabaseKey,
        /// `UseProvidedKey`: with [`BackupEncryptionSettings::key`].
        UseProvidedKey,
    }
}

/// Port of `BackupEncryptionSettings`: the encryption of a backup, or of the backup to
/// restore. The key never appears in `Debug` output.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct BackupEncryptionSettings {
    /// Port of `Key`: a base64 256-bit key, for [`EncryptionMode::UseProvidedKey`].
    #[serde(default)]
    pub key: Option<String>,
    /// Port of `EncryptionMode`.
    #[serde(default)]
    pub encryption_mode: EncryptionMode,
}

debug_with_secrets!(BackupEncryptionSettings { encryption_mode } secrets { key });

impl BackupEncryptionSettings {
    /// Settings encrypting with `key` ([`EncryptionMode::UseProvidedKey`]).
    pub fn with_key(key: impl Into<String>) -> Self {
        Self {
            key: Some(key.into()),
            encryption_mode: EncryptionMode::UseProvidedKey,
        }
    }

    /// Settings encrypting with the database's own key ([`EncryptionMode::UseDatabaseKey`]).
    pub fn with_database_key() -> Self {
        Self {
            key: None,
            encryption_mode: EncryptionMode::UseDatabaseKey,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_does_not_show_in_debug_output() {
        let debug = format!("{:?}", BackupEncryptionSettings::with_key("c2VjcmV0"));
        assert!(!debug.contains("c2VjcmV0"), "{debug}");
        assert!(debug.contains("UseProvidedKey"), "{debug}");
    }
}
