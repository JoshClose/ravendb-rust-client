//! Port of `Raven.Client/Documents/Smuggler/BackupUtils.cs` and
//! `PeriodicBackupFileExtensionComparer.cs`: recognizing backup files and ordering them for
//! [`DatabaseSmuggler::import_incremental`](super::DatabaseSmuggler::import_incremental).

use crate::constants::documents::periodic_backup;
use std::cmp::Ordering;
use std::path::Path;
use std::time::SystemTime;

const LEGACY_INCREMENTAL_BACKUP_EXTENSION: &str = ".ravendb-incremental-dump";
const LEGACY_FULL_BACKUP_EXTENSION: &str = ".ravendb-full-dump";

/// The extension with its dot, as .NET's `Path.GetExtension` returns it (empty when none).
fn extension(path: &Path) -> String {
    path.extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default()
}

fn is_one_of(extension: &str, candidates: &[&str]) -> bool {
    candidates
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(extension))
}

/// Port of `IsBackupFile`: a full or incremental backup (encrypted or not, or a legacy
/// dump), by extension, ignoring case.
pub(crate) fn is_backup_file(path: &Path) -> bool {
    is_one_of(
        &extension(path),
        &[
            periodic_backup::INCREMENTAL_BACKUP_EXTENSION,
            periodic_backup::ENCRYPTED_INCREMENTAL_BACKUP_EXTENSION,
            periodic_backup::FULL_BACKUP_EXTENSION,
            periodic_backup::ENCRYPTED_FULL_BACKUP_EXTENSION,
            LEGACY_INCREMENTAL_BACKUP_EXTENSION,
            LEGACY_FULL_BACKUP_EXTENSION,
        ],
    )
}

/// Port of `PeriodicBackupFileExtensionComparer` as a sort key: full backups and snapshots
/// sort before the other files of the same name.
///
/// The C# comparer isn't a total order (two incremental extensions each compare greater
/// than the other); this key gives the same order wherever the comparer is consistent.
fn extension_rank(extension: &str) -> u8 {
    if is_one_of(
        extension,
        &[
            periodic_backup::ENCRYPTED_SNAPSHOT_EXTENSION,
            periodic_backup::FULL_BACKUP_EXTENSION,
            periodic_backup::SNAPSHOT_EXTENSION,
            periodic_backup::ENCRYPTED_FULL_BACKUP_EXTENSION,
        ],
    ) {
        0
    } else {
        1
    }
}

/// The file name without its extension (.NET's `Path.GetFileNameWithoutExtension`).
fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Port of `OrderBackups`: by file name without the extension, then full backups before
/// incremental ones, then by the last write time (`last_write` returns it).
pub(crate) fn compare_backups(
    a: &Path,
    b: &Path,
    last_write: &impl Fn(&Path) -> Option<SystemTime>,
) -> Ordering {
    stem(a)
        .cmp(&stem(b))
        .then_with(|| extension_rank(&extension(a)).cmp(&extension_rank(&extension(b))))
        .then_with(|| last_write(a).cmp(&last_write(b)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    // Port of the "can sort files" test of the Node.js client's test/Ported/SmugglerTest.ts.
    #[test]
    fn can_sort_files() {
        let mut files: Vec<PathBuf> = [
            "2018-11-08-10-47.ravendb-incremental-backup",
            "2018-11-08-10-46.ravendb-incremental-backup",
            "2018-11-08-10-46.ravendb-full-backup",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        files.sort_by(|a, b| compare_backups(a, b, &|_| None));
        assert_eq!(
            files,
            [
                PathBuf::from("2018-11-08-10-46.ravendb-full-backup"),
                PathBuf::from("2018-11-08-10-46.ravendb-incremental-backup"),
                PathBuf::from("2018-11-08-10-47.ravendb-incremental-backup"),
            ]
        );
    }

    #[test]
    fn recognizes_backup_files() {
        assert!(is_backup_file(Path::new("a.ravendb-full-backup")));
        assert!(is_backup_file(Path::new(
            "dir/a.RAVENDB-INCREMENTAL-BACKUP"
        )));
        assert!(is_backup_file(Path::new("a.ravendb-encrypted-full-backup")));
        assert!(is_backup_file(Path::new("a.ravendb-full-dump")));
        assert!(is_backup_file(Path::new("a.ravendb-incremental-dump")));
        assert!(!is_backup_file(Path::new("a.ravendb-snapshot")));
        assert!(!is_backup_file(Path::new("a.ravendbdump")));
        assert!(!is_backup_file(Path::new("a.ravendb-full-backup.part1")));
        assert!(!is_backup_file(Path::new("no-extension")));
    }
}
