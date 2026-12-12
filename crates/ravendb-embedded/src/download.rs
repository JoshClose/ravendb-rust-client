//! Getting the server: the official RavenDB package for this platform, downloaded once and
//! unpacked into a cache directory.
//!
//! C# ships the server inside the `RavenDB.Embedded` NuGet package and runs it with the .NET
//! runtime (`RuntimeFrameworkVersionMatcher` picks the runtime version). The packages RavenDB
//! publishes for each platform are self-contained (they include the .NET runtime), so this
//! crate downloads one of those instead and runs `Raven.Server` directly. See
//! `docs/adr/0012-embedded-server.md` for the design.

use crate::error::{Error, Result};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;

/// Where RavenDB's packages are published. The download links on ravendb.net
/// (`https://hibernatingrhinos.com/downloads/RavenDB%20for%20<platform>/<build>`) redirect
/// here, to `RavenDB-<version>-<platform>.<zip|tar.bz2>`.
const DOWNLOAD_BASE: &str = "https://daily-builds.s3.amazonaws.com";

/// The name of the server executable in the package.
const EXECUTABLE: &str = if cfg!(windows) {
    "Raven.Server.exe"
} else {
    "Raven.Server"
};

/// A platform RavenDB publishes a server package for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Platform {
    /// The platform part of the package name, such as `windows-x64`.
    pub(crate) name: &'static str,
    /// The package format.
    pub(crate) archive: ArchiveKind,
}

/// The package format: `.zip` on Windows, `.tar.bz2` elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArchiveKind {
    Zip,
    TarBz2,
}

impl ArchiveKind {
    fn extension(self) -> &'static str {
        match self {
            ArchiveKind::Zip => "zip",
            ArchiveKind::TarBz2 => "tar.bz2",
        }
    }
}

impl Platform {
    /// The package for an operating system and CPU, as `std::env::consts` names them.
    pub(crate) fn for_target(os: &str, arch: &str) -> Result<Platform> {
        let (name, archive) = match (os, arch) {
            ("windows", "x86_64") => ("windows-x64", ArchiveKind::Zip),
            ("windows", "aarch64") => ("windows-arm64", ArchiveKind::Zip),
            ("windows", "x86") => ("windows-x86", ArchiveKind::Zip),
            ("linux", "x86_64") => ("linux-x64", ArchiveKind::TarBz2),
            ("linux", "aarch64") => ("linux-arm64", ArchiveKind::TarBz2),
            // RavenDB's 32-bit ARM Linux package.
            ("linux", "arm") => ("raspberry-pi", ArchiveKind::TarBz2),
            ("macos", "x86_64") => ("macos-x64", ArchiveKind::TarBz2),
            ("macos", "aarch64") => ("macos-arm64", ArchiveKind::TarBz2),
            _ => {
                return Err(Error::UnsupportedPlatform {
                    os: os.to_owned(),
                    arch: arch.to_owned(),
                });
            }
        };
        Ok(Platform { name, archive })
    }

    /// The package for the platform this program runs on.
    pub(crate) fn current() -> Result<Platform> {
        Platform::for_target(std::env::consts::OS, std::env::consts::ARCH)
    }

    /// The package's download URL for a server release.
    pub(crate) fn download_url(self, version: &str) -> String {
        format!(
            "{DOWNLOAD_BASE}/RavenDB-{version}-{}.{}",
            self.name,
            self.archive.extension()
        )
    }
}

/// The official download URL of the RavenDB server package for `version` (such as `6.2.24`)
/// on this platform: a `.zip` on Windows and a `.tar.bz2` on Linux and macOS.
///
/// These are the files the download links on ravendb.net point to. Fails with
/// [`Error::UnsupportedPlatform`] where RavenDB publishes no package.
///
/// ```
/// # fn main() -> ravendb_embedded::Result<()> {
/// let url = ravendb_embedded::download_url(ravendb_embedded::SERVER_VERSION)?;
/// assert!(url.starts_with("https://"));
/// # Ok(()) }
/// ```
pub fn download_url(version: &str) -> Result<String> {
    Ok(Platform::current()?.download_url(version))
}

/// The default server directory: one per version and platform under the user's cache
/// directory, so each release is downloaded once per machine.
pub(crate) fn default_server_directory(version: &str) -> Result<PathBuf> {
    let platform = Platform::current()?;
    let cache = user_cache_dir().ok_or_else(|| {
        Error::InvalidOptions(
            "no user cache directory (LOCALAPPDATA, XDG_CACHE_HOME or HOME) is set; set \
             ServerOptions::server_directory"
                .to_owned(),
        )
    })?;
    Ok(cache
        .join("ravendb-embedded")
        .join(version)
        .join(platform.name))
}

/// `%LOCALAPPDATA%` on Windows, `~/Library/Caches` on macOS, `$XDG_CACHE_HOME` or
/// `~/.cache` elsewhere.
fn user_cache_dir() -> Option<PathBuf> {
    let env = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        env("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|home| home.join("Library").join("Caches"))
    } else {
        env("XDG_CACHE_HOME").or_else(|| env("HOME").map(|home| home.join(".cache")))
    }
}

