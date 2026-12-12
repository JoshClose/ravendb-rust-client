# ravendb-client-derive

Derive macros for [`ravendb-client`](https://crates.io/crates/ravendb-client), an unofficial
Rust client for [RavenDB](https://ravendb.net). Use them through `ravendb-client`, which
re-exports them (`ravendb_client::Document`, `ravendb_client::TimeSeriesValues`); this crate
is not meant to be a direct dependency.

- `#[derive(Document)]` gives a type what the C# client finds by reflection: its identity
  property, its collection and the type name written to the metadata.
- `#[derive(TimeSeriesValues)]` maps a struct to the values of a typed time-series entry.

Its version always equals the `ravendb-client` version it belongs to: `MAJOR.MINOR` is the
RavenDB line (6.2, 7.2). See the
[documentation site](https://joshclose.github.io/ravendb-rust-client/).

> **Unofficial.** This project is not affiliated with, endorsed by, or supported by RavenDB
> Ltd. "RavenDB" is a trademark of RavenDB Ltd. See [NOTICE](NOTICE).

## License

MIT; see [LICENSE](LICENSE) and [NOTICE](NOTICE).
