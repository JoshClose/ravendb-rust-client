//! Port of `Raven.Embedded/RavenServerRunner.cs`: the server's command line.
//!
//! Each argument is passed to the process on its own (C# joins them into one string and
//! escapes each value), so values need no quoting. Two values travel as environment variables
//! instead of arguments, so they don't show in process listings: the license JSON
//! (`RAVEN_License`) and the certificate password (`RAVEN_Security_Certificate_Password`).
//! The server reads both forms the same way.

use crate::error::{Error, Result};
use crate::options::{LicensingOptions, ServerCertificate, ServerOptions};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Environment variables C# removes from the server's environment (they configure ASP.NET
/// Core and IIS, and would change how the server listens).
const REMOVED_ENV_PREFIXES: [&str; 3] = ["APP_POOL_", "ASPNETCORE_", "IIS_"];

/// Everything needed to start the server process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Launch {
    /// The arguments, in C#'s order.
    pub(crate) args: Vec<OsString>,
    /// Variables to set in the server's environment.
    pub(crate) env: Vec<(String, String)>,
}

/// The default data directory: `RavenDB` next to the running executable (C#:
/// `AppContext.BaseDirectory`).
pub(crate) fn default_data_directory() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("RavenDB")
}

/// Builds the command line for `options`. `parent_process_id` makes the server exit when this
/// process does (`Embedded.ParentProcessId`).
pub(crate) fn launch(options: &ServerOptions, parent_process_id: u32) -> Result<Launch> {
    let mut args: Vec<OsString> = options
        .command_line_args
        .iter()
        .map(OsString::from)
        .collect();
    let mut env = Vec::new();

    args.push(format!("--Embedded.ParentProcessId={parent_process_id}").into());

    if let Some(licensing) = &options.licensing {
        licensing_args(licensing, &mut args, &mut env)?;
    }

    args.push("--Setup.Mode=None".into());
    let data_directory = options
        .data_directory
        .clone()
        .unwrap_or_else(default_data_directory);
    let logs_path = options
        .logs_path
        .clone()
        .unwrap_or_else(|| data_directory.join("Logs"));
    args.push(path_arg("--DataDir=", &data_directory));
    args.push(path_arg("--Logs.Path=", &logs_path));

    let server_url = match &options.security {
        Some(security) => {
            match &security.server_certificate {
                ServerCertificate::Path { path, password } => {
                    args.push(path_arg("--Security.Certificate.Path=", path));
                    if let Some(password) = password {
                        env.push((
                            "RAVEN_Security_Certificate_Password".to_owned(),
                            password.clone(),
                        ));
                    }
                }
                ServerCertificate::LoadExec { exec, arguments } => {
                    args.push(format!("--Security.Certificate.Load.Exec={exec}").into());
                    args.push(
                        format!("--Security.Certificate.Load.Exec.Arguments={arguments}").into(),
                    );
                }
            }
            args.push(
                format!(
                    "--Security.WellKnownCertificates.Admin={}",
                    security.client_certificate.thumbprint()
                )
                .into(),
            );
            non_blank(options.server_url.as_deref()).unwrap_or("https://127.0.0.1:0")
        }
        None => non_blank(options.server_url.as_deref()).unwrap_or("http://127.0.0.1:0"),
    };
    args.push(format!("--ServerUrl={server_url}").into());

    Ok(Launch { args, env })
}

