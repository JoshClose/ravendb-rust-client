//! `cargo xtask test-server up|down|status`: long-lived local RavenDB servers in Docker for
//! development (PLAN.md §5.4, §6).
//!
//! `up` prints only `NAME=value` lines on stdout (everything else goes to stderr), so a shell
//! can export them directly:
//!
//! ```sh
//! eval "$(cargo xtask test-server up | sed 's/^/export /')"
//! ```
//!
//! The containers carry the same `ravendb-rust-test=true` label as the ones the test driver
//! starts, but no session label, so the driver's reaper never removes them.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};

use crate::util::workspace_root;

/// The single-node server.
const SINGLE_NAME: &str = "ravendb-rust-test-dev";
/// The TLS-secured single-node server.
const SECURE_NAME: &str = "ravendb-rust-test-secure";
/// The Docker Compose project of the 3-node cluster.
const CLUSTER_PROJECT: &str = "ravendb-rust-test-cluster";
const CLUSTER_COMPOSE: &str = "docker/cluster/compose.yml";
const CLUSTER_TAGS: [&str; 3] = ["A", "B", "C"];
/// Where `--secure` keeps its generated certificates (under the gitignored `target/`).
const SECURE_DIR: [&str; 3] = ["target", "test-server", "secure"];

const LABEL: &str = "ravendb-rust-test";
const ROLE_LABEL: &str = "ravendb-rust-test.role";
const URL_LABEL: &str = "ravendb-rust-test.url";
/// Maps `host.docker.internal` to the host, so the server can call back into the test process
/// (7.2's AI agent tests run a fake model there). Docker Desktop resolves the name on its own.
const HOST_GATEWAY_ARG: &str = "--add-host=host.docker.internal:host-gateway";

const DEFAULT_PORT: u16 = 8080;
const DEFAULT_CLUSTER_PORT: u16 = 8081;
const DEFAULT_SECURE_PORT: u16 = 8443;
/// The TCP port is the HTTP port plus this: 8080 -> 38888, RavenDB's default TCP port.
const TCP_PORT_OFFSET: u16 = 30808;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(180);
/// How long to wait after each failed pull of an image; the pull after the last wait is the
/// last. The same as in the test driver (`ravendb-test-driver/src/docker.rs`).
const PULL_WAITS: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
];

#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// Start a local test server (or cluster) and print the environment to export.
    Up(UpArgs),
    /// Stop and remove the servers `up` started.
    Down(DownArgs),
    /// Show the test containers and the URLs of the servers `up` started.
    Status,
}

#[derive(Debug, Args)]
pub struct UpArgs {
    /// Start a 3-node cluster (docker/cluster/compose.yml). Needs a license (RAVEN_License or ravendb-license.json).
    #[arg(long, conflicts_with = "secure")]
    cluster: bool,
    /// Start a TLS-secured server with generated certificates (client-certificate auth).
    #[arg(long)]
    secure: bool,
    /// The server image [default: test_image from upstream/upstream.toml].
    #[arg(long)]
    image: Option<String>,
    /// Host port of the server, or of node A (B and C use the next two ports)
    /// [default: 8080; 8081 with --cluster; 8443 with --secure].
    #[arg(long)]
    port: Option<u16>,
}

#[derive(Debug, Args)]
pub struct DownArgs {
    /// Also remove every other container labelled `ravendb-rust-test`, such as ones left
    /// behind by test runs with RAVENDB_TEST_REAPER=off. Stops servers of running tests too.
    #[arg(long)]
    all: bool,
}

pub fn run(cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Up(args) => up(args),
        Cmd::Down(args) => down(args),
        Cmd::Status => status(),
    }
}

// ---------------------------------------------------------------------------------------------
// up

fn up(args: UpArgs) -> Result<()> {
    check_docker()?;
    let image = match args.image {
        Some(image) => image,
        None => pinned_image()?,
    };
    if args.cluster {
        up_cluster(&image, args.port.unwrap_or(DEFAULT_CLUSTER_PORT))
    } else if args.secure {
        up_secure(&image, args.port.unwrap_or(DEFAULT_SECURE_PORT))
    } else {
        up_single(&image, args.port.unwrap_or(DEFAULT_PORT))
    }
}

