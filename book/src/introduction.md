# Introduction

`ravendb-client` is an async Rust client for [RavenDB](https://ravendb.net), the NoSQL
document database. It is a port of the official C# client, `RavenDB.Client`, done feature
by feature, with the C# source as the specification. The goal is the same feature set,
written as idiomatic, async-first Rust on [tokio](https://tokio.rs).

> **This is an unofficial project.** It is not affiliated with, endorsed by, or supported
> by RavenDB Ltd. "RavenDB" is a trademark of RavenDB Ltd, and this site uses the name only
> to say which database the client works with. For the official clients and their support,
> see [ravendb.net](https://ravendb.net).

## Status

The project is at the very beginning (Phase 0 of the
[roadmap](https://github.com/JoshClose/ravendb-rust-client/blob/HEAD/PLAN.md#9-roadmap)):
the repository, the tooling that keeps the port in sync with upstream, and this site exist,
but the client can't talk to a server yet. Most pages of this guide say what is coming and
in which phase. [Feature parity](parity.md) shows exactly how much of the C# client has been
ported so far.

## One release series per RavenDB line

There is one release series of the crate for each RavenDB line that RavenDB supports, and
one version of this guide for each of them. Use the menu at the top of the page to switch
between lines. [Choosing a version](choosing-a-version.md) explains which series goes with
which server.

## How this guide is organized

- **Getting started** covers installing the crate and picking a line.
- **Client API**, **Querying and indexes** and **Features** follow the structure of
  RavenDB's own documentation, so it is easy to find the matching official article.
- **Reference** has the [API reference](api-reference.md) (rustdoc), the
  [feature parity](parity.md) report, the [changelog](changelog.md) and how to
  [contribute](contributing.md).

Every code sample in this guide is compiled and tested in CI, so the samples show code that
works with this line of the crate.
