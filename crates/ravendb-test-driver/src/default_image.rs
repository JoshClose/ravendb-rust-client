//! The RavenDB server image the test driver starts by default.
//!
//! This file is the one place the default image is defined. `cargo xtask upstream bump`
//! rewrites the string literal of [`DEFAULT_IMAGE`]; the unit test below fails when it drifts
//! from `test_image` in the repository's `upstream/upstream.toml` (see PLAN.md §5.1).

/// The Docker image the test driver starts when neither `RAVENDB_TEST_URL` nor
/// `RAVENDB_TEST_IMAGE` is set.
///
/// It is the exact RavenDB server release this crate's line is synced to and tested against.
pub const DEFAULT_IMAGE: &str = "ravendb/ravendb:7.2.11-ubuntu.24.04-x64";

#[cfg(test)]
mod tests {
    use super::DEFAULT_IMAGE;
    use std::path::Path;

    /// Catches drift between this const and the branch pin. The pin file lives outside the
    /// crate, so the check only runs inside the repository, not from a published package.
    #[test]
    fn default_image_matches_upstream_pin() {
        let pin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream/upstream.toml");
        let Ok(text) = std::fs::read_to_string(&pin) else {
            eprintln!("{} not found; skipping the drift check", pin.display());
            return;
        };
        let doc: toml::Table = text.parse().expect("upstream/upstream.toml is valid TOML");
        let test_image = doc
            .get("ravendb")
            .and_then(|t| t.get("test_image"))
            .and_then(|v| v.as_str())
            .expect("upstream/upstream.toml has [ravendb] test_image");
        assert_eq!(
            DEFAULT_IMAGE, test_image,
            "DEFAULT_IMAGE in crates/ravendb-test-driver/src/default_image.rs must equal \
             test_image in upstream/upstream.toml (run `cargo xtask upstream bump`)"
        );
    }
}