fn licensing_args(
    licensing: &LicensingOptions,
    args: &mut Vec<OsString>,
    env: &mut Vec<(String, String)>,
) -> Result<()> {
    let license = non_blank(licensing.license.as_deref());
    let license_path = licensing
        .license_path
        .as_deref()
        .filter(|p| !p.as_os_str().is_empty());
    match (license, license_path) {
        (Some(_), Some(_)) => {
            return Err(Error::InvalidOptions(
                "only one of the licensing options `license` and `license_path` may be set"
                    .to_owned(),
            ));
        }
        (Some(license), None) => env.push(("RAVEN_License".to_owned(), license.to_owned())),
        (None, Some(path)) => args.push(path_arg("--License.Path=", path)),
        (None, None) => {}
    }
    let flags = [
        ("License.Eula.Accepted", licensing.eula_accepted),
        ("License.DisableAutoUpdate", licensing.disable_auto_update),
        (
            "License.DisableAutoUpdateFromApi",
            licensing.disable_auto_update_from_api,
        ),
        (
            "License.DisableLicenseSupportCheck",
            licensing.disable_license_support_check,
        ),
        (
            "License.ThrowOnInvalidOrMissingLicense",
            licensing.throw_on_invalid_or_missing_license,
        ),
    ];
    for (key, value) in flags {
        // C# formats booleans as True and False.
        let value = if value { "True" } else { "False" };
        args.push(format!("--{key}={value}").into());
    }
    Ok(())
}

/// Whether C# removes the variable from the server's environment (case-insensitively).
pub(crate) fn is_removed_env(key: &OsStr) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    REMOVED_ENV_PREFIXES
        .iter()
        .any(|prefix| key.starts_with(prefix))
}

fn path_arg(name: &str, path: &Path) -> OsString {
    let mut arg = OsString::from(name);
    arg.push(path.as_os_str());
    arg
}

