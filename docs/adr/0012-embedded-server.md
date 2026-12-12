# ADR-0012: Embedded server: download, cache and run

- **Status:** Accepted
- **Date:** 2026-12-11
- **Related:** PLAN.md §9 (Phase 8), §4.6; `src/Raven.Embedded/*.cs` in ravendb/ravendb

## Context

C#'s `RavenDB.Embedded` NuGet package contains a complete RavenDB server (`Raven.Server.dll`
and its dependencies). `EmbeddedServer.StartServer` runs it on the .NET runtime it finds:
`RavenServerRunner` builds the command line, `RuntimeFrameworkVersionMatcher` picks a runtime
version that satisfies the server's `runtimeconfig.json` (`FrameworkVersion`, `DotNetPath`),
`ProcessHelper` reads the server's standard output until it prints `Server available on:
<url>`, and `ServerProcessExited` reports when the process ends.

A Rust crate can't bring a 100+ MB server inside a crates.io package (the limit is 10 MB),
and Rust users can't be expected to have a .NET runtime. Whatever the crate runs has to come
from somewhere at run time, and it has to be RavenDB's own build.

What RavenDB publishes for each release, checked for 6.2.24 and 7.2.11 on 2026-12-11:

- ravendb.net's download page links to
  `https://hibernatingrhinos.com/downloads/RavenDB%20for%20<Platform>/<build>` (build 62114
  is 6.2.24, 72074 is 7.2.11), which answers `307` with a redirect to
  `https://daily-builds.s3.amazonaws.com/RavenDB-<version>-<platform>.<ext>`.
- That location answers `200` for `windows-x64.zip` (108,435,777 bytes for 6.2.24),
  `windows-x86.zip`, `windows-arm64.zip`, `linux-x64.tar.bz2` (111,094,967 bytes),
  `linux-arm64.tar.bz2`, `macos-x64.tar.bz2`, `macos-arm64.tar.bz2` and
  `raspberry-pi.tar.bz2` (32-bit ARM Linux), with the same names for 7.2.11.
- The packages are self-contained: `Server/Raven.Server.runtimeconfig.json` lists
  `includedFrameworks` (Microsoft.NETCore.App 8.0.x for 6.2), and `Raven.Server` /
  `Raven.Server.exe` is a native launcher. The Windows zip has `Server/` at its root; the
  `.tar.bz2` packages have `RavenDB/Server/`, with the executable mode set.
- No checksums are published next to the packages.

## Options

### Option 1: Download the platform package at run time (chosen)

`EmbeddedServer::start(options)` looks for a server in the server directory; if there is
none, it downloads the package for this platform and version over HTTPS, unpacks it and
runs `Raven.Server` directly.

```rust
let server = EmbeddedServer::start(
    ServerOptions::new().licensing(LicensingOptions::new().eula_accepted(true)),
).await?;
let store = server.document_store("Northwind").await?;
server.stop().await?;
```

Pros: no .NET needed; one download per version and machine; the same package RavenDB's own
download page serves. Cons: needs network on first use; ~110 MB per platform and version.

### Option 2: Run the NuGet package's server on an installed .NET runtime

A faithful port of `RuntimeFrameworkVersionMatcher`, fetching `RavenDB.Embedded` from
nuget.org. Cons: requires a .NET runtime of the right major version, which Rust users
rarely have; doubles the moving parts (NuGet download plus runtime discovery).

### Option 3: Require the user to install the server

Only `server_directory`. Cons: no "just works" path, which is the point of the package.
Kept as an option of Option 1: a directory that already holds a server is used as is.

### Option 4: Docker

The test driver already does this. Cons: Docker isn't available on many desktops and in
many CI setups, and it isn't what `Raven.Embedded` is for.

## Decision

Option 1, with these details:

- **Source.** The version-based S3 URL that the official download links redirect to,
  `https://daily-builds.s3.amazonaws.com/RavenDB-<version>-<platform>.<zip|tar.bz2>`. It
  needs only the version (one per-line value), where the hibernatingrhinos.com links also
  need a build number. `ServerOptions::download_url` overrides it for mirrors;
  `ravendb_embedded::download_url(version)` exposes the computed URL.
- **Version.** `SERVER_VERSION` in `crates/ravendb-embedded/src/server_version.rs`, the
  branch's pinned upstream version. It is a `PIN_FILES` slot in `xtask/src/upstream/bump.rs`
  (`Field::Version`), so `cargo xtask upstream bump` rewrites it and `merge-forward` keeps
  each line's own value; a unit test fails if it drifts from `upstream/upstream.toml`.
  `ServerOptions::server_version` overrides it.
- **Cache.** `<user cache dir>/ravendb-embedded/<version>/<platform>` (`%LOCALAPPDATA%`,
  `~/Library/Caches`, `$XDG_CACHE_HOME` or `~/.cache`), or `ServerOptions::server_directory`.
  A directory holding `Raven.Server[.exe]`, directly or under `Server/` or `RavenDB/Server/`,
  is used without downloading.
