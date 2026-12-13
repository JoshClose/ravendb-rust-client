# Choosing a version

There is one release series of `ravendb-client` for every RavenDB line that RavenDB
supports. Pick the series that matches the server you connect to.

## Supported lines

{{#include ../generated/lines.md}}

The table is generated from `upstream/lines.toml`, the project's list of the lines it ships.
That list follows [RavenDB's support policy](https://ravendb.net/legal/cloud/support-policy):
when RavenDB adds a line, a new series starts, and when a line reaches the end of its
support, its series gets a final release and its branch is frozen. Guides for lines past
the end of support stay on this site, with a banner on every page.

## Which series goes with which server

| Your server | Use | Why |
|---|---|---|
| RavenDB 6.2 | `ravendb-client = "~6.2"` | A 6.2 client speaks the 6.2 protocol and has exactly the 6.2 features. |
| RavenDB 7.2 | `ravendb-client = "~7.2"` | Only the 7.2 series has the features added since 6.2: AI integration, vector search, the CDC sink and schema validation. |

RavenDB guarantees that a client works with servers of its **own version or newer**. A 7.2
client is therefore not guaranteed to work with a 6.2 server, while a 6.2 client keeps
working when the server is upgraded to 7.2. If you plan to upgrade the server, upgrade the
server first and the client afterwards.

## How version numbers work

- `MAJOR.MINOR` is the RavenDB line the crate targets and is tested against: the `6.2.x`
  series is for RavenDB 6.2, the `7.2.x` series for RavenDB 7.2.
- `PATCH` is the project's own release counter within that line. It does not match the
  upstream patch number.
- Each release records the exact upstream `RavenDB.Client` version it is synced to: in the
  changelog, in the `RAVENDB_CLIENT_VERSION` constant, and in the `Raven-Client-Version`
  header it sends.
- Pre-releases (`-alpha.N`, then `-beta.N`) come before a line's first stable release,
  `MAJOR.MINOR.0`. Both lines are at that stage (`6.2.0-alpha.N` and `7.2.0-alpha.N`). Cargo
  only picks a pre-release when the requirement names one, so until a line's first stable
  release, depend on the exact pre-release version.
  [Getting started](getting-started.md#install) shows the current one for this line.

## Pin the line with a tilde

Write the requirement with a tilde: `"~7.2"` accepts every `7.2.x` release and nothing
else. A plain `"7.2"` is a caret requirement, which would also accept a future `7.3` series.
RavenDB doesn't guarantee that a 7.3 client works with a 7.2 server, so a caret requirement
could silently move your app to a client that is too new for its server.

Breaking changes to the Rust API only happen when a new major line starts (`6.x` to `7.x`).
A new minor line within a major stays source compatible.

## Using two lines in one app

`6.x` and `7.x` are different semver majors, so one app can use both series at once through
renamed dependencies, for example while it moves from one server to another:

```toml
[dependencies]
ravendb_62 = { package = "ravendb-client", version = "~6.2" }
ravendb_72 = { package = "ravendb-client", version = "~7.2" }
```
