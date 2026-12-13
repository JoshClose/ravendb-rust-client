//! A PostgreSQL server in Docker, the source database of the CDC sink tests.
//!
//! [`Postgres::start`] runs the [`IMAGE`] in a container of its own, with `wal_level=logical`
//! (what a CDC sink needs) and port 5432 published on a free port of the host. Tests that run
//! at the same time share the container; it is removed when the last of them is done. Each
//! test gets a database of its own in it ([`Postgres::database`]).
//!
//! Nothing in the test process talks PostgreSQL: SQL runs through `psql` inside the
//! container (`docker exec`), so the tests need the `docker` command but no PostgreSQL
//! client. The RavenDB server reaches the container through its published port, at
//! `<host>:<port>`, where `<host>` is `RAVENDB_TEST_POSTGRES_HOST` ([`HOST_ENV`]) or
//! `host.docker.internal` ([`DEFAULT_HOST`]) when it is unset. That name reaches the host
//! from a container on Docker Desktop; on Linux, the test servers get it from
//! `--add-host=host.docker.internal:host-gateway`. Set `RAVENDB_TEST_POSTGRES_HOST=127.0.0.1`
//! for a RavenDB server that runs on the host itself.
//!
//! Include it with `#[path = "support/postgres.rs"] mod postgres;`.

#![allow(dead_code)] // Not every test file uses every helper.

use ravendb_client::documents::operations::etl::sql::SqlConnectionString;
use std::io;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// The image of the source database.
pub const IMAGE: &str = "postgres:17";
/// The environment variable with the host name at which the RavenDB server reaches the
/// PostgreSQL container's published port.
pub const HOST_ENV: &str = "RAVENDB_TEST_POSTGRES_HOST";
/// The default for [`HOST_ENV`]: the host as seen from a Docker container.
pub const DEFAULT_HOST: &str = "host.docker.internal";
/// The ADO.NET provider of the connection strings.
pub const FACTORY_NAME: &str = "Npgsql";

/// The superuser of the container, and its password. The container lives for one test run
/// and holds only what the tests put in it.
const USER: &str = "postgres";
const PASSWORD: &str = "ravendb-rust-test";
/// How long the container may take to accept connections (it may have to be pulled first).
const STARTUP_TIMEOUT: Duration = Duration::from_secs(180);

/// The container the running tests share.
static SHARED: Mutex<Weak<Postgres>> = Mutex::new(Weak::new());
/// Numbers the databases of this test process.
static NEXT_DATABASE: AtomicU32 = AtomicU32::new(1);

/// A running PostgreSQL container. Removed when the last reference is dropped.
#[derive(Debug)]
pub struct Postgres {
    container: String,
    host: String,
    port: u16,
}

impl Postgres {
    /// The container the running tests share, started when there is none.
    pub fn start() -> io::Result<Arc<Self>> {
        let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(running) = shared.upgrade() {
            return Ok(running);
        }
        let started = Arc::new(Self::run()?);
        *shared = Arc::downgrade(&started);
        Ok(started)
    }

    fn run() -> io::Result<Self> {
        let name = format!("ravendb-rust-test-postgres-{}", std::process::id());
        // A container of this name is one an earlier run of this process id left behind.
        let _ = docker(["rm", "--force", "--volumes", &name]);
        let password = format!("POSTGRES_PASSWORD={PASSWORD}");
        succeeded(docker([
            "run",
            "--detach",
            "--rm",
            "--name",
            &name,
            "--label",
            "ravendb-rust-test=postgres",
            "--env",
            &password,
            // initdb writes the setting to postgresql.conf (PostgreSQL 16 and later).
            "--env",
            "POSTGRES_INITDB_ARGS=-c wal_level=logical",
            "--publish",
            "5432",
            IMAGE,
        ])?)?;
        // From here on, dropping `postgres` removes the container.
        let mut postgres = Self {
            container: name,
            host: std::env::var(HOST_ENV)
                .ok()
                .map(|h| h.trim().to_owned())
                .filter(|h| !h.is_empty())
                .unwrap_or_else(|| DEFAULT_HOST.to_owned()),
            port: 0,
        };
        postgres.wait_until_ready()?;
        postgres.port = postgres.published_port()?;
        Ok(postgres)
    }

