//! Ports of `Raven.Embedded/ServerOptions.cs` and `Raven.Embedded/DatabaseOptions.cs`.

use crate::server_version::SERVER_VERSION;
use ravendb_client::Certificate;
use ravendb_client::documents::conventions::DocumentConventions;
use ravendb_client::server_wide::DatabaseRecord;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// How to get and start the server: a port of `ServerOptions`.
///
/// C# ships the server inside the `RavenDB.Embedded` NuGet package. This crate downloads the
/// official, self-contained server package for this platform instead (see the crate
/// documentation), so C#'s `FrameworkVersion` and `DotNetPath` have no counterpart.
///
/// ```
/// use ravendb_embedded::{LicensingOptions, ServerOptions};
/// use std::time::Duration;
///
/// let options = ServerOptions::new()
///     .data_directory("target/ravendb-data")
///     .licensing(LicensingOptions::new().eula_accepted(true))
///     .max_server_startup_time_duration(Duration::from_secs(120))
///     .command_line_arg("--Indexing.MapBatchSize=128");
/// # let _ = options;
/// ```
#[derive(Debug, Clone)]
#[must_use]
pub struct ServerOptions {
    pub(crate) server_version: String,
    pub(crate) server_directory: Option<PathBuf>,
    pub(crate) download_url: Option<String>,
    pub(crate) data_directory: Option<PathBuf>,
    pub(crate) logs_path: Option<PathBuf>,
    pub(crate) server_url: Option<String>,
    pub(crate) graceful_shutdown_timeout: Duration,
    pub(crate) process_kill_timeout: Duration,
    pub(crate) max_server_startup_time_duration: Duration,
    pub(crate) command_line_args: Vec<String>,
    pub(crate) licensing: Option<LicensingOptions>,
    pub(crate) security: Option<SecurityOptions>,
}

impl Default for ServerOptions {
    fn default() -> Self {
        Self {
            server_version: SERVER_VERSION.to_owned(),
            server_directory: None,
            download_url: None,
            data_directory: None,
            logs_path: None,
            server_url: None,
            graceful_shutdown_timeout: Duration::from_secs(30),
            process_kill_timeout: Duration::from_secs(5),
            max_server_startup_time_duration: Duration::from_secs(60),
            command_line_args: Vec::new(),
            licensing: Some(LicensingOptions::default()),
            security: None,
        }
    }
}

impl ServerOptions {
    /// The defaults (C#'s `new ServerOptions()`).
    pub fn new() -> Self {
        Self::default()
    }

    /// The server release to download, such as `6.2.24` (default [`SERVER_VERSION`], the
    /// release this crate is synced to). Ignored when
    /// [`server_directory`](Self::server_directory) already holds a server.
    pub fn server_version(mut self, version: impl Into<String>) -> Self {
        self.server_version = version.into();
        self
    }

