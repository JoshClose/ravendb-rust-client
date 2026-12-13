# RavenDB Rust Client (unofficial)

An async Rust client for [RavenDB](https://ravendb.net), ported feature by feature from the
official C# client (`RavenDB.Client`). The crate is `ravendb-client`, imported as
`ravendb_client`.

> **Unofficial.** This project is not affiliated with, endorsed by, or supported by RavenDB
> Ltd. "RavenDB" is a trademark of RavenDB Ltd., used here only to name the database this
> client talks to. See [NOTICE](NOTICE).

## Status

The client covers the C# client's API (sessions, queries, indexes, operations, the Changes
API, bulk insert, subscriptions, ongoing tasks, server and cluster operations), and its
releases on crates.io are pre-releases so far: `6.2.0-alpha.2` and `7.2.0-alpha.3`. The API can
still change before `6.2.0` and `7.2.0`. Until then, depend on the exact pre-release, because
Cargo only picks a pre-release when the requirement names one:

```toml
[dependencies]
ravendb-client = "7.2.0-alpha.3" # or "6.2.0-alpha.2" for a RavenDB 6.2 server
```

The tilde requirements below apply from the first stable releases on. [PLAN.md](PLAN.md) has the design and the roadmap;
[PARITY.md](PARITY.md) (generated from the port map) lists what is ported, file by file.

## Supported RavenDB lines

There is one release series of `ravendb-client` for each RavenDB line that RavenDB supports.
Each series is built from its own branch and tested against that line's server.

| RavenDB line | Branch | Dependency | RavenDB support ends |
|---|---|---|---|
| 7.2 (LTS) | `v7.2` | `ravendb-client = "~7.2"` | not announced (when the next LTS ships) |
| 6.2 (LTS) | `v6.2` | `ravendb-client = "~6.2"` | 2027-06-30 |

`MAJOR.MINOR` of the crate is the RavenDB line; `PATCH` is this project's own release counter.
The exact upstream version a release is synced to is in its CHANGELOG entry and in
`ravendb_client::RAVENDB_CLIENT_VERSION`. The list of lines lives in
[`upstream/lines.toml`](upstream/lines.toml).

### Pin the line with a tilde

```toml
[dependencies]
ravendb-client = "~7.2"
```

Use the series that matches your server's line. RavenDB only guarantees that a client works
with servers of its own version or newer, so a 7.2 client is not guaranteed to work with a 6.2
server. A plain `"7.2"` is a caret requirement and would also accept a future 7.3 series;
`"~7.2"` stays on 7.2.x.

An application that talks to servers on two lines can depend on both series under different
names, because 6.x and 7.x are different semver majors:

```toml
[dependencies]
ravendb_62 = { package = "ravendb-client", version = "~6.2" }
ravendb_72 = { package = "ravendb-client", version = "~7.2" }
```

## Links

- Documentation site: <https://joshclose.github.io/ravendb-rust-client/> (a guide and API
  reference per line)
- [PLAN.md](PLAN.md): design, roadmap and decisions
- [PARITY.md](PARITY.md): what is ported, per area
- [CHANGELOG.md](CHANGELOG.md)

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and the [porting guide](docs/porting-guide.md). Changes
that both lines need go to the `v6.2` branch and are merged forward to `v7.2`.

## License

[MIT](LICENSE), the same license as the upstream C# client. Portions are derived from
`RavenDB.Client`, Copyright (c) RavenDB Ltd.; see [NOTICE](NOTICE).

The documentation site's theme (`book/theme`, `book/tailwind`) is the exception: it is
based on [Tailwind Plus](https://tailwindcss.com/plus), used under the maintainer's
license, and is not MIT; see [book/theme/README.md](book/theme/README.md).
