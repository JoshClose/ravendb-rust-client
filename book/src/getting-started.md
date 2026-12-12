# Getting started

> **The crate is pre-alpha.** Nothing has been published to crates.io yet. This page
> describes what works today and what the setup will look like once the first alpha is out.

## Install

The first alpha releases will be published in Phase 1, as `6.2.0-alpha.N` and
`7.2.0-alpha.N`. Until then you can depend on this line's branch on GitHub:

```toml
[dependencies]
{{#include ../generated/cargo-git.toml}}
```

Once releases are on crates.io, pin the series that matches your server with a tilde
requirement, as explained in [Choosing a version](choosing-a-version.md):

```toml
[dependencies]
{{#include ../generated/cargo-release.toml}}
```

Cargo never picks a pre-release unless asked to, so during the alpha phase the requirement
has to name one, for example `"~6.2.0-alpha.1"`.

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
