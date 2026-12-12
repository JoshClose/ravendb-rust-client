# ravendb-test-driver

Test support for [`ravendb-client`](https://crates.io/crates/ravendb-client), an unofficial
Rust client for [RavenDB](https://ravendb.net), ported from `Raven.TestDriver`. It runs a
RavenDB server for your tests (a Docker container from the official image, or an existing
server at `RAVENDB_TEST_URL`) and gives each test a document store on a database of its own,
deleted when the store is dropped.

```toml
[dev-dependencies]
ravendb-test-driver = "7.2"
```

Its version always equals the `ravendb-client` version it belongs to: `MAJOR.MINOR` is the
RavenDB line (6.2, 7.2). See the
[testing guide](https://joshclose.github.io/ravendb-rust-client/testing.html).

> **Unofficial.** This project is not affiliated with, endorsed by, or supported by RavenDB
> Ltd. "RavenDB" is a trademark of RavenDB Ltd. See [NOTICE](NOTICE).

## License

MIT; see [LICENSE](LICENSE) and [NOTICE](NOTICE).
