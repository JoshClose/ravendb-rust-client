//! Samples for `book/src/getting-started.md`.

// ANCHOR: client_version
use ravendb_client::RAVENDB_CLIENT_VERSION;

/// Describes the upstream `RavenDB.Client` release this build of the crate is synced to.
pub fn client_version_banner() -> String {
    format!("ravendb-client, synced to RavenDB.Client {RAVENDB_CLIENT_VERSION}")
}
// ANCHOR_END: client_version

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_names_the_upstream_version() {
        let banner = client_version_banner();
        assert!(banner.ends_with(RAVENDB_CLIENT_VERSION), "{banner}");
    }

    /// The crate's `MAJOR.MINOR` is the RavenDB line it targets (PLAN.md §3), so the upstream
    /// version it is synced to must belong to the same line.
    #[test]
    fn upstream_version_belongs_to_the_crate_line() {
        let crate_version = ravendb_client_crate_version();
        let line: Vec<&str> = crate_version.split('.').take(2).collect();
        let upstream: Vec<&str> = RAVENDB_CLIENT_VERSION.split('.').collect();

        assert_eq!(
            upstream.len(),
            3,
            "{RAVENDB_CLIENT_VERSION} is not MAJOR.MINOR.PATCH"
        );
        assert!(
            upstream.iter().all(|part| part.parse::<u32>().is_ok()),
            "{RAVENDB_CLIENT_VERSION} is not numeric"
        );
        assert_eq!(
            upstream[..2],
            line[..],
            "crate {crate_version} is synced to RavenDB.Client {RAVENDB_CLIENT_VERSION}"
        );
    }

    /// This crate shares the workspace version with `ravendb-client`.
    fn ravendb_client_crate_version() -> &'static str {
        env!("CARGO_PKG_VERSION")
    }
}