    /// Port of `ServerDirectory`: where the server lives. If the directory doesn't hold a
    /// server yet (`Raven.Server`, `Raven.Server.exe`, or either inside `Server/` or
    /// `RavenDB/Server/`), the package is downloaded and unpacked into it.
    ///
    /// The default is a directory per version and platform under the user's cache directory
    /// (`%LOCALAPPDATA%`, `~/Library/Caches` or `$XDG_CACHE_HOME`), such as
    /// `…/ravendb-embedded/6.2.24/windows-x64`, so the download happens once per machine.
    pub fn server_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.server_directory = Some(directory.into());
        self
    }

    /// Downloads the server package from this URL instead of RavenDB's download location, for
    /// a mirror or an internal copy of the same package (a `.zip` on Windows, a `.tar.bz2`
    /// elsewhere, as [`download_url`](crate::download_url) names them).
    pub fn download_url(mut self, url: impl Into<String>) -> Self {
        self.download_url = Some(url.into());
        self
    }

    /// Port of `DataDirectory` (default: `RavenDB` next to the running executable, as C#
    /// defaults to `AppContext.BaseDirectory`).
    pub fn data_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.data_directory = Some(directory.into());
        self
    }

    /// Port of `LogsPath` (default: `RavenDB/Logs` next to the running executable).
    pub fn logs_path(mut self, directory: impl Into<PathBuf>) -> Self {
        self.logs_path = Some(directory.into());
        self
    }

    /// Port of `ServerUrl` (default `http://127.0.0.1:0`, or `https://127.0.0.1:0` when
    /// [`secured`](Self::secured): port 0 lets the server pick a free port, which it reports
    /// when it starts).
    pub fn server_url(mut self, url: impl Into<String>) -> Self {
        self.server_url = Some(url.into());
        self
    }

    /// Port of `GracefulShutdownTimeout`: how long [`stop`](crate::EmbeddedServer::stop)
    /// waits for the server to exit after asking it to shut down (default 30 s), before
    /// killing it.
    pub fn graceful_shutdown_timeout(mut self, timeout: Duration) -> Self {
        self.graceful_shutdown_timeout = timeout;
        self
    }

    /// Port of `ProcessKillTimeout`: how long to wait for the process to exit after killing
    /// it (default 5 s).
    pub fn process_kill_timeout(mut self, timeout: Duration) -> Self {
        self.process_kill_timeout = timeout;
        self
    }

    /// Port of `MaxServerStartupTimeDuration`: how long the server may take to report its URL
    /// after the process starts (default 1 minute). The download isn't included.
    pub fn max_server_startup_time_duration(mut self, timeout: Duration) -> Self {
        self.max_server_startup_time_duration = timeout;
        self
    }

    /// Port of `CommandLineArgs`: adds one argument for the server, such as
    /// `--Indexing.MapBatchSize=128`. They come first, before the arguments the crate adds.
    pub fn command_line_arg(mut self, arg: impl Into<String>) -> Self {
        self.command_line_args.push(arg.into());
        self
    }

    /// Port of `CommandLineArgs`: replaces the extra arguments.
    pub fn command_line_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.command_line_args = args.into_iter().map(Into::into).collect();
        self
    }

    /// Port of `Licensing`. `None` passes no licensing arguments at all, like setting C#'s
    /// `Licensing` to `null`.
    pub fn licensing(mut self, licensing: impl Into<Option<LicensingOptions>>) -> Self {
        self.licensing = licensing.into();
        self
    }

    /// Port of the obsolete `AcceptEula`: sets [`LicensingOptions::eula_accepted`].
    pub fn accept_eula(mut self, accepted: bool) -> Self {
        self.licensing = Some(
            self.licensing
                .take()
                .unwrap_or_default()
                .eula_accepted(accepted),
        );
        self
    }

    /// Port of `Secured`: runs a secured (https) server with this certificate, and gives the
    /// stores the client certificate, which is registered as an admin.
    pub fn secured(mut self, security: SecurityOptions) -> Self {
        self.security = Some(security);
        self
    }

    /// The security options, if [`secured`](Self::secured) was called.
    pub fn security(&self) -> Option<&SecurityOptions> {
        self.security.as_ref()
    }
}

/// Port of `ServerOptions.LicensingOptions`.
///
/// The defaults match C#: the EULA is not accepted, and only the license support check is
/// disabled.
#[derive(Clone, PartialEq, Eq)]
#[must_use]
pub struct LicensingOptions {
    pub(crate) license: Option<String>,
    pub(crate) license_path: Option<PathBuf>,
    pub(crate) eula_accepted: bool,
    pub(crate) disable_auto_update: bool,
    pub(crate) disable_auto_update_from_api: bool,
    pub(crate) disable_license_support_check: bool,
    pub(crate) throw_on_invalid_or_missing_license: bool,
}

impl Default for LicensingOptions {
    fn default() -> Self {
        Self {
            license: None,
            license_path: None,
            eula_accepted: false,
            disable_auto_update: false,
            disable_auto_update_from_api: false,
            disable_license_support_check: true,
            throw_on_invalid_or_missing_license: false,
        }
    }
}

impl fmt::Debug for LicensingOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LicensingOptions")
            .field("license", &self.license.as_ref().map(|_| "<set>"))
            .field("license_path", &self.license_path)
            .field("eula_accepted", &self.eula_accepted)
            .field("disable_auto_update", &self.disable_auto_update)
            .field(
                "disable_auto_update_from_api",
                &self.disable_auto_update_from_api,
            )
            .field(
                "disable_license_support_check",
                &self.disable_license_support_check,
            )
            .field(
                "throw_on_invalid_or_missing_license",
                &self.throw_on_invalid_or_missing_license,
            )
            .finish()
    }
}

impl LicensingOptions {
    /// The defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `License`: the license JSON. Only one of this and
    /// [`license_path`](Self::license_path) may be set.
    pub fn license(mut self, license: impl Into<String>) -> Self {
        self.license = Some(license.into());
        self
    }

    /// Port of `LicensePath`: a file with the license JSON.
    pub fn license_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.license_path = Some(path.into());
        self
    }

    /// Port of `EulaAccepted` (default false): whether you accept RavenDB's license agreement
    /// (`--License.Eula.Accepted`). Without it the server asks for the acceptance in the Studio.
    pub fn eula_accepted(mut self, accepted: bool) -> Self {
        self.eula_accepted = accepted;
        self
    }

    /// Port of `DisableAutoUpdate` (default false).
    pub fn disable_auto_update(mut self, disable: bool) -> Self {
        self.disable_auto_update = disable;
        self
    }

    /// Port of `DisableAutoUpdateFromApi` (default false).
    pub fn disable_auto_update_from_api(mut self, disable: bool) -> Self {
        self.disable_auto_update_from_api = disable;
        self
    }

    /// Port of `DisableLicenseSupportCheck` (default true).
    pub fn disable_license_support_check(mut self, disable: bool) -> Self {
        self.disable_license_support_check = disable;
        self
    }

    /// Port of `ThrowOnInvalidOrMissingLicense` (default false): the server refuses to start
    /// without a valid license.
    pub fn throw_on_invalid_or_missing_license(mut self, throw: bool) -> Self {
        self.throw_on_invalid_or_missing_license = throw;
        self
    }
}