/// The server executable in `directory`, which may hold it directly or the package's own
/// layout (`Server/` in the Windows package, `RavenDB/Server/` in the others).
pub(crate) fn find_server_executable(directory: &Path) -> Option<PathBuf> {
    [
        directory.to_path_buf(),
        directory.join("Server"),
        directory.join("RavenDB").join("Server"),
    ]
    .into_iter()
    .map(|dir| dir.join(EXECUTABLE))
    .find(|path| path.is_file())
}

/// The server executable in `directory`, downloading and unpacking the package from `url`
/// into it first if it holds no server.
pub(crate) async fn ensure_server(directory: &Path, url: &str) -> Result<PathBuf> {
    if let Some(executable) = find_server_executable(directory) {
        return Ok(executable);
    }
    let platform = Platform::current()?;
    let parent = directory.parent().unwrap_or_else(|| Path::new("."));
    tokio::fs::create_dir_all(parent)
        .await
        .map_err(|e| Error::io(format!("creating {}", parent.display()), e))?;

    // Download and unpack next to the target, then move the server into place, so an
    // interrupted download never leaves a half-unpacked server behind.
    let staging = parent.join(format!(
        ".{}.download-{}-{}",
        directory
            .file_name()
            .map_or_else(|| "server".into(), |n| n.to_string_lossy()),
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let result = download_and_install(directory, &staging, url, platform.archive).await;
    // The staging directory holds the archive and whatever was not moved.
    let _ = tokio::fs::remove_dir_all(&staging).await;
    result
}

async fn download_and_install(
    directory: &Path,
    staging: &Path,
    url: &str,
    archive_kind: ArchiveKind,
) -> Result<PathBuf> {
    let unpacked = staging.join("unpacked");
    tokio::fs::create_dir_all(&unpacked)
        .await
        .map_err(|e| Error::io(format!("creating {}", unpacked.display()), e))?;
    let archive = staging.join(format!("package.{}", archive_kind.extension()));
    download(url, &archive).await?;

    let (from, to) = (archive.clone(), unpacked.clone());
    tokio::task::spawn_blocking(move || unpack(&from, &to, archive_kind))
        .await
        .map_err(|e| Error::Extract {
            archive: archive.clone(),
            message: e.to_string(),
        })??;
    if find_server_executable(&unpacked).is_none() {
        return Err(Error::Extract {
            archive,
            message: format!("the package holds no {EXECUTABLE}"),
        });
    }

    match tokio::fs::rename(&unpacked, directory).await {
        Ok(()) => {}
        Err(_) if directory.is_dir() => {
            // Another process installed the server meanwhile, or the directory already
            // existed (empty or holding other files): move the package's entries into it.
            if find_server_executable(directory).is_none() {
                move_entries(&unpacked, directory).await?;
            }
        }
        Err(e) => {
            return Err(Error::io(
                format!("moving the server into {}", directory.display()),
                e,
            ));
        }
    }
    tracing::info!(directory = %directory.display(), "the RavenDB server is ready");
    find_server_executable(directory).ok_or_else(|| Error::Extract {
        archive: archive.clone(),
        message: format!("{EXECUTABLE} is missing from {}", directory.display()),
    })
}

/// Moves every entry of `from` into `to`, keeping entries `to` already has.
async fn move_entries(from: &Path, to: &Path) -> Result<()> {
    let mut entries = tokio::fs::read_dir(from)
        .await
        .map_err(|e| Error::io(format!("reading {}", from.display()), e))?;
    while let Some(entry) = entries
        .next_entry()
        .await
        .map_err(|e| Error::io(format!("reading {}", from.display()), e))?
    {
        let target = to.join(entry.file_name());
        if tokio::fs::symlink_metadata(&target).await.is_ok() {
            continue;
        }
        tokio::fs::rename(entry.path(), &target)
            .await
            .map_err(|e| Error::io(format!("moving the server into {}", to.display()), e))?;
    }
    Ok(())
}

/// Streams `url` into the file `to`.
async fn download(url: &str, to: &Path) -> Result<()> {
    let failed = |message: String| Error::Download {
        url: url.to_owned(),
        message,
    };
    tracing::info!(url, "downloading the RavenDB server");
    let client = reqwest::Client::builder()
        .user_agent(concat!("ravendb-embedded/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| failed(e.to_string()))?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|e| failed(e.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(failed(format!(
            "the server answered {status}; is the version right?"
        )));
    }
    let expected = response.content_length();
    let mut file = tokio::fs::File::create(to)
        .await
        .map_err(|e| Error::io(format!("creating {}", to.display()), e))?;
    let mut received: u64 = 0;
    while let Some(chunk) = response.chunk().await.map_err(|e| failed(e.to_string()))? {
        received += chunk.len() as u64;
        file.write_all(&chunk)
            .await
            .map_err(|e| Error::io(format!("writing {}", to.display()), e))?;
    }
    file.flush()
        .await
        .map_err(|e| Error::io(format!("writing {}", to.display()), e))?;
    if let Some(expected) = expected
        && expected != received
    {
        return Err(failed(format!("received {received} bytes of {expected}")));
    }
    tracing::info!(url, bytes = received, "downloaded the RavenDB server");
    Ok(())
}

