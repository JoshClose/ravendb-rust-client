# Embedded server

The `ravendb-embedded` crate runs a RavenDB server next to your program, as a child
process: handy for desktop apps, local tools, demos and tests that shouldn't need Docker. It
is the Rust form of the C# client's `RavenDB.Embedded` package. Add it next to
`ravendb-client`, with the same version requirement (see
[Choosing a version](choosing-a-version.md)): each release line of the crate runs the server
release of that line.

## Starting a server

```rust
{{#include ../examples/src/embedded.rs:start}}
```

`EmbeddedServer::start` returns once the server listens. By default it listens on
`http://127.0.0.1` with a port it picks itself; `url()` says which.
`document_store(name)` gives a store for a database, creating it if it doesn't exist, and
hands out the same store each time you ask for that database.

Running the server means accepting RavenDB's license agreement, so set
`LicensingOptions::eula_accepted(true)`. Without a license, the server runs unlicensed (under
the AGPL) and refuses some features; set `license` or `license_path` to use your own.

## Where the server comes from

The first start downloads the server package RavenDB publishes for your platform: the same
`.zip` (Windows) or `.tar.bz2` (Linux, macOS) as the download page on ravendb.net, about
110 MB. The package carries its own .NET runtime, so nothing else needs to be installed. It
is unpacked into a directory per version under your user cache directory (such as
`%LOCALAPPDATA%\ravendb-embedded\6.2.24\windows-x64` or
`~/.cache/ravendb-embedded/6.2.24/linux-x64`) and reused by later starts.

- The release is `ravendb_embedded::SERVER_VERSION`, the one this crate's version line is
  tested with. `server_version` picks another.
- `server_directory` points at a directory of your own. When it already holds a server (for
  example one your installer ships), nothing is downloaded.
- `download_url` fetches the same package from a mirror.

```rust
{{#include ../examples/src/embedded.rs:options}}
```

`command_line_arg` passes any server setting, such as `--RunInMemory=true`.
`secured(SecurityOptions)` runs an https server with your certificate and gives the stores
the client certificate.

## Stopping and restarting

```rust
{{#include ../examples/src/embedded.rs:lifecycle}}
```

- `stop().await` closes the stores the server handed out, asks the server to shut down and
  kills it if it is still running after `graceful_shutdown_timeout` (30 seconds).
- Dropping the last `EmbeddedServer` handle shuts the server down the same way, blocking
  while it does; prefer `stop`.
- The server also exits when your program exits, even if it crashes: it watches your
  program's process.
- `restart().await` shuts the server down and starts it again on the same URL, so existing
  stores keep working.
- `on_process_exited` registers a callback that runs each time the server process exits,
  whether it was stopped or it crashed.

## Differences from C#

| C# `EmbeddedServer` | Rust |
|---|---|
| `EmbeddedServer.Instance.StartServer(options)` | `EmbeddedServer::start(options).await` returns a server; clones share it. |
| The server comes from the NuGet package and runs on an installed .NET runtime (`FrameworkVersion`, `DotNetPath`) | The self-contained package is downloaded and cached; no .NET needed. |
| `GetServerUriAsync()` | `url()`, without a trailing slash |
| `GetDocumentStore(Async)` | `document_store` and `document_store_with(DatabaseOptions)` |
| `ServerProcessExited` event | `on_process_exited(callback)` |
| `RestartServerAsync()` may move to a new port | `restart()` keeps the URL |
| The license is passed on the command line | The license and certificate password are passed in the environment, so process listings don't show them |
| `Secured(certificate.pfx, password)` | `SecurityOptions::with_certificate_path(server_pfx, password, client_certificate)`: the client certificate is a PEM `Certificate` |
