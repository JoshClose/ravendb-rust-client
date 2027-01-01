//! Starting RavenDB containers with the `docker` CLI, and reaping them.
//!
//! Cleanup works in two layers:
//!
//! 1. A [`Container`] removes itself (`docker rm -f`) when it is dropped. That covers dedicated
//!    servers from [`TestServer::start`](crate::TestServer::start).
//! 2. Statics are never dropped, so the per-process shared server needs something outside the
//!    process. Before starting any container, the driver starts the Testcontainers reaper,
//!    [Ryuk], and keeps a TCP connection to it open for the life of the process. Every container
//!    carries the label `ravendb-rust-test.session=<id>`. When the process exits for any reason
//!    (normal exit, panic, abort, kill), the operating system closes the connection, and Ryuk
//!    removes every container with that label about ten seconds later, then removes itself.
//!
//! [Ryuk]: https://github.com/testcontainers/moby-ryuk

use crate::error::{Error, Result};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::OnceCell;

/// Every container the driver or `cargo xtask test-server` starts has this label set to `true`.
pub(crate) const LABEL: &str = "ravendb-rust-test";
/// Groups the containers of one test process, for the reaper.
pub(crate) const SESSION_LABEL: &str = "ravendb-rust-test.session";
/// Container names start with this.
pub(crate) const NAME_PREFIX: &str = "ravendb-rust-test";
/// The reaper image, the one Testcontainers uses.
pub(crate) const REAPER_IMAGE: &str = "testcontainers/ryuk:0.14.0";
/// Set to `off` to run without the reaper.
pub(crate) const REAPER_ENV: &str = "RAVENDB_TEST_REAPER";
/// Maps `host.docker.internal` to the host in every server container, so a server can call
/// back into the test process (a fake AI model, for example). Docker Desktop resolves the name
/// on its own; on Linux, `host-gateway` is the host's address on the default bridge.
pub(crate) const HOST_GATEWAY_ARG: &str = "--add-host=host.docker.internal:host-gateway";
/// How long to wait after each failed pull of an image; the pull after the last wait is the last.
const PULL_WAITS: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
];

/// Runs `docker <args>` and returns its trimmed standard output.
pub(crate) async fn docker(args: &[&str]) -> Result<String> {
    docker_with_env(args, &[]).await
}

/// Runs `docker <args>` with extra environment variables for the CLI process. Values passed
/// this way (with `-e NAME` in `args`) never appear on a command line.
pub(crate) async fn docker_with_env(args: &[&str], env: &[(&str, &str)]) -> Result<String> {
    let mut cmd = tokio::process::Command::new("docker");
    cmd.args(args).stdin(Stdio::null()).kill_on_drop(true);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().await.map_err(|e| {
        Error::Docker(format!(
            "could not run the `docker` CLI ({e}). Install Docker and make sure `docker` is on \
             PATH, or set RAVENDB_TEST_URL to use an existing RavenDB server"
        ))
    })?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(Error::Docker(format!(
            "`docker {}` failed ({}): {}",
            args.first().copied().unwrap_or_default(),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        )))
    }
}

/// Pulls `image` unless Docker already has it, so that the `docker run` that follows doesn't
/// have to: `docker run` pulls a missing image only once, and a registry can refuse a pull and
/// serve the next one (Docker Hub's token service has answered `403 Forbidden` in CI).
pub(crate) async fn ensure_image(image: &str) -> Result<()> {
    if docker(&["image", "inspect", "--format", "{{.Id}}", image])
        .await
        .is_ok()
    {
        return Ok(());
    }
    pull_with_retries(image, &PULL_WAITS, || async move {
        docker(&["pull", "--quiet", image]).await
    })
    .await
}

/// Runs `pull` until it succeeds, fails for good, or has failed after every wait in `waits`.
async fn pull_with_retries<F, Fut>(image: &str, waits: &[Duration], mut pull: F) -> Result<()>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<String>>,
{
    for wait in waits {
        match pull().await {
            Ok(_) => return Ok(()),
            Err(e) if is_permanent_pull_error(&e) => return Err(e),
            Err(e) => {
                eprintln!(
                    "ravendb-test-driver: could not pull {image}, trying again in {wait:?}: {e}"
                );
                tokio::time::sleep(*wait).await;
            }
        }
    }
    pull().await.map(drop)
}

