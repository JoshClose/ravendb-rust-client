//! Port of `Raven.Client/Documents/Operations/Backups/BackupType.cs`, `BackupTaskType.cs` and
//! `BackupUploadMode.cs`.

use crate::util::macros::server_enum;

server_enum! {
    /// Port of `BackupType`.
    pub enum BackupType {
        /// `Backup`: a logical backup (documents, indexes definitions, …) that can be full or
        /// incremental.
        Backup,
        /// `Snapshot`: a binary copy of the database files, with built indexes (needs a
        /// license that allows it).
        Snapshot,
    }
}

server_enum! {
    /// Port of `BackupTaskType`.
    pub enum BackupTaskType {
        /// `Periodic`: a scheduled backup task.
        Periodic,
        /// `OneTime`: a backup started with
        /// [`BackupOperation`](super::BackupOperation).
        OneTime,
    }
}

server_enum! {
    /// Port of `BackupUploadMode`.
    pub enum BackupUploadMode {
        /// `Default`: the backup is written to a local file, then uploaded.
        Default,
        /// `DirectUpload`: the backup streams straight to the cloud destination.
        DirectUpload,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_the_csharp_names() {
        assert_eq!(BackupType::default(), BackupType::Backup);
        assert_eq!(
            serde_json::to_string(&BackupType::Snapshot).unwrap(),
            "\"Snapshot\""
        );
        assert_eq!(
            serde_json::from_str::<BackupTaskType>("\"OneTime\"").unwrap(),
            BackupTaskType::OneTime
        );
        assert_eq!(BackupUploadMode::default(), BackupUploadMode::Default);
        assert_eq!(
            serde_json::from_str::<BackupUploadMode>("\"Later\"").unwrap(),
            BackupUploadMode::Unknown("Later".into())
        );
    }
}
