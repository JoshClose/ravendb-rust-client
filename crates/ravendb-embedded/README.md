# ravendb-embedded

Run a local RavenDB server from Rust, for [`ravendb-client`](https://crates.io/crates/ravendb-client),
an unofficial Rust client for [RavenDB](https://ravendb.net). Ported from `Raven.Embedded`:
`EmbeddedServer::start` downloads the official, self-contained RavenDB server package for
this platform (once per version, into the user cache directory), starts it, and hands out
document stores for its databases.

The server is not part of this crate: it is downloaded from RavenDB Ltd. and licensed by
them. Running it needs a RavenDB license that covers your use, as any RavenDB server does.

Its version always equals the `ravendb-client` version it belongs to: `MAJOR.MINOR` is the
RavenDB line (6.2, 7.2), and it downloads that line's server release. See the
[embedded server guide](https://joshclose.github.io/ravendb-rust-client/embedded.html).

> **Unofficial.** This project is not affiliated with, endorsed by, or supported by RavenDB
> Ltd. "RavenDB" is a trademark of RavenDB Ltd. See [NOTICE](NOTICE).

## License

MIT; see [LICENSE](LICENSE) and [NOTICE](NOTICE).