/// Whether a pull failed for a reason that another try doesn't change: the image or tag doesn't
/// exist (or needs a login), has no build for this platform, or its name is malformed.
fn is_permanent_pull_error(error: &Error) -> bool {
    let text = error.to_string();
    [
        ": not found",
        "manifest unknown",
        "no matching manifest",
        "pull access denied",
        "invalid reference format",
    ]
    .iter()
    .any(|reason| text.contains(reason))
}

/// Removes a container, ignoring every error. Blocking, so it can run in `Drop`.
pub(crate) fn remove_container_blocking(name: &str) {
    let _ = std::process::Command::new("docker")
        .args(["rm", "--force", "--volumes", name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// The last lines of a container's log (stdout and stderr), for error messages.
pub(crate) async fn logs_tail(name: &str) -> String {
    let out = tokio::process::Command::new("docker")
        .args(["logs", "--tail", "40", name])
        .stdin(Stdio::null())
        .output()
        .await;
    match out {
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&out.stderr));
            text.trim().to_owned()
        }
        Err(_) => String::new(),
    }
}

/// Whether a container is still running. `None` if Docker could not tell.
pub(crate) async fn is_running(name: &str) -> Option<bool> {
    let out = docker(&["inspect", "--format", "{{.State.Running}}", name])
        .await
        .ok()?;
    Some(out == "true")
}

/// A container started by this process. Dropping it removes the container.
#[derive(Debug)]
pub(crate) struct Container {
    pub(crate) name: String,
}

impl Drop for Container {
    fn drop(&mut self) {
        remove_container_blocking(&self.name);
    }
}

/// The reaper connection for this process. Held in a static, so it lives until the process ends.
struct Reaper {
    session: String,
    /// `None` when the reaper is disabled with `RAVENDB_TEST_REAPER=off`.
    _connection: Option<TcpStream>,
}

static REAPER: OnceCell<std::result::Result<Reaper, String>> = OnceCell::const_new();

/// This process's session id, starting the reaper on first use.
pub(crate) async fn session() -> Result<&'static str> {
    let reaper = REAPER
        .get_or_init(|| async { start_reaper().await.map_err(|e| e.to_string()) })
        .await;
    match reaper {
        Ok(r) => Ok(&r.session),
        Err(e) => Err(Error::Docker(e.clone())),
    }
}

fn reaper_disabled() -> bool {
    std::env::var(REAPER_ENV)
        .map(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "off" | "false" | "0"
            )
        })
        .unwrap_or(false)
}

/// The Docker socket to mount into the reaper: the path from a `unix://` `DOCKER_HOST`, else the
/// standard path (which Docker Desktop also provides inside its VM).
fn docker_socket() -> String {
    std::env::var("DOCKER_HOST")
        .ok()
        .and_then(|h| h.strip_prefix("unix://").map(str::to_owned))
        .unwrap_or_else(|| "/var/run/docker.sock".to_owned())
}

/// Fails with a clear message when the `docker` CLI is missing or the daemon is not running.
async fn check_docker() -> Result<()> {
    docker(&["version", "--format", "{{.Server.Version}}"])
        .await
        .map(drop)
        .map_err(|e| {
            Error::Docker(format!(
                "Docker is not available, and RAVENDB_TEST_URL is not set. Start Docker, or set \
                 RAVENDB_TEST_URL to an existing RavenDB server (`cargo xtask test-server up` \
                 starts one). Cause: {e}"
            ))
        })
}