    /// Waits for the server to accept TCP connections. The image first runs a server that
    /// listens only on a socket (to initialize the data directory) and restarts it, so a
    /// check over TCP passes only on the final one.
    fn wait_until_ready(&self) -> io::Result<()> {
        let start = Instant::now();
        loop {
            let ready = docker([
                "exec",
                &self.container,
                "pg_isready",
                "--host",
                "127.0.0.1",
                "--username",
                USER,
            ])?;
            if ready.status.success() {
                return Ok(());
            }
            if start.elapsed() > STARTUP_TIMEOUT {
                return Err(io::Error::other(format!(
                    "PostgreSQL in the container {} didn't accept connections within {:?}: {}",
                    self.container,
                    STARTUP_TIMEOUT,
                    String::from_utf8_lossy(&ready.stdout).trim()
                )));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// The host port that `docker run --publish 5432` picked.
    fn published_port(&self) -> io::Result<u16> {
        let output = succeeded(docker(["port", &self.container, "5432/tcp"])?)?;
        // One line per address family, such as `0.0.0.0:55001` and `[::]:55001`.
        output
            .lines()
            .find_map(|line| line.trim().rsplit_once(':')?.1.parse().ok())
            .ok_or_else(|| io::Error::other(format!("no published port in {output:?}")))
    }

    /// A new, empty database in the container, then `setup` (SQL) run in it.
    pub fn database(self: &Arc<Self>, setup: &str) -> io::Result<SourceDatabase> {
        let name = format!("cdc_{}", NEXT_DATABASE.fetch_add(1, Ordering::Relaxed));
        self.psql(USER, &format!("create database {name}"))?;
        let database = SourceDatabase {
            server: Arc::clone(self),
            name,
        };
        database.execute(setup)?;
        Ok(database)
    }

    /// Runs `sql` with `psql` in the container and returns what it printed: unaligned,
    /// tuples only, so a one-value query prints just the value.
    fn psql(&self, database: &str, sql: &str) -> io::Result<String> {
        succeeded(docker([
            "exec",
            &self.container,
            "psql",
            "--username",
            USER,
            "--dbname",
            database,
            "--set",
            "ON_ERROR_STOP=1",
            "--quiet",
            "--no-align",
            "--tuples-only",
            "--command",
            sql,
        ])?)
        .map(|output| output.trim().to_owned())
    }
}

impl Drop for Postgres {
    fn drop(&mut self) {
        let _ = docker(["rm", "--force", "--volumes", &self.container]);
    }
}

/// A database in the shared container, one per test.
#[derive(Debug)]
pub struct SourceDatabase {
    server: Arc<Postgres>,
    name: String,
}

impl SourceDatabase {
    /// The database's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Runs `sql` (one or more statements) and returns what `psql` printed: for a query
    /// of one value, the value.
    pub fn execute(&self, sql: &str) -> io::Result<String> {
        self.server.psql(&self.name, sql)
    }

    /// A SQL connection string named `name` with which the RavenDB server reaches this
    /// database, as the container's superuser.
    pub fn connection_string(&self, name: &str) -> SqlConnectionString {
        SqlConnectionString::new(
            name,
            format!(
                "Host={};Port={};Username={USER};Password={PASSWORD};Database={}",
                self.server.host, self.server.port, self.name
            ),
            FACTORY_NAME,
        )
    }

    /// A connection string that fails: nothing listens on the port.
    pub fn unreachable_connection_string(&self, name: &str) -> SqlConnectionString {
        SqlConnectionString::new(
            name,
            format!(
                "Host={};Port=1;Username={USER};Password={PASSWORD};Database={};Timeout=3",
                self.server.host, self.name
            ),
            FACTORY_NAME,
        )
    }
}

fn docker<'a>(args: impl IntoIterator<Item = &'a str>) -> io::Result<Output> {
    Command::new("docker").args(args).output().map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("the CDC sink tests start PostgreSQL with the `docker` command: {e}"),
        )
    })
}

/// The command's standard output, or its standard error as the error.
fn succeeded(output: Output) -> io::Result<String> {
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(io::Error::other(format!(
            "docker: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}
