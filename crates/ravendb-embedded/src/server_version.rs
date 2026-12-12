//! The RavenDB server release [`EmbeddedServer`](crate::EmbeddedServer) downloads by default.
//!
//! This file is the one place the version is defined. `cargo xtask upstream bump` rewrites the
//! string literal of [`SERVER_VERSION`] (it is a per-line value, like the test driver's
//! `DEFAULT_IMAGE`, so `cargo xtask upstream merge-forward` keeps each line's own). The unit
//! test below fails when it drifts from `version` in the repository's `upstream/upstream.toml`.

/// The RavenDB server release downloaded when
/// [`ServerOptions::server_version`](crate::ServerOptions::server_version) isn't set: the
/// release this crate's line is synced to and tested against.
pub const SERVER_VERSION: &str = "7.2.11";

#[cfg(test)]
mod tests {
    use super::SERVER_VERSION;
    use std::path::Path;

    /// Catches drift between this const and the branch pin. The pin file lives outside the
    /// crate, so the check only runs inside the repository, not from a published package.
    #[test]
    fn server_version_matches_upstream_pin() {
        let pin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream/upstream.toml");
        let Ok(text) = std::fs::read_to_string(&pin) else {
            eprintln!("{} not found; skipping the drift check", pin.display());
            return;
        };
        let doc: toml::Table = text.parse().expect("upstream/upstream.toml is valid TOML");
        let version = doc
            .get("ravendb")
            .and_then(|t| t.get("version"))
            .and_then(|v| v.as_str())
            .expect("upstream/upstream.toml has [ravendb] version");
        assert_eq!(
            SERVER_VERSION, version,
            "SERVER_VERSION in crates/ravendb-embedded/src/server_version.rs must equal \
             version in upstream/upstream.toml (run `cargo xtask upstream bump`)"
        );
    }
}