fn non_blank(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::SecurityOptions;

    fn arg_strings(launch: &Launch) -> Vec<String> {
        launch
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    fn dirs() -> ServerOptions {
        ServerOptions::new()
            .data_directory("data dir")
            .logs_path("logs")
    }

    #[test]
    fn default_arguments_follow_the_csharp_runner() {
        let launch = launch(&dirs(), 4242).unwrap();
        assert_eq!(
            arg_strings(&launch),
            [
                "--Embedded.ParentProcessId=4242",
                "--License.Eula.Accepted=False",
                "--License.DisableAutoUpdate=False",
                "--License.DisableAutoUpdateFromApi=False",
                "--License.DisableLicenseSupportCheck=True",
                "--License.ThrowOnInvalidOrMissingLicense=False",
                "--Setup.Mode=None",
                "--DataDir=data dir",
                "--Logs.Path=logs",
                "--ServerUrl=http://127.0.0.1:0",
            ]
        );
        assert!(launch.env.is_empty());
    }

    #[test]
    fn user_arguments_come_first_and_the_url_last() {
        let options = dirs()
            .command_line_arg("--Indexing.MapBatchSize=128")
            .command_line_arg("--RunInMemory=true")
            .server_url("http://127.0.0.1:8080")
            .licensing(None);
        let args = arg_strings(&launch(&options, 1).unwrap());
        assert_eq!(
            args,
            [
                "--Indexing.MapBatchSize=128",
                "--RunInMemory=true",
                "--Embedded.ParentProcessId=1",
                "--Setup.Mode=None",
                "--DataDir=data dir",
                "--Logs.Path=logs",
                "--ServerUrl=http://127.0.0.1:8080",
            ]
        );
    }

    #[test]
    fn logs_default_to_the_data_directory() {
        let options = ServerOptions::new().data_directory("data");
        let args = arg_strings(&launch(&options, 1).unwrap());
        let logs = Path::new("data").join("Logs");
        assert!(
            args.contains(&format!("--Logs.Path={}", logs.display())),
            "{args:?}"
        );
        let default = launch(&ServerOptions::new(), 1).unwrap();
        let default = arg_strings(&default);
        let data = default_data_directory();
        assert!(data.ends_with("RavenDB"));
        assert!(default.contains(&format!("--DataDir={}", data.display())));
    }

    #[test]
    fn licensing_options_become_arguments_and_the_license_an_env_var() {
        let options = dirs().licensing(
            LicensingOptions::new()
                .license("{\"Id\":\"secret\"}")
                .eula_accepted(true)
                .disable_auto_update(true)
                .disable_auto_update_from_api(true)
                .disable_license_support_check(false)
                .throw_on_invalid_or_missing_license(true),
        );
        let launch = launch(&options, 7).unwrap();
        let args = arg_strings(&launch);
        assert!(!args.iter().any(|a| a.contains("secret")), "{args:?}");
        assert_eq!(
            args[1..6],
            [
                "--License.Eula.Accepted=True",
                "--License.DisableAutoUpdate=True",
                "--License.DisableAutoUpdateFromApi=True",
                "--License.DisableLicenseSupportCheck=False",
                "--License.ThrowOnInvalidOrMissingLicense=True",
            ]
        );
        assert_eq!(
            launch.env,
            [("RAVEN_License".to_owned(), "{\"Id\":\"secret\"}".to_owned())]
        );

        let options = dirs().licensing(LicensingOptions::new().license_path("license.json"));
        let args = arg_strings(&super::launch(&options, 7).unwrap());
        assert_eq!(args[1], "--License.Path=license.json");

        // A blank license counts as unset, as in C#.
        let options = dirs().licensing(LicensingOptions::new().license("  "));
        assert!(super::launch(&options, 7).unwrap().env.is_empty());
    }

    #[test]
    fn license_and_license_path_together_are_rejected() {
        let options = dirs().licensing(
            LicensingOptions::new()
                .license("{}")
                .license_path("license.json"),
        );
        let error = launch(&options, 1).unwrap_err();
        assert!(matches!(error, Error::InvalidOptions(_)), "{error}");
    }

    #[test]
    fn accept_eula_sets_the_licensing_option() {
        let options = dirs().licensing(None).accept_eula(true);
        let args = arg_strings(&launch(&options, 1).unwrap());
        assert!(args.contains(&"--License.Eula.Accepted=True".to_owned()));
    }

    fn client_certificate() -> ravendb_client::Certificate {
        // A throwaway self-signed certificate and key, generated for these tests only.
        ravendb_client::Certificate::from_pem(include_str!("../tests/data/client.pem")).unwrap()
    }

    #[test]
    fn secured_servers_get_the_certificate_and_an_https_url() {
        let client = client_certificate();
        let thumbprint = client.thumbprint();
        let options = dirs().secured(SecurityOptions::with_certificate_path(
            "server.pfx",
            Some("pfx password"),
            client.clone(),
        ));
        let launch = launch(&options, 1).unwrap();
        let args = arg_strings(&launch);
        assert!(!args.iter().any(|a| a.contains("pfx password")), "{args:?}");
        assert_eq!(
            args[args.len() - 3..],
            [
                "--Security.Certificate.Path=server.pfx".to_owned(),
                format!("--Security.WellKnownCertificates.Admin={thumbprint}"),
                "--ServerUrl=https://127.0.0.1:0".to_owned(),
            ]
        );
        assert_eq!(
            launch.env,
            [(
                "RAVEN_Security_Certificate_Password".to_owned(),
                "pfx password".to_owned()
            )]
        );

        let options = dirs().server_url("https://localhost:8443").secured(
            SecurityOptions::with_certificate_load_exec("get-cert.sh", "--name server", client),
        );
        let args = arg_strings(&super::launch(&options, 1).unwrap());
        assert_eq!(
            args[args.len() - 4..],
            [
                "--Security.Certificate.Load.Exec=get-cert.sh".to_owned(),
                "--Security.Certificate.Load.Exec.Arguments=--name server".to_owned(),
                format!("--Security.WellKnownCertificates.Admin={thumbprint}"),
                "--ServerUrl=https://localhost:8443".to_owned(),
            ]
        );
    }

    #[test]
    fn asp_net_and_iis_variables_are_removed() {
        for key in [
            "ASPNETCORE_URLS",
            "aspnetcore_environment",
            "APP_POOL_ID",
            "IIS_SITE",
        ] {
            assert!(is_removed_env(OsStr::new(key)), "{key}");
        }
        for key in ["RAVEN_License", "PATH", "DOTNET_ROOT"] {
            assert!(!is_removed_env(OsStr::new(key)), "{key}");
        }
    }
}
