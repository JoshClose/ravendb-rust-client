# RavenDB Rust Client (unofficial)

A planned full-featured, async Rust client for [RavenDB](https://ravendb.net), ported from
the official C# client (`RavenDB.Client`).

> **Status: planning.** There is no usable code yet. [PLAN.md](PLAN.md) describes the design,
> the roadmap, and how the client will be kept in sync with upstream RavenDB releases.

## Supported RavenDB lines

There will be one release series of the `ravendb-client` crate for each RavenDB line that
RavenDB supports:

| RavenDB line | Crate series | RavenDB support ends |
|---|---|---|
| 7.2 (LTS) | `ravendb-client = "~7.2"` | not yet announced |
| 6.2 (LTS) | `ravendb-client = "~6.2"` | 2027-06-30 |

Pin the series with a tilde (`~`). A plain `"7.2"` would also accept a future 7.3 series,
and RavenDB doesn't guarantee that a newer client works with an older server.

## Not affiliated with RavenDB Ltd

This is an unofficial project. It is not affiliated with, endorsed by, or supported by
RavenDB Ltd. "RavenDB" is a trademark of RavenDB Ltd. See [NOTICE](NOTICE).

## License

[MIT](LICENSE).
