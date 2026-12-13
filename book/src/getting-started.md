# Getting started

> **Pre-release.** The releases on crates.io are pre-releases so far (`6.2.0-alpha.N` and
> `7.2.0-alpha.N`). The API can still change before `6.2.0` and `7.2.0`.

## Install

Add the release series that matches your server, as explained in
[Choosing a version](choosing-a-version.md):

```toml
[dependencies]
{{#include ../generated/cargo-release.toml}}
```

While a line only has pre-releases, the requirement names the exact version, because Cargo
picks a pre-release only when the requirement names one. From the line's first stable
release on, it is a tilde requirement such as `"~6.2"`.

To follow this line's branch on GitHub instead of its releases:

```toml
[dependencies]
{{#include ../generated/cargo-git.toml}}
```

## Pick a line

Use the series that matches the RavenDB server you connect to: `6.2.x` for a 6.2 server,
`7.2.x` for a 7.2 server. A client is only guaranteed to work with servers of its own
version or newer. [Choosing a version](choosing-a-version.md) has the details and the
support dates.

## Check which upstream version you have

Each release of the crate records the exact `RavenDB.Client` release it is synced to, and
sends it to the server in the `Raven-Client-Version` header:

```rust
{{#include ../examples/src/getting_started.rs:client_version}}
```

## Connect and open a session

A first program: create a `DocumentStore`, open a session, store a document and load it
back. Add `serde` (with its `derive` feature) and `tokio` to your dependencies.

```rust
{{#include ../examples/src/getting_started.rs:first_program}}
```

Create one `DocumentStore` per application and share it; open a session per unit of
work. [Document store](client-api/document-store.md) covers the store's settings, and
[Session](client-api/session.md) the session.
