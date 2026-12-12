//! HTTP for NuGet and Docker Hub.

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;

pub const NUGET_INDEX: &str = "https://api.nuget.org/v3-flatcontainer/ravendb.client/index.json";

/// GETs `url` and parses the JSON body.
pub fn get_json<T: DeserializeOwned>(url: &str) -> Result<T> {
    let mut resp = ureq::get(url)
        .header("User-Agent", "xtask")
        .header("Accept", "application/json")
        .call()
        .with_context(|| format!("GET {url}"))?;
    resp.body_mut()
        .read_json::<T>()
        .with_context(|| format!("parsing the JSON from {url}"))
}

#[derive(Debug, serde::Deserialize)]
struct NugetIndex {
    versions: Vec<String>,
}

/// Every `RavenDB.Client` version on NuGet, pre-releases included.
pub fn nuget_versions() -> Result<Vec<String>> {
    Ok(get_json::<NugetIndex>(NUGET_INDEX)?.versions)
}

#[derive(Debug, serde::Deserialize)]
struct DockerTags {
    #[serde(default)]
    results: Vec<DockerTag>,
}

#[derive(Debug, serde::Deserialize)]
struct DockerTag {
    name: String,
}

/// The `ravendb/ravendb` Docker Hub tags whose names contain `version`.
pub fn docker_tags(version: &str) -> Result<Vec<String>> {
    let url = format!(
        "https://hub.docker.com/v2/repositories/ravendb/ravendb/tags?name={version}&page_size=100"
    );
    Ok(get_json::<DockerTags>(&url)?
        .results
        .into_iter()
        .map(|t| t.name)
        .collect())
}

/// The preferred test image tag for a version: `<version>-ubuntu.<release>-x64`, newest Ubuntu
/// release first.
pub fn pick_test_image(version: &str, tags: &[String]) -> Option<String> {
    let prefix = format!("{version}-ubuntu.");
    tags.iter()
        .filter_map(|t| {
            let ubuntu = t.strip_prefix(&prefix)?.strip_suffix("-x64")?;
            ubuntu
                .split('.')
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
                .then(|| (super::version::Version::parse(ubuntu), t))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, t)| format!("ravendb/ravendb:{t}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_ubuntu_x64() {
        let tags: Vec<String> = [
            "6.2.24-ubuntu.22.04-arm64v8",
            "6.2.24-ubuntu.22.04-x64",
            "6.2.24-windows-1809",
            "6.2.240-ubuntu.24.04-x64",
            "6.2.24-ubuntu.20.04-x64",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            pick_test_image("6.2.24", &tags).as_deref(),
            Some("ravendb/ravendb:6.2.24-ubuntu.22.04-x64")
        );
        assert_eq!(pick_test_image("6.2.25", &tags), None);
    }
}