async fn start_reaper() -> Result<Reaper> {
    check_docker().await?;
    let session = uuid::Uuid::new_v4().simple().to_string();
    if reaper_disabled() {
        return Ok(Reaper {
            session,
            _connection: None,
        });
    }
    let name = format!("{NAME_PREFIX}-reaper-{}", &session[..12]);
    let mount = format!("{}:/var/run/docker.sock", docker_socket());
    let label = format!("{LABEL}=true");
    ensure_image(REAPER_IMAGE)
        .await
        .map_err(|e| reaper_error(&e.to_string()))?;
    docker(&[
        "run",
        "--detach",
        "--rm",
        "--name",
        &name,
        "--label",
        &label,
        "--label",
        "ravendb-rust-test.role=reaper",
        "--volume",
        &mount,
        "--publish",
        "127.0.0.1::8080",
        REAPER_IMAGE,
    ])
    .await
    .map_err(|e| reaper_error(&e.to_string()))?;

    let result = async {
        let port = published_port(&name, 8080).await?;
        let filter = format!("label={SESSION_LABEL}={session}\n");
        tokio::task::spawn_blocking(move || handshake(port, &filter))
            .await
            .map_err(|e| Error::Docker(e.to_string()))?
    }
    .await;
    match result {
        Ok(connection) => Ok(Reaper {
            session,
            _connection: Some(connection),
        }),
        Err(e) => {
            remove_container_blocking(&name);
            Err(reaper_error(&e.to_string()))
        }
    }
}

fn reaper_error(cause: &str) -> Error {
    Error::Docker(format!(
        "could not start the container reaper ({REAPER_IMAGE}), which removes test containers \
         when the test process exits: {cause}. Set {REAPER_ENV}=off to run without it; containers \
         are then left behind, and `cargo xtask test-server down --all` removes them"
    ))
}

/// Connects to Ryuk and registers the label filter. Retries while the container starts up.
fn handshake(port: u16, filter: &str) -> Result<TcpStream> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut last_error = String::new();
    while Instant::now() < deadline {
        let attempt = (|| -> std::io::Result<TcpStream> {
            let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            stream.write_all(filter.as_bytes())?;
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line)?;
            if line.trim() == "ACK" {
                stream.set_read_timeout(None)?;
                Ok(stream)
            } else {
                Err(std::io::Error::other(format!(
                    "unexpected reaper reply {line:?}"
                )))
            }
        })();
        match attempt {
            Ok(stream) => return Ok(stream),
            Err(e) => last_error = e.to_string(),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(Error::Docker(format!(
        "no answer from the reaper on {addr}: {last_error}"
    )))
}

/// The host port Docker published for a container port, from `docker port`.
async fn published_port(name: &str, container_port: u16) -> Result<u16> {
    let out = docker(&["port", name, &format!("{container_port}/tcp")]).await?;
    parse_port_output(&out).ok_or_else(|| {
        Error::Docker(format!(
            "could not read the published port of {name} from {out:?}"
        ))
    })
}

/// Parses `docker port` output such as `127.0.0.1:55001` or `0.0.0.0:55001\n[::]:55001`.
pub(crate) fn parse_port_output(out: &str) -> Option<u16> {
    out.lines()
        .filter_map(|l| l.trim().rsplit_once(':'))
        .find_map(|(_, port)| port.parse().ok())
}

/// The settings that make a container a RavenDB test server.
pub(crate) struct ServerSpec<'a> {
    pub(crate) image: &'a str,
    pub(crate) license: Option<&'a str>,
    /// Extra server settings as environment variables (`RAVEN_…`), set after the defaults so
    /// they can override them.
    pub(crate) settings: &'a [(String, String)],
}

