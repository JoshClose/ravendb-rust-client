<p class="rdb-logo"><img src="brand/logo.svg" alt="ravendb-client" width="488" height="276"><img src="brand/logo-dark.svg" alt="ravendb-client" width="488" height="276"></p>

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

The client covers the C# client's API: the document store and request executor, sessions,
queries, indexes, operations, attachments, counters, time series, revisions, the Changes API,
bulk insert, streaming, subscriptions, export and import, ongoing tasks, and server and
cluster operations. LINQ is replaced by the query builder, and the .NET-specific plumbing
isn't needed. [Feature parity](parity.md) lists, file by file, what is ported. The releases on
crates.io so far are pre-releases (`6.2.0-alpha.N` and `7.2.0-alpha.N`); `6.2.0` and `7.2.0`
follow.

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
