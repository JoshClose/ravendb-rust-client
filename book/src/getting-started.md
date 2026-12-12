# Getting started

> **The crate is pre-alpha.** Nothing has been published to crates.io yet, and the client
> can't connect to a server yet. This page describes what works today and what the setup
> will look like once the first alpha is out (Phase 1 of the roadmap).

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
will send it to the server in the `Raven-Client-Version` header. For now it is the only
public item of the crate:

```rust
{{#include ../examples/src/getting_started.rs:client_version}}
```

## Connect and open a session

Connecting to a server (the document store) arrives in Phase 1 and sessions in Phase 2.
This section will then show a complete first program: create a `DocumentStore`, open a
session, store a document and load it back.