- **Install.** Download into a staging directory next to the target
  (`.<name>.download-<pid>-<nanos>`), unpack there (zip crate; tar crate over a pure-Rust
  bzip2 decoder, both refusing entries outside the target), check the executable is there,
  then rename into place; if another process won the race, its server is used. The staging
  directory is always removed. The `Content-Length` must match what was received. There is
  no checksum to verify (none is published); HTTPS from RavenDB's location is the trust.
- **Run.** Arguments in `RavenServerRunner`'s order: user arguments,
  `--Embedded.ParentProcessId=<this pid>` (the server exits when this process does),
  licensing flags (C#'s `True`/`False`), `--Setup.Mode=None`, `--DataDir`, `--Logs.Path`,
  the security arguments, `--ServerUrl` (`http://127.0.0.1:0` or `https://127.0.0.1:0`).
  Each argument is passed separately, so nothing needs escaping. `APP_POOL_*`,
  `ASPNETCORE_*` and `IIS_*` variables are removed from the server's environment, and on
  Windows the process gets `CREATE_NO_WINDOW`.
- **Secrets stay off the command line.** The license JSON goes in `RAVEN_License` and the
  certificate password in `RAVEN_Security_Certificate_Password` (the server reads its
  settings from `RAVEN_`-prefixed variables too), so process listings don't show them. C#
  passes both as arguments.
- **Output.** A thread per stream reads lines for the life of the process (C# stops reading
  standard output after the URL, which can block a chatty server on a full pipe), strips
  terminal color codes, traces them at debug level and keeps the last 200 lines for errors.
  The URL comes from the `Server available on: ` line. If standard output ends first, or
  `max_server_startup_time_duration` passes, the process is shut down and `Error::Start`
  carries C#'s "Unable to start the RavenDB Server" message with both streams.
- **Process.** A `std::process::Child` (no runtime dependency in the watcher), polled by a
  watcher thread every 100 ms; on exit it publishes the status and runs the
  `on_process_exited` callbacks (C#'s `ServerProcessExited` event, with the process ID and
  exit status). Shutdown is C#'s: write `shutdown no-confirmation` to standard input and
  close it, wait `graceful_shutdown_timeout` (30 s), kill, wait `process_kill_timeout` (5 s).
  `stop()` runs it on a blocking thread; dropping the last handle runs it inline.
- **API.** An `EmbeddedServer` value is a running server (clones share it) instead of C#'s
  global `EmbeddedServer.Instance`. `start` awaits the URL (C# starts lazily). `restart()`
  restarts on the URL the server had, so stores already handed out keep working (C# may move
  to a new port). Stores are cached per database name and replaced once closed, with
  `disable_topology_cache` set and the database created unless `skip_creating_database`
  (`ConcurrencyException`, an existing database, is fine).
- **Security.** `SecurityOptions` takes the server certificate (a `.pfx` path and password,
  or `Security.Certificate.Load.Exec`) and the client `Certificate` (PEM) separately; the
  client thumbprint becomes `--Security.WellKnownCertificates.Admin`. Server trust goes
  through `Certificate::with_trusted_ca` rather than C#'s thumbprint callback.

## Consequences

- Port map: `EmbeddedServer.cs`, `ServerOptions.cs`, `DatabaseOptions.cs`,
  `RavenServerRunner.cs`, `ProcessHelper.cs` and `ServerProcessExitedEventArgs.cs` are
  ported into `crates/ravendb-embedded`; `RuntimeFrameworkVersionMatcher.cs` is `n/a` (the
  packages carry their runtime), as are `FrameworkVersion` and `DotNetPath`. Synchronous
  twins (`GetDocumentStore`) are merged into the async methods.
- Each line downloads its own server release: `6.2.x` crates run 6.2, `7.2.x` run 7.2.
  `bump` moves it with the pin.
- First use needs network and ~110 MB of disk per version; offline machines point
  `server_directory` at an unpacked package.
- The integration test downloads the package. CI caches the unpacked server per version
  (`RAVENDB_EMBEDDED_SERVER_DIR` plus `actions/cache`) so it is fetched once per pin.
- If RavenDB moves its packages, the default URL breaks until the crate is updated;
  `download_url` is the workaround.

## Validation

- Unit tests: argument building (order, booleans, license and password in the environment,
  security, validation), URL parsing (color codes, trailing slash, non-URLs), output
  readers, package naming per platform, unpacking zip and tar.bz2 packages, executable
  lookup in each layout.
- `crates/ravendb-embedded/tests/embedded.rs` (`#[ignore = "requires network and downloads
  the RavenDB server"]`): downloads 6.2.24, starts it, creates a database, stores and loads a
  document, restarts on the same URL, stops gracefully (exit status success), checks the
  exit callback, a startup failure's message and shutdown on drop. Passed on Windows x64 on
  2026-12-11; CI runs it on Linux x64.

## Open questions

- Should the crate verify packages against a checksum if RavenDB starts publishing them?
- Should a download progress callback be exposed? For now progress is traced (`tracing`).