/// The environment of an unsecured test server listening on `http_port` (HTTP) and `tcp_port`
/// (RavenDB's TCP protocol, used for subscriptions and cluster traffic) inside the container,
/// published on the same ports of the host's loopback interface.
///
/// The public URLs matter: the client discovers the cluster topology from the server and then
/// connects to the node URLs it reports, so they must be reachable from the host.
pub(crate) fn server_env(http_port: u16, tcp_port: u16) -> Vec<(String, String)> {
    [
        ("RAVEN_Setup_Mode", "None".to_owned()),
        ("RAVEN_License_Eula_Accepted", "true".to_owned()),
        (
            "RAVEN_Security_UnsecuredAccessAllowed",
            "PublicNetwork".to_owned(),
        ),
        ("RAVEN_ServerUrl", format!("http://0.0.0.0:{http_port}")),
        (
            "RAVEN_PublicServerUrl",
            format!("http://127.0.0.1:{http_port}"),
        ),
        ("RAVEN_ServerUrl_Tcp", format!("tcp://0.0.0.0:{tcp_port}")),
        (
            "RAVEN_PublicServerUrl_Tcp",
            format!("tcp://127.0.0.1:{tcp_port}"),
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

/// Two distinct free ports on the loopback interface.
fn free_ports() -> Result<(u16, u16)> {
    let ports = free_port_list(2)?;
    Ok((ports[0], ports[1]))
}

/// `count` distinct free ports on the loopback interface.
pub(crate) fn free_port_list(count: usize) -> Result<Vec<u16>> {
    let io = |e: std::io::Error| Error::Docker(format!("could not find a free port: {e}"));
    // Hold every listener until all ports are chosen, so they differ.
    let listeners = (0..count)
        .map(|_| TcpListener::bind(("127.0.0.1", 0)).map_err(io))
        .collect::<Result<Vec<_>>>()?;
    listeners
        .iter()
        .map(|l| l.local_addr().map(|a| a.port()).map_err(io))
        .collect()
}

/// Whether `docker run` failed because a published port was taken.
pub(crate) fn is_port_clash(error: &Error) -> bool {
    let text = error.to_string();
    text.contains("port is already allocated")
        || text.contains("address already in use")
        || text.contains("Only one usage of each socket address")
}

pub(crate) static CONTAINER_COUNTER: AtomicU32 = AtomicU32::new(0);

/// Starts a RavenDB container and returns it with its URL. Does not wait for readiness.
pub(crate) async fn run_server(spec: &ServerSpec<'_>) -> Result<(Container, String)> {
    let session = session().await?;
    ensure_image(spec.image).await?;
    let mut last_error = None;
    // A port found free can be taken before Docker binds it; retry with new ports.
    for _ in 0..5 {
        let (http_port, tcp_port) = free_ports()?;
        let n = CONTAINER_COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!("{NAME_PREFIX}-{}-{n}", &session[..12]);
        let mut args: Vec<String> = [
            "run",
            "--detach",
            "--name",
            &name,
            "--label",
            &format!("{LABEL}=true"),
            "--label",
            &format!("{SESSION_LABEL}={session}"),
            "--label",
            "ravendb-rust-test.role=test-driver",
            "--publish",
            &format!("127.0.0.1:{http_port}:{http_port}"),
            "--publish",
            &format!("127.0.0.1:{tcp_port}:{tcp_port}"),
            HOST_GATEWAY_ARG,
        ]
        .map(str::to_owned)
        .into();
        for (k, v) in server_env(http_port, tcp_port)
            .into_iter()
            .chain(spec.settings.iter().cloned())
        {
            args.push("--env".to_owned());
            args.push(format!("{k}={v}"));
        }
        let mut cli_env = Vec::new();
        if let Some(license) = spec.license {
            args.push("--env".to_owned());
            args.push("RAVEN_License".to_owned());
            cli_env.push(("RAVEN_License", license));
        }
        args.push(spec.image.to_owned());

        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        match docker_with_env(&arg_refs, &cli_env).await {
            Ok(_) => {
                let url = format!("http://127.0.0.1:{http_port}");
                return Ok((Container { name }, url));
            }
            Err(e) => {
                // `docker run` creates the container before it fails to bind the port.
                remove_container_blocking(&name);
                if !is_port_clash(&e) {
                    return Err(e);
                }
                last_error = Some(e);
            }
        }
    }
    Err(last_error.unwrap_or_else(|| Error::Docker("could not start the container".into())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_docker_port_output() {
        assert_eq!(parse_port_output("127.0.0.1:55001"), Some(55001));
        assert_eq!(
            parse_port_output("0.0.0.0:32768\n[::]:32768\n"),
            Some(32768)
        );
        assert_eq!(parse_port_output(""), None);
        assert_eq!(parse_port_output("garbage"), None);
    }

    #[test]
    fn server_env_uses_reachable_public_urls() {
        let env = server_env(18080, 48888);
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("RAVEN_Setup_Mode"), Some("None"));
        assert_eq!(get("RAVEN_License_Eula_Accepted"), Some("true"));
        assert_eq!(
            get("RAVEN_Security_UnsecuredAccessAllowed"),
            Some("PublicNetwork")
        );
        assert_eq!(get("RAVEN_ServerUrl"), Some("http://0.0.0.0:18080"));
        assert_eq!(get("RAVEN_PublicServerUrl"), Some("http://127.0.0.1:18080"));
        assert_eq!(get("RAVEN_ServerUrl_Tcp"), Some("tcp://0.0.0.0:48888"));
        assert_eq!(
            get("RAVEN_PublicServerUrl_Tcp"),
            Some("tcp://127.0.0.1:48888")
        );
    }

    const WAITS: [Duration; 2] = [Duration::ZERO; 2];

    /// Runs `pull_with_retries` against the given `docker pull` errors, then successes, and
    /// returns its result and the number of pulls.
    async fn pull_failing_with(errors: &[&str]) -> (Result<()>, usize) {
        let mut pulls = 0;
        let result = pull_with_retries("some/image:1", &WAITS, || {
            let outcome = match errors.get(pulls) {
                Some(e) => Err(Error::Docker((*e).to_owned())),
                None => Ok("docker.io/some/image:1".to_owned()),
            };
            pulls += 1;
            std::future::ready(outcome)
        })
        .await;
        (result, pulls)
    }

    // What `docker pull` reported when Docker Hub's token service refused a nightly run.
    const FORBIDDEN: &str = "Error response from daemon: unknown: failed to resolve reference \
         \"docker.io/testcontainers/ryuk:0.14.0\": failed to authorize: failed to fetch oauth \
         token: unexpected status from POST request to https://auth.docker.io/token: 403 Forbidden";
    const NO_SUCH_HOST: &str = "Error response from daemon: failed to resolve reference \
         \"docker.io/some/image:1\": failed to do request: Head \
         \"https://registry-1.docker.io/v2/some/image/manifests/1\": dial tcp: lookup \
         registry-1.docker.io: no such host";

    #[tokio::test]
    async fn a_refused_pull_is_tried_again() {
        let (result, pulls) = pull_failing_with(&[]).await;
        assert!(result.is_ok());
        assert_eq!(pulls, 1);

        let (result, pulls) = pull_failing_with(&[FORBIDDEN, NO_SUCH_HOST]).await;
        assert!(result.is_ok());
        assert_eq!(pulls, 3);
    }

    #[tokio::test]
    async fn pulling_stops_after_the_last_wait() {
        let (result, pulls) = pull_failing_with(&[NO_SUCH_HOST, NO_SUCH_HOST, FORBIDDEN]).await;
        assert!(result.unwrap_err().to_string().contains("403 Forbidden"));
        assert_eq!(pulls, WAITS.len() + 1);
    }

    #[tokio::test]
    async fn a_pull_that_cannot_succeed_is_not_tried_again() {
        for error in [
            "Error response from daemon: failed to resolve reference \
             \"docker.io/some/image:1\": docker.io/some/image:1: not found",
            "Error response from daemon: manifest for some/image:1 not found: manifest unknown: \
             manifest unknown",
            "Error response from daemon: no matching manifest for linux/arm64/v8 in the manifest \
             list entries",
            "Error response from daemon: pull access denied for some/image, repository does not \
             exist or may require 'docker login'",
            "invalid reference format: repository name (library/Some Image) must be lowercase",
        ] {
            let (result, pulls) = pull_failing_with(&[error]).await;
            assert!(result.unwrap_err().to_string().contains(error));
            assert_eq!(pulls, 1, "{error}");
        }
    }

    #[test]
    fn free_ports_are_distinct() {
        let (a, b) = free_ports().unwrap();
        assert_ne!(a, b);
        let mut ports = free_port_list(6).unwrap();
        ports.sort_unstable();
        ports.dedup();
        assert_eq!(ports.len(), 6);
    }
}