/// `test_image` from `upstream/upstream.toml`.
fn pinned_image() -> Result<String> {
    let path = workspace_root().join("upstream/upstream.toml");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let doc: toml::Table = text
        .parse()
        .with_context(|| format!("parsing {}", path.display()))?;
    doc.get("ravendb")
        .and_then(|t| t.get("test_image"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .with_context(|| format!("{} has no [ravendb] test_image", path.display()))
}

fn tcp_port(http_port: u16) -> Result<u16> {
    http_port.checked_add(TCP_PORT_OFFSET).with_context(|| {
        format!(
            "port {http_port} is too high: the TCP port is the HTTP port + {TCP_PORT_OFFSET}, \
             so use a port up to {}",
            u16::MAX - TCP_PORT_OFFSET
        )
    })
}

/// The settings every unsecured test server gets. The server listens on the same ports inside
/// the container as on the host, so the URLs it reports in its topology work from the host.
fn unsecured_env(http: u16, tcp: u16) -> Vec<(&'static str, String)> {
    vec![
        ("RAVEN_Setup_Mode", "None".into()),
        ("RAVEN_License_Eula_Accepted", "true".into()),
        (
            "RAVEN_Security_UnsecuredAccessAllowed",
            "PublicNetwork".into(),
        ),
        ("RAVEN_ServerUrl", format!("http://0.0.0.0:{http}")),
        ("RAVEN_PublicServerUrl", format!("http://127.0.0.1:{http}")),
        ("RAVEN_ServerUrl_Tcp", format!("tcp://0.0.0.0:{tcp}")),
        (
            "RAVEN_PublicServerUrl_Tcp",
            format!("tcp://127.0.0.1:{tcp}"),
        ),
    ]
}

fn up_single(image: &str, port: u16) -> Result<()> {
    let url = format!("http://127.0.0.1:{port}");
    let tcp = tcp_port(port)?;
    let env = unsecured_env(port, tcp);
    let started = ensure_container(SINGLE_NAME, image, &url, port, tcp, &env, &[])?;
    let http = Http::plain();
    wait_ready(&http, &url, &[SINGLE_NAME])?;
    report_running(&http, SINGLE_NAME, image, &url, started);
    println!("RAVENDB_TEST_URL={url}");
    Ok(())
}

/// Creates and starts the named container, or reuses it if it exists with the same image and
/// URL. Returns whether it was newly created.
fn ensure_container(
    name: &str,
    image: &str,
    url: &str,
    http: u16,
    tcp: u16,
    env: &[(&str, String)],
    extra_args: &[String],
) -> Result<bool> {
    if let Some(existing) = inspect(name)? {
        if existing.image != image || existing.url.as_deref() != Some(url) {
            bail!(
                "container {name} already exists with image {} at {}; run `cargo xtask \
                 test-server down` first to replace it",
                existing.image,
                existing.url.as_deref().unwrap_or("an unknown URL")
            );
        }
        if !existing.running {
            eprintln!("Starting the existing container {name}");
            docker(&["start", name])?;
        }
        return Ok(false);
    }
    let mut args: Vec<String> = vec![
        "run".into(),
        "--detach".into(),
        "--name".into(),
        name.into(),
        "--label".into(),
        format!("{LABEL}=true"),
        "--label".into(),
        format!("{ROLE_LABEL}=dev"),
        "--label".into(),
        format!("{URL_LABEL}={url}"),
        "--publish".into(),
        format!("127.0.0.1:{http}:{http}"),
        "--publish".into(),
        format!("127.0.0.1:{tcp}:{tcp}"),
        HOST_GATEWAY_ARG.into(),
    ];
    for (k, v) in env {
        args.push("--env".into());
        args.push(format!("{k}={v}"));
    }
    if license()?.is_some() {
        // By name only: Docker reads the value from its own environment, which we inherit,
        // so the license never appears on a command line.
        args.push("--env".into());
        args.push("RAVEN_License".into());
    }
    args.extend(extra_args.iter().cloned());
    args.push(image.into());
    ensure_image(image)?;
    eprintln!("Starting {name} from {image}");
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if let Err(e) = docker(&refs) {
        // `docker run` creates the container before it fails to publish a busy port.
        remove_quietly(name);
        return Err(e);
    }
    Ok(true)
}

fn report_running(http: &Http, name: &str, image: &str, url: &str, started: bool) {
    let version = http
        .get_json(&format!("{url}/build/version"))
        .ok()
        .and_then(|v| v["FullVersion"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "?".into());
    let verb = if started {
        "started"
    } else {
        "already running"
    };
    eprintln!("RavenDB {version} {verb}: container {name}, image {image}");
    eprintln!("Studio: {url}");
}

// ---------------------------------------------------------------------------------------------
// up --secure

/// The certificate files `--secure` generates.
struct SecureFiles {
    dir: PathBuf,
}

impl SecureFiles {
    fn new() -> Self {
        Self {
            dir: SECURE_DIR
                .iter()
                .fold(workspace_root(), |dir, part| dir.join(part)),
        }
    }
    fn path(&self, file: &str) -> PathBuf {
        self.dir.join(file)
    }
    fn complete(&self) -> bool {
        ["ca.crt", "server.pfx", "client.pem", "client.thumbprint"]
            .iter()
            .all(|f| self.path(f).is_file())
    }
}

/// Generates a CA, a server certificate for `localhost`/`127.0.0.1` (PFX, as RavenDB wants it)
/// and a client certificate, with openssl from the server image itself.
const GENERATE_CERTS: &str = r#"set -eu
cd /certs
openssl req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.crt -days 3650 \
  -subj "/CN=ravendb-rust-test CA" \
  -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign,cRLSign"
openssl req -newkey rsa:2048 -nodes -keyout server.key -out server.csr -subj "/CN=localhost"
printf 'subjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth,clientAuth\nkeyUsage=critical,digitalSignature,keyEncipherment\nbasicConstraints=CA:FALSE\n' > server.ext
openssl x509 -req -in server.csr -CA ca.crt -CAkey ca.key -CAcreateserial -out server.crt -days 825 -extfile server.ext
openssl pkcs12 -export -out server.pfx -inkey server.key -in server.crt -certfile ca.crt -passout pass:
openssl req -newkey rsa:2048 -nodes -keyout client.key -out client.csr -subj "/CN=ravendb-rust-test client"
printf 'extendedKeyUsage=clientAuth\nkeyUsage=critical,digitalSignature,keyEncipherment\nbasicConstraints=CA:FALSE\n' > client.ext
openssl x509 -req -in client.csr -CA ca.crt -CAkey ca.key -CAcreateserial -out client.crt -days 825 -extfile client.ext
cat client.crt client.key > client.pem
openssl x509 -in client.crt -noout -fingerprint -sha1 | sed 's/.*=//; s/://g' > client.thumbprint
rm -f ./*.csr ./*.ext ./*.srl
chmod a+r ./*
"#;

fn generate_certs(files: &SecureFiles, image: &str) -> Result<()> {
    std::fs::create_dir_all(&files.dir)
        .with_context(|| format!("creating {}", files.dir.display()))?;
    ensure_image(image)?;
    eprintln!("Generating test certificates in {}", files.dir.display());
    let mount = format!(
        "type=bind,source={},target=/certs",
        files.dir.to_string_lossy()
    );
    docker(&[
        "run",
        "--rm",
        "--user",
        "root",
        "--mount",
        &mount,
        "--entrypoint",
        "bash",
        image,
        "-c",
        GENERATE_CERTS,
    ])
    .context("generating certificates with openssl in the server image")?;
    if !files.complete() {
        bail!(
            "certificate generation did not produce every file in {}",
            files.dir.display()
        );
    }
    Ok(())
}

fn up_secure(image: &str, port: u16) -> Result<()> {
    let files = SecureFiles::new();
    if !files.complete() {
        generate_certs(&files, image)?;
    }
    let thumbprint = std::fs::read_to_string(files.path("client.thumbprint"))?
        .trim()
        .to_owned();
    let url = format!("https://127.0.0.1:{port}");
    let tcp = tcp_port(port)?;
    let env = vec![
        ("RAVEN_Setup_Mode", "None".to_owned()),
        ("RAVEN_License_Eula_Accepted", "true".to_owned()),
        ("RAVEN_ServerUrl", format!("https://0.0.0.0:{port}")),
        ("RAVEN_PublicServerUrl", url.clone()),
        ("RAVEN_ServerUrl_Tcp", format!("tcp://0.0.0.0:{tcp}")),
        (
            "RAVEN_PublicServerUrl_Tcp",
            format!("tcp://127.0.0.1:{tcp}"),
        ),
        (
            "RAVEN_Security_Certificate_Path",
            "/certs/server.pfx".to_owned(),
        ),
        ("RAVEN_Security_WellKnownCertificates_Admin", thumbprint),
    ];
    let mount = vec![
        "--mount".to_owned(),
        format!(
            "type=bind,source={},target=/certs,readonly",
            files.dir.to_string_lossy()
        ),
    ];
    let started = ensure_container(SECURE_NAME, image, &url, port, tcp, &env, &mount)?;
    let http = Http::secure(&files)?;
    wait_ready(&http, &url, &[SECURE_NAME])?;
    report_running(&http, SECURE_NAME, image, &url, started);
    eprintln!(
        "Authenticate with the client certificate (admin): {}",
        shell_path(&files.path("client.pem"))
    );
    println!("RAVENDB_TEST_URL={url}");
    println!(
        "RAVENDB_TEST_CLIENT_CERT={}",
        shell_path(&files.path("client.pem"))
    );
    println!("RAVENDB_TEST_CA_CERT={}", shell_path(&files.path("ca.crt")));
    Ok(())
}

/// A path with forward slashes, which every shell accepts unquoted (Windows does too).
fn shell_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

// ---------------------------------------------------------------------------------------------
// up --cluster

fn up_cluster(image: &str, base_port: u16) -> Result<()> {
    if license()?.is_none() {
        bail!(
            "a 3-node cluster needs a RavenDB license, and none was found: RAVEN_License is not \
             set and the file named by RAVENDB_TEST_LICENSE_FILE (ravendb-license.json in the \
             workspace root, through .cargo/config.toml) does not exist.\n\
             An unlicensed server runs under the AGPL license (MaxClusterSize 1) and refuses \
             to add nodes: PUT /admin/cluster/node answers 402 LicenseLimitException \"Your \
             current license (None) does not allow adding nodes to the cluster\".\n\
             Get a free developer license from https://ravendb.net/buy, save it as \
             ravendb-license.json in the workspace root (or export its JSON text as \
             RAVEN_License), then run this again."
        );
    }
    let ports: Vec<u16> = (0..3u16)
        .map(|i| base_port.checked_add(i).context("port out of range"))
        .collect::<Result<_>>()?;
    let tcp_ports: Vec<u16> = ports.iter().map(|&p| tcp_port(p)).collect::<Result<_>>()?;
    let urls: Vec<String> = ports
        .iter()
        .map(|p| format!("http://127.0.0.1:{p}"))
        .collect();

    let mut compose_env: Vec<(String, String)> = vec![("RAVENDB_IMAGE".into(), image.into())];
    for (i, tag) in CLUSTER_TAGS.iter().enumerate() {
        compose_env.push((format!("RAVENDB_PORT_{tag}"), ports[i].to_string()));
        compose_env.push((format!("RAVENDB_TCP_PORT_{tag}"), tcp_ports[i].to_string()));
    }
    ensure_image(image)?;
    eprintln!("Starting the 3-node cluster {CLUSTER_PROJECT} from {image}");
    compose(&["up", "--detach"], &compose_env)?;

    let http = Http::plain();
    let containers: Vec<String> = ["node-a", "node-b", "node-c"]
        .iter()
        .map(|s| format!("{CLUSTER_PROJECT}-{s}-1"))
        .collect();
    let container_refs: Vec<&str> = containers.iter().map(String::as_str).collect();
    for url in &urls {
        wait_ready(&http, url, &container_refs)?;
    }

    // Node A bootstraps a cluster of its own (a no-op if it already leads one), then adds the
    // others, as AddClusterNodeOperation does: PUT /admin/cluster/node?url=…&tag=…&watcher=false.
    let leader = &urls[0];
    http.send("POST", &format!("{leader}/admin/cluster/bootstrap"), &[])
        .context("bootstrapping the cluster on node A")?;
    let topology = http.get_json(&format!("{leader}/cluster/topology"))?;
    for (i, url) in urls.iter().enumerate().skip(1) {
        let known = topology["Topology"]["AllNodes"]
            .as_object()
            .is_some_and(|nodes| nodes.values().any(|u| u.as_str() == Some(url.as_str())));
        if known {
            continue;
        }
        eprintln!("Adding {url} to the cluster as node {}", CLUSTER_TAGS[i]);
        http.send(
            "PUT",
            &format!("{leader}/admin/cluster/node"),
            &[("url", url), ("tag", CLUSTER_TAGS[i]), ("watcher", "false")],
        )
        .with_context(|| {
            format!(
                "adding {url} to the cluster (the nodes keep running; `cargo xtask test-server \
                 down` removes them)"
            )
        })?;
    }
    wait_for_members(&http, &urls)?;

    eprintln!("Cluster ready: A={} B={} C={}", urls[0], urls[1], urls[2]);
    println!("RAVENDB_TEST_URL={leader}");
    println!("RAVENDB_TEST_CLUSTER_URLS={}", urls.join(","));
    Ok(())
}

/// Waits until every node reports the same leader and all three nodes as members.
fn wait_for_members(http: &Http, urls: &[String]) -> Result<()> {
    let started = Instant::now();
    loop {
        let mut last = String::new();
        let mut ok = true;
        for url in urls {
            match http.get_json(&format!("{url}/cluster/topology")) {
                Ok(t) => {
                    let members = t["Topology"]["Members"].as_object().map_or(0, |m| m.len());
                    let leader = t["Leader"].as_str().unwrap_or_default().to_owned();
                    if members != urls.len() || leader.is_empty() {
                        ok = false;
                        last = format!("{url}: {members} members, leader {leader:?}");
                    }
                }
                Err(e) => {
                    ok = false;
                    last = format!("{url}: {e:#}");
                }
            }
        }
        if ok {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(90) {
            bail!("the cluster did not converge: {last}");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn compose(args: &[&str], env: &[(String, String)]) -> Result<String> {
    let file = workspace_root().join(CLUSTER_COMPOSE);
    let file = file.to_string_lossy();
    let mut full = vec![
        "compose",
        "--file",
        &file,
        "--project-name",
        CLUSTER_PROJECT,
    ];
    full.extend_from_slice(args);
    run_docker(&full, env)
}

// ---------------------------------------------------------------------------------------------
// down and status

fn down(args: DownArgs) -> Result<()> {
    check_docker()?;
    let mut removed = 0;
    for name in [SINGLE_NAME, SECURE_NAME] {
        if inspect(name)?.is_some() {
            docker(&["rm", "--force", "--volumes", name])?;
            eprintln!("Removed {name}");
            removed += 1;
        }
    }
    let project_filter = format!("label=com.docker.compose.project={CLUSTER_PROJECT}");
    if !docker(&["ps", "--all", "--quiet", "--filter", &project_filter])?.is_empty() {
        // The compose file requires RAVENDB_IMAGE even to tear down.
        let env = [("RAVENDB_IMAGE".to_owned(), "unused".to_owned())];
        compose(&["down", "--volumes", "--remove-orphans"], &env)?;
        eprintln!("Removed the cluster {CLUSTER_PROJECT}");
        removed += 1;
    }
    if args.all {
        let ids = docker(&[
            "ps",
            "--all",
            "--quiet",
            "--filter",
            &format!("label={LABEL}"),
        ])?;
        for id in ids.lines().filter(|l| !l.trim().is_empty()) {
            docker(&["rm", "--force", "--volumes", id.trim()])?;
            removed += 1;
        }
        if !ids.is_empty() {
            eprintln!("Removed {} other test container(s)", ids.lines().count());
        }
    }
    if removed == 0 {
        eprintln!("Nothing to remove");
    }
    Ok(())
}

fn status() -> Result<()> {
    check_docker()?;
    let format = format!(
        "table {{{{.Names}}}}\t{{{{.Label \"{ROLE_LABEL}\"}}}}\t{{{{.Image}}}}\t{{{{.Status}}}}\t{{{{.Label \"{URL_LABEL}\"}}}}"
    );
    let table = docker(&[
        "ps",
        "--all",
        "--filter",
        &format!("label={LABEL}"),
        "--format",
        &format,
    ])?;
    if table.lines().count() <= 1 {
        println!("No RavenDB test containers.");
        return Ok(());
    }
    println!("{table}");
    // Node A's container carries its URL; its topology tells whether the nodes are joined.
    if let Some(a) = inspect(&format!("{CLUSTER_PROJECT}-node-a-1"))?
        && a.running
        && let Some(url) = a.url
    {
        let members = Http::plain()
            .get_json(&format!("{url}/cluster/topology"))
            .ok()
            .and_then(|t| t["Topology"]["Members"].as_object().map(|m| m.len()))
            .unwrap_or(0);
        println!("\nCluster: node A at {url}, {members} member node(s) joined");
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Docker helpers

fn check_docker() -> Result<()> {
    run_docker(&["version", "--format", "{{.Server.Version}}"], &[]).context(
        "Docker is not reachable: install Docker (Docker Desktop on Windows and macOS) and \
         make sure it is running",
    )?;
    Ok(())
}

fn docker(args: &[&str]) -> Result<String> {
    run_docker(args, &[])
}

fn run_docker(args: &[&str], env: &[(String, String)]) -> Result<String> {
    let mut cmd = Command::new("docker");
    cmd.args(args).stdin(Stdio::null());
    // Containers and compose files take the license by name (`--env RAVEN_License`), so the
    // value travels only through this process's environment, never a command line.
    if let Some(license) = license()? {
        cmd.env("RAVEN_License", license);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd
        .output()
        .context("could not run the `docker` CLI; is Docker installed and on PATH?")?;
    if !out.status.success() {
        bail!(
            "`docker {}` failed ({}): {}",
            args.iter().take(3).copied().collect::<Vec<_>>().join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Pulls `image` unless Docker already has it. `docker run` and `docker compose up` would pull
/// it too, but only once, and a registry can refuse a pull and serve the next one.
fn ensure_image(image: &str) -> Result<()> {
    if docker(&["image", "inspect", "--format", "{{.Id}}", image]).is_ok() {
        return Ok(());
    }
    eprintln!("Pulling {image}");
    pull_with_retries(&PULL_WAITS, || docker(&["pull", "--quiet", image]))
}

/// Runs `pull` until it succeeds, fails for good, or has failed after every wait in `waits`.
fn pull_with_retries(waits: &[Duration], mut pull: impl FnMut() -> Result<String>) -> Result<()> {
    for wait in waits {
        match pull() {
            Ok(_) => return Ok(()),
            Err(e) if is_permanent_pull_error(&e) => return Err(e),
            Err(e) => {
                eprintln!("{e:#}\nTrying again in {wait:?}");
                std::thread::sleep(*wait);
            }
        }
    }
    pull().map(drop)
}

/// Whether a pull failed for a reason that another try doesn't change: the image or tag doesn't
/// exist (or needs a login), has no build for this platform, or its name is malformed.
fn is_permanent_pull_error(error: &anyhow::Error) -> bool {
    let text = format!("{error:#}");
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

fn remove_quietly(name: &str) {
    let _ = Command::new("docker")
        .args(["rm", "--force", "--volumes", name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

struct Existing {
    image: String,
    running: bool,
    url: Option<String>,
}

fn inspect(name: &str) -> Result<Option<Existing>> {
    let format = format!(
        "{{{{.Config.Image}}}}|{{{{.State.Running}}}}|{{{{index .Config.Labels \"{URL_LABEL}\"}}}}"
    );
    let out = Command::new("docker")
        .args(["inspect", "--type", "container", "--format", &format, name])
        .stdin(Stdio::null())
        .output()
        .context("could not run the `docker` CLI")?;
    if !out.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut parts = text.trim().splitn(3, '|');
    let image = parts.next().unwrap_or_default().to_owned();
    let running = parts.next() == Some("true");
    let url = parts
        .next()
        .map(str::to_owned)
        .filter(|u| !u.is_empty() && u != "<no value>");
    Ok(Some(Existing {
        image,
        running,
        url,
    }))
}

fn logs_tail(name: &str) -> String {
    Command::new("docker")
        .args(["logs", "--tail", "30", name])
        .output()
        .map(|o| {
            let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
            s.push_str(&String::from_utf8_lossy(&o.stderr));
            s
        })
        .unwrap_or_default()
}

/// The RavenDB license: `RAVEN_License` (its JSON text), else the file named by
/// `RAVENDB_TEST_LICENSE_FILE`, which `.cargo/config.toml` points at the gitignored
/// `ravendb-license.json` in the workspace root. A missing file means no license.
fn license() -> Result<Option<String>> {
    if let Ok(v) = std::env::var("RAVEN_License")
        && !v.trim().is_empty()
    {
        return Ok(Some(v));
    }
    let Some(path) = std::env::var_os("RAVENDB_TEST_LICENSE_FILE").filter(|p| !p.is_empty()) else {
        return Ok(None);
    };
    let path = PathBuf::from(path);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let json: serde_json::Value = serde_json::from_str(&text)
        .with_context(|| format!("{} is not a RavenDB license (not JSON)", path.display()))?;
    // One line, so it passes cleanly through environment variables.
    Ok(Some(json.to_string()))
}

// ---------------------------------------------------------------------------------------------
// HTTP

struct Http {
    agent: ureq::Agent,
}

impl Http {
    fn config() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
    }

    fn plain() -> Self {
        Self {
            agent: Self::config().build().into(),
        }
    }

    /// Trusts the generated CA and presents the generated client certificate.
    fn secure(files: &SecureFiles) -> Result<Self> {
        use ureq::tls::{Certificate, ClientCert, PemItem, RootCerts, TlsConfig};
        let ca = std::fs::read(files.path("ca.crt"))?;
        let ca = Certificate::from_pem(&ca)?.to_owned();
        let client = std::fs::read(files.path("client.pem"))?;
        let mut certs = Vec::new();
        let mut key = None;
        for item in ureq::tls::parse_pem(&client) {
            match item? {
                PemItem::Certificate(c) => certs.push(c.to_owned()),
                PemItem::PrivateKey(k) => key = Some(k.to_owned()),
                _ => {}
            }
        }
        let key = key.context("client.pem has no private key")?;
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::new_with_certs(&[ca]))
            .client_cert(Some(ClientCert::new_with_certs(&certs, key)))
            .build();
        Ok(Self {
            agent: Self::config().tls_config(tls).build().into(),
        })
    }

    fn get_json(&self, url: &str) -> Result<serde_json::Value> {
        let mut resp = self
            .agent
            .get(url)
            .call()
            .with_context(|| format!("GET {url}"))?;
        let status = resp.status();
        let body = resp.body_mut().read_to_string().unwrap_or_default();
        if !status.is_success() {
            bail!("GET {url} answered {status}: {}", error_message(&body));
        }
        serde_json::from_str(&body).with_context(|| format!("parsing the JSON from GET {url}"))
    }

    fn status(&self, url: &str) -> Result<u16> {
        let resp = self
            .agent
            .get(url)
            .config()
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .call()?;
        Ok(resp.status().as_u16())
    }

    fn send(&self, method: &str, url: &str, query: &[(&str, &str)]) -> Result<()> {
        let mut resp = match method {
            "POST" => self
                .agent
                .post(url)
                .query_pairs(query.iter().copied())
                .send_empty(),
            "PUT" => self
                .agent
                .put(url)
                .query_pairs(query.iter().copied())
                .send_empty(),
            other => bail!("unsupported method {other}"),
        }
        .with_context(|| format!("{method} {url}"))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.body_mut().read_to_string().unwrap_or_default();
            bail!("{method} {url} answered {status}: {}", error_message(&body));
        }
        Ok(())
    }
}

/// The `Message` of a RavenDB error body, or the body itself.
fn error_message(body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            let message = v["Message"].as_str()?.to_owned();
            Some(match v["Type"].as_str() {
                Some(t) => format!("{t}: {message}"),
                None => message,
            })
        })
        .unwrap_or_else(|| body.chars().take(500).collect())
}

/// Waits until the server answers `GET /setup/alive` and `GET /databases`, checking that its
/// containers are still running.
fn wait_ready(http: &Http, url: &str, containers: &[&str]) -> Result<()> {
    let started = Instant::now();
    let mut last = String::from("no answer yet");
    while started.elapsed() < STARTUP_TIMEOUT {
        let alive = http.status(&format!("{url}/setup/alive"));
        let databases = http.status(&format!("{url}/databases?namesOnly=true&pageSize=1"));
        match (alive, databases) {
            (Ok(a), Ok(d)) if (200..300).contains(&a) && (200..300).contains(&d) => return Ok(()),
            (Ok(a), Ok(d)) => last = format!("/setup/alive {a}, /databases {d}"),
            (Err(e), _) | (_, Err(e)) => last = format!("{e:#}"),
        }
        for name in containers {
            if inspect(name)?.is_some_and(|c| !c.running) {
                bail!(
                    "container {name} exited during startup. Last log lines:\n{}",
                    logs_tail(name)
                );
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let logs: String = containers
        .iter()
        .map(|n| format!("\n--- docker logs {n} ---\n{}", logs_tail(n)))
        .collect();
    bail!("{url} did not become ready within {STARTUP_TIMEOUT:?} ({last}){logs}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_image_reads_upstream_toml() {
        let image = pinned_image().unwrap();
        assert!(image.starts_with("ravendb/ravendb:"), "{image}");
    }

    #[test]
    fn tcp_port_follows_the_http_port() {
        assert_eq!(tcp_port(8080).unwrap(), 38888);
        assert_eq!(tcp_port(8443).unwrap(), 39251);
        assert!(tcp_port(60000).is_err());
    }

    /// Runs `pull_with_retries` against the given `docker pull` errors, then successes, and
    /// returns its result and the number of pulls.
    fn pull_failing_with(errors: &[&str]) -> (Result<()>, usize) {
        let mut pulls = 0;
        let result = pull_with_retries(&[Duration::ZERO; 2], || {
            pulls += 1;
            match errors.get(pulls - 1) {
                Some(e) => bail!("{e}"),
                None => Ok(String::new()),
            }
        });
        (result, pulls)
    }

    #[test]
    fn retries_a_refused_pull_but_not_one_that_cannot_succeed() {
        let refused = "failed to authorize: failed to fetch oauth token: unexpected status from \
                       POST request to https://auth.docker.io/token: 403 Forbidden";
        let (result, pulls) = pull_failing_with(&[refused, refused]);
        assert!(result.is_ok());
        assert_eq!(pulls, 3);

        let (result, pulls) = pull_failing_with(&[refused; 3]);
        assert!(result.unwrap_err().to_string().contains("403 Forbidden"));
        assert_eq!(pulls, 3);

        for error in [
            "docker.io/some/image:1: not found",
            "manifest for some/image:1 not found: manifest unknown: manifest unknown",
            "no matching manifest for linux/arm64/v8 in the manifest list entries",
            "pull access denied for some/image, repository does not exist or may require 'docker \
             login'",
            "invalid reference format: repository name (library/Some Image) must be lowercase",
        ] {
            let (result, pulls) = pull_failing_with(&[error]);
            assert!(result.is_err());
            assert_eq!(pulls, 1, "{error}");
        }
    }

    #[test]
    fn extracts_ravendb_error_messages() {
        let body =
            r#"{"Type":"Raven.Client.Exceptions.Commercial.LicenseLimitException","Message":"no"}"#;
        assert_eq!(
            error_message(body),
            "Raven.Client.Exceptions.Commercial.LicenseLimitException: no"
        );
        assert_eq!(error_message("plain"), "plain");
    }

    #[test]
    fn shell_paths_use_forward_slashes() {
        assert_eq!(shell_path(Path::new(r"C:\a\b.pem")), "C:/a/b.pem");
    }
}