/// Unpacks a package. Both readers refuse entries that would land outside `to`.
pub(crate) fn unpack(archive: &Path, to: &Path, kind: ArchiveKind) -> Result<()> {
    let failed = |message: String| Error::Extract {
        archive: archive.to_path_buf(),
        message,
    };
    let file = std::fs::File::open(archive)
        .map_err(|e| Error::io(format!("opening {}", archive.display()), e))?;
    let reader = std::io::BufReader::new(file);
    match kind {
        ArchiveKind::Zip => {
            let mut zip = zip::ZipArchive::new(reader).map_err(|e| failed(e.to_string()))?;
            zip.extract(to).map_err(|e| failed(e.to_string()))
        }
        ArchiveKind::TarBz2 => {
            let mut tar = tar::Archive::new(bzip2::read::MultiBzDecoder::new(reader));
            tar.set_preserve_mtime(false);
            tar.unpack(to).map_err(|e| failed(e.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ravendb-embedded-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn names_the_official_packages() {
        let url = |os, arch| {
            Platform::for_target(os, arch)
                .unwrap()
                .download_url("6.2.24")
        };
        assert_eq!(
            url("windows", "x86_64"),
            "https://daily-builds.s3.amazonaws.com/RavenDB-6.2.24-windows-x64.zip"
        );
        assert_eq!(
            url("linux", "x86_64"),
            "https://daily-builds.s3.amazonaws.com/RavenDB-6.2.24-linux-x64.tar.bz2"
        );
        assert_eq!(
            url("linux", "aarch64"),
            "https://daily-builds.s3.amazonaws.com/RavenDB-6.2.24-linux-arm64.tar.bz2"
        );
        assert_eq!(
            url("linux", "arm"),
            "https://daily-builds.s3.amazonaws.com/RavenDB-6.2.24-raspberry-pi.tar.bz2"
        );
        assert_eq!(
            url("macos", "aarch64"),
            "https://daily-builds.s3.amazonaws.com/RavenDB-6.2.24-macos-arm64.tar.bz2"
        );
        assert_eq!(
            url("windows", "aarch64"),
            "https://daily-builds.s3.amazonaws.com/RavenDB-6.2.24-windows-arm64.zip"
        );
        let error = Platform::for_target("freebsd", "x86_64").unwrap_err();
        assert!(
            matches!(error, Error::UnsupportedPlatform { .. }),
            "{error}"
        );
    }

    #[test]
    fn finds_the_executable_in_each_layout() {
        let root = temp_dir("layouts");
        assert_eq!(find_server_executable(&root), None);
        for layout in ["flat", "Server", "RavenDB/Server"] {
            let base = root.join(layout.replace('/', "_"));
            let dir = if layout == "flat" {
                base.clone()
            } else {
                base.join(layout)
            };
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(EXECUTABLE), b"").unwrap();
            assert_eq!(find_server_executable(&base), Some(dir.join(EXECUTABLE)));
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn unpacks_zip_packages() {
        let dir = temp_dir("zip");
        let archive = dir.join("package.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(format!("Server/{EXECUTABLE}"), options)
            .unwrap();
        zip.write_all(b"server").unwrap();
        zip.finish().unwrap();

        let to = dir.join("unpacked");
        unpack(&archive, &to, ArchiveKind::Zip).unwrap();
        let executable = find_server_executable(&to).unwrap();
        assert_eq!(std::fs::read(executable).unwrap(), b"server");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unpacks_tar_bz2_packages() {
        let dir = temp_dir("tarbz2");
        let archive = dir.join("package.tar.bz2");
        let encoder = bzip2::write::BzEncoder::new(
            std::fs::File::create(&archive).unwrap(),
            bzip2::Compression::fast(),
        );
        let mut tar = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(6);
        header.set_mode(0o755);
        header.set_cksum();
        tar.append_data(
            &mut header,
            format!("RavenDB/Server/{EXECUTABLE}"),
            &b"server"[..],
        )
        .unwrap();
        tar.into_inner().unwrap().finish().unwrap();

        let to = dir.join("unpacked");
        unpack(&archive, &to, ArchiveKind::TarBz2).unwrap();
        let executable = find_server_executable(&to).unwrap();
        assert_eq!(std::fs::read(&executable).unwrap(), b"server");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&executable).unwrap().permissions().mode();
            assert_ne!(mode & 0o111, 0, "the executable bit survives");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_corrupt_package_is_an_extract_error() {
        let dir = temp_dir("corrupt");
        let archive = dir.join("package.zip");
        std::fs::write(&archive, b"not a zip").unwrap();
        let error = unpack(&archive, &dir.join("unpacked"), ArchiveKind::Zip).unwrap_err();
        assert!(matches!(error, Error::Extract { .. }), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_default_directory_is_per_version_and_platform() {
        let Ok(dir) = default_server_directory("6.2.24") else {
            return; // no cache directory in this environment
        };
        let platform = Platform::current().unwrap();
        assert!(dir.ends_with(Path::new("ravendb-embedded/6.2.24").join(platform.name)));
    }
}