/// Where the secured server's certificate comes from.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ServerCertificate {
    /// `Security.Certificate.Path` and `Security.Certificate.Password`.
    Path {
        path: PathBuf,
        password: Option<String>,
    },
    /// `Security.Certificate.Load.Exec` and its arguments.
    LoadExec { exec: String, arguments: String },
}

/// Port of `ServerOptions.SecurityOptions`: the server certificate of a secured server and the
/// client certificate the stores use.
///
/// C#'s `Secured(certificate, password)` loads one `.pfx` file for both. The Rust client
/// takes PEM certificates, so the client certificate is given separately; its thumbprint is
/// registered as a well-known admin certificate (`--Security.WellKnownCertificates.Admin`).
/// For the stores to trust the server, add the CA that signed the server's certificate to the
/// client certificate with [`Certificate::with_trusted_ca`] (C# instead accepts the server's
/// certificate by its thumbprint).
#[derive(Clone)]
pub struct SecurityOptions {
    pub(crate) server_certificate: ServerCertificate,
    pub(crate) client_certificate: Certificate,
}

impl fmt::Debug for SecurityOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let server = match &self.server_certificate {
            ServerCertificate::Path { path, .. } => format!("path {}", path.display()),
            ServerCertificate::LoadExec { exec, .. } => format!("load exec {exec}"),
        };
        f.debug_struct("SecurityOptions")
            .field("server_certificate", &server)
            .field("client_certificate", &self.client_certificate.thumbprint())
            .finish()
    }
}

impl SecurityOptions {
    /// Port of `Secured(certificate, certPassword)`: the server loads its certificate from
    /// this `.pfx` file (with its password, if it has one).
    pub fn with_certificate_path(
        path: impl Into<PathBuf>,
        password: Option<&str>,
        client_certificate: Certificate,
    ) -> Self {
        Self {
            server_certificate: ServerCertificate::Path {
                path: path.into(),
                password: password.map(str::to_owned),
            },
            client_certificate,
        }
    }

    /// Port of `Secured(certLoadExec, certExecArgs, serverCertThumbprint, clientCert)`: the
    /// server runs `exec` with `arguments` to get its certificate.
    pub fn with_certificate_load_exec(
        exec: impl Into<String>,
        arguments: impl Into<String>,
        client_certificate: Certificate,
    ) -> Self {
        Self {
            server_certificate: ServerCertificate::LoadExec {
                exec: exec.into(),
                arguments: arguments.into(),
            },
            client_certificate,
        }
    }

    /// Port of `ClientCertificate`: the certificate stores authenticate with.
    pub fn client_certificate(&self) -> &Certificate {
        &self.client_certificate
    }
}

/// Port of `DatabaseOptions`: how [`EmbeddedServer::document_store_with`] prepares a
/// database.
///
/// [`EmbeddedServer::document_store_with`]: crate::EmbeddedServer::document_store_with
#[derive(Debug, Clone)]
#[must_use]
pub struct DatabaseOptions {
    pub(crate) database_record: DatabaseRecord,
    pub(crate) conventions: Option<DocumentConventions>,
    pub(crate) skip_creating_database: bool,
}

impl DatabaseOptions {
    /// Port of `DatabaseOptions(string databaseName)`.
    pub fn new(database_name: impl AsRef<str>) -> Self {
        Self::from_record(DatabaseRecord::new(database_name))
    }

    /// Port of `DatabaseOptions(DatabaseRecord)`: the database is created from this record
    /// (a [`DatabaseRecord`] or a
    /// [`DatabaseRecordBuilder`](ravendb_client::server_wide::operations::DatabaseRecordBuilder)).
    pub fn from_record(record: impl Into<DatabaseRecord>) -> Self {
        Self {
            database_record: record.into(),
            conventions: None,
            skip_creating_database: false,
        }
    }

    /// Port of `Conventions`: the store's conventions (`disable_topology_cache` is always
    /// set, as in C#).
    pub fn conventions(mut self, conventions: DocumentConventions) -> Self {
        self.conventions = Some(conventions);
        self
    }

    /// Port of `SkipCreatingDatabase`: don't create the database (default false; when it is
    /// created, a database that already exists is fine).
    pub fn skip_creating_database(mut self, skip: bool) -> Self {
        self.skip_creating_database = skip;
        self
    }

    /// Port of `DatabaseRecord`.
    pub fn database_record(&self) -> &DatabaseRecord {
        &self.database_record
    }
}
