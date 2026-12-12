//! `upstream bump <version>`: move this branch's pin (PLAN §5.4). Rewrites exactly the files in
//! [`PIN_FILES`]: the pin, and the crate version with the internal dependency versions that
//! must equal it (`--crate-version`; otherwise they are re-synced to the current one).

use anyhow::{Context, Result, bail};

use super::config::{
    UpstreamToml, get_rust_const, get_toml_string, set_rust_const, set_toml_string,
};
use super::version::{Date, Version};
use super::{Ctx, http, repo};

#[derive(Debug, clap::Args)]
pub struct Args {
    /// The upstream version to pin, e.g. 6.2.25.
    pub version: String,
    /// Use this test image instead of looking it up on Docker Hub.
    #[arg(long)]
    pub image: Option<String>,
    /// Allow moving the pin to another line (normally a line's branch stays on its line).
    #[arg(long)]
    pub allow_line_change: bool,
    /// Also set the crate version (`[workspace.package] version` and the internal dependency
    /// versions), e.g. 6.2.1. Its MAJOR.MINOR must be the pinned line. Without it the current
    /// crate version is kept, and written to the internal dependencies.
    #[arg(long)]
    pub crate_version: Option<String>,
    /// Pretend today is this date (YYYY-MM-DD) for `synced_on`.
    #[arg(long, hide = true)]
    pub today: Option<String>,
}

/// A value of the pin, written into the files below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Line,
    Version,
    Commit,
    SyncedOn,
    TestImage,
    /// The crate version: `MAJOR.MINOR` is the line, `PATCH` our own counter (PLAN §3).
    CrateVersion,
}

/// Where a value lives in a file.
#[derive(Debug, Clone, Copy)]
pub enum Slot {
    /// A string key in a TOML section (dotted section names allowed).
    Toml {
        section: &'static str,
        key: &'static str,
    },
    /// `const NAME: &str = "…";` in Rust source.
    RustConst { name: &'static str },
}

/// Every file `bump` rewrites, and which value goes where. `merge-forward` also uses this
/// table: these values belong to one line, so the target branch keeps its own.
pub const PIN_FILES: &[(&str, Slot, Field)] = &[
    (
        "upstream/upstream.toml",
        Slot::Toml {
            section: "ravendb",
            key: "line",
        },
        Field::Line,
    ),
    (
        "upstream/upstream.toml",
        Slot::Toml {
            section: "ravendb",
            key: "version",
        },
        Field::Version,
    ),
    (
        "upstream/upstream.toml",
        Slot::Toml {
            section: "ravendb",
            key: "commit",
        },
        Field::Commit,
    ),
    (
        "upstream/upstream.toml",
        Slot::Toml {
            section: "ravendb",
            key: "synced_on",
        },
        Field::SyncedOn,
    ),
    (
        "upstream/upstream.toml",
        Slot::Toml {
            section: "ravendb",
            key: "test_image",
        },
        Field::TestImage,
    ),
    (
        "crates/ravendb-client/Cargo.toml",
        Slot::Toml {
            section: "package.metadata.ravendb",
            key: "upstream-version",
        },
        Field::Version,
    ),
    (
        "crates/ravendb-client/src/lib.rs",
        Slot::RustConst {
            name: "RAVENDB_CLIENT_VERSION",
        },
        Field::Version,
    ),
    (
        "crates/ravendb-test-driver/src/default_image.rs",
        Slot::RustConst {
            name: "DEFAULT_IMAGE",
        },
        Field::TestImage,
    ),
    (
        "Cargo.toml",
        Slot::Toml {
            section: "workspace.package",
            key: "version",
        },
        Field::CrateVersion,
    ),
    (
        "Cargo.toml",
        Slot::Toml {
            section: "workspace.dependencies.ravendb-client",
            key: "version",
        },
        Field::CrateVersion,
    ),
    (
        "Cargo.toml",
        Slot::Toml {
            section: "workspace.dependencies.ravendb-client-derive",
            key: "version",
        },
        Field::CrateVersion,
    ),
    (
        "Cargo.toml",
        Slot::Toml {
            section: "workspace.dependencies.ravendb-embedded",
            key: "version",
        },
        Field::CrateVersion,
    ),
    (
        "crates/ravendb-embedded/src/server_version.rs",
        Slot::RustConst {
            name: "SERVER_VERSION",
        },
        Field::Version,
    ),
];

/// The new pin's values.
#[derive(Debug, Clone)]
pub struct PinValues {
    pub line: String,
    pub version: String,
    pub commit: String,
    pub synced_on: String,
    pub test_image: String,
    pub crate_version: String,
}

impl PinValues {
    pub fn get(&self, f: Field) -> &str {
        match f {
            Field::Line => &self.line,
            Field::Version => &self.version,
            Field::Commit => &self.commit,
            Field::SyncedOn => &self.synced_on,
            Field::TestImage => &self.test_image,
            Field::CrateVersion => &self.crate_version,
        }
    }
}

pub fn read_slot(text: &str, slot: Slot) -> Option<String> {
    match slot {
        Slot::Toml { section, key } => get_toml_string(text, section, key),
        Slot::RustConst { name } => get_rust_const(text, name),
    }
}

pub fn write_slot(text: &str, slot: Slot, value: &str) -> Result<String> {
    match slot {
        Slot::Toml { section, key } => set_toml_string(text, section, key, value),
        Slot::RustConst { name } => set_rust_const(text, name, value),
    }
}

/// Rewrites every file in [`PIN_FILES`] under `ctx.root`. Returns (file, old, new) per change.
pub fn apply(ctx: &Ctx, values: &PinValues) -> Result<Vec<(String, String, String)>> {
    // Read and rewrite everything in memory first, so a failure leaves no file half-bumped.
    let mut files: Vec<(&str, String)> = Vec::new();
    let mut changes = Vec::new();
    for (file, slot, field) in PIN_FILES {
        let idx = match files.iter().position(|(f, _)| f == file) {
            Some(i) => i,
            None => {
                let path = ctx.root.join(file);
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("reading {}", path.display()))?;
                files.push((file, text));
                files.len() - 1
            }
        };
        let old = read_slot(&files[idx].1, *slot).unwrap_or_default();
        let new = values.get(*field);
        files[idx].1 =
            write_slot(&files[idx].1, *slot, new).with_context(|| format!("updating {file}"))?;
        changes.push((format!("{file} {}", slot_name(*slot)), old, new.to_owned()));
    }
    for (file, text) in files {
        std::fs::write(ctx.root.join(file), text).with_context(|| format!("writing {file}"))?;
    }
    Ok(changes)
}

fn slot_name(slot: Slot) -> String {
    match slot {
        Slot::Toml { section, key } => format!("[{section}] {key}"),
        Slot::RustConst { name } => name.to_owned(),
    }
}

/// The crate version to write: `requested`, or else the `current` one, which must be on `line`
/// (`MAJOR.MINOR`). A pre-release (`6.2.0-alpha.1`) is fine; build metadata is not, because
/// crates.io ignores it (PLAN §3).
pub fn crate_version_for(line: &str, requested: Option<&str>, current: &str) -> Result<String> {
    let v = requested.unwrap_or(current);
    let (core, pre) = v.split_once('-').unwrap_or((v, ""));
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
        || v.contains('+')
        || (v.contains('-') && pre.is_empty())
    {
        bail!("`{v}` is not a crate version (MAJOR.MINOR.PATCH[-pre])");
    }
    let crate_line = format!("{}.{}", parts[0], parts[1]);
    if crate_line != line {
        match requested {
            Some(_) => {
                bail!("crate version {v} is not on line {line} (MAJOR.MINOR must be {line})")
            }
            None => bail!(
                "the crate version {v} is not on line {line}; pass --crate-version {line}.0-alpha.0 (or the version to release)"
            ),
        }
    }
    Ok(v.to_owned())
}

pub fn run(ctx: &Ctx, args: Args) -> Result<()> {
    let upstream = UpstreamToml::load(&ctx.upstream_toml())?;
    let v = Version::parse(&args.version);
    if !v.is_stable() || v.parts.len() != 3 {
        bail!(
            "`{}` is not a stable release version (MAJOR.MINOR.PATCH)",
            args.version
        );
    }
    let line = v.line();
    if line != upstream.ravendb.line && !args.allow_line_change {
        bail!(
            "{} is on line {line}, but this branch pins line {}; pass --allow-line-change if that is intended",
            args.version,
            upstream.ravendb.line
        );
    }
    let commit = repo::tag_commit(ctx, &args.version)?;
    let test_image = match &args.image {
        Some(i) => i.clone(),
        None => {
            let tags = http::docker_tags(&args.version)?;
            http::pick_test_image(&args.version, &tags).with_context(|| {
                format!(
                    "Docker Hub has no ravendb/ravendb:{}-ubuntu.*-x64 image yet; pass --image to choose one",
                    args.version
                )
            })?
        }
    };
    let synced_on = match &args.today {
        Some(d) => Date::parse(d)
            .with_context(|| format!("bad --today `{d}`"))?
            .to_string(),
        None => Date::today().to_string(),
    };
    let manifest = std::fs::read_to_string(ctx.root.join("Cargo.toml"))
        .context("reading the workspace Cargo.toml")?;
    let current = get_toml_string(&manifest, "workspace.package", "version")
        .context("no [workspace.package] version in Cargo.toml")?;
    let crate_version = crate_version_for(&line, args.crate_version.as_deref(), &current)?;
    let values = PinValues {
        line,
        version: args.version.clone(),
        commit,
        synced_on,
        test_image,
        crate_version,
    };
    for (what, old, new) in apply(ctx, &values)? {
        if old == new {
            println!("  {what}: {new} (unchanged)");
        } else {
            println!("  {what}: {old} → {new}");
        }
    }
    println!(
        "bumped to {}. Next: `cargo xtask upstream fetch`, `upstream init-map`, then sync the drift (PLAN §5.5).",
        args.version
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_rewrites_every_listed_file() {
        let dir = std::env::temp_dir().join(format!("xtask-bump-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("upstream")).unwrap();
        std::fs::create_dir_all(dir.join("crates/ravendb-client/src")).unwrap();
        std::fs::create_dir_all(dir.join("crates/ravendb-test-driver/src")).unwrap();
        std::fs::create_dir_all(dir.join("crates/ravendb-embedded/src")).unwrap();
        std::fs::write(
            dir.join("crates/ravendb-embedded/src/server_version.rs"),
            "/// doc\npub const SERVER_VERSION: &str = \"6.2.24\";\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("crates/ravendb-test-driver/src/default_image.rs"),
            "/// doc\npub const DEFAULT_IMAGE: &str = \"ravendb/ravendb:6.2.24-ubuntu.22.04-x64\";\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("upstream/upstream.toml"),
            "[ravendb]\nline       = \"6.2\"\nversion    = \"6.2.24\"  # c\ncommit     = \"aaa\"\nsynced_on  = \"2026-12-11\"\ntest_image = \"ravendb/ravendb:6.2.24-ubuntu.22.04-x64\"\n\n[tracked_paths]\nprimary = [\"src/Raven.Client\"]\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("crates/ravendb-client/Cargo.toml"),
            "[package]\nname = \"ravendb-client\"\n\n[package.metadata.ravendb]\nupstream-version = \"6.2.24\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("crates/ravendb-client/src/lib.rs"),
            "pub const RAVENDB_CLIENT_VERSION: &str = \"6.2.24\";\n",
        )
        .unwrap();
        std::fs::write(dir.join("Cargo.toml"), ROOT_MANIFEST).unwrap();
        let ctx = Ctx { root: dir.clone() };
        let values = PinValues {
            line: "6.2".into(),
            version: "6.2.25".into(),
            commit: "bbb".into(),
            synced_on: "2027-01-02".into(),
            test_image: "ravendb/ravendb:6.2.25-ubuntu.22.04-x64".into(),
            crate_version: "6.2.1".into(),
        };
        let changes = apply(&ctx, &values).unwrap();
        assert_eq!(changes.len(), PIN_FILES.len());
        let up = UpstreamToml::load(&dir.join("upstream/upstream.toml")).unwrap();
        assert_eq!(up.ravendb.version, "6.2.25");
        assert_eq!(up.ravendb.commit, "bbb");
        assert_eq!(up.ravendb.synced_on, "2027-01-02");
        assert_eq!(
            up.ravendb.test_image,
            "ravendb/ravendb:6.2.25-ubuntu.22.04-x64"
        );
        let text = std::fs::read_to_string(dir.join("upstream/upstream.toml")).unwrap();
        assert!(text.contains("version    = \"6.2.25\"  # c\n"));
        let cargo = std::fs::read_to_string(dir.join("crates/ravendb-client/Cargo.toml")).unwrap();
        assert!(cargo.contains("upstream-version = \"6.2.25\""));
        let lib = std::fs::read_to_string(dir.join("crates/ravendb-client/src/lib.rs")).unwrap();
        assert!(lib.contains("\"6.2.25\""));
        let image =
            std::fs::read_to_string(dir.join("crates/ravendb-test-driver/src/default_image.rs"))
                .unwrap();
        assert_eq!(
            image,
            "/// doc\npub const DEFAULT_IMAGE: &str = \"ravendb/ravendb:6.2.25-ubuntu.22.04-x64\";\n"
        );
        let server_version =
            std::fs::read_to_string(dir.join("crates/ravendb-embedded/src/server_version.rs"))
                .unwrap();
        assert_eq!(
            server_version,
            "/// doc\npub const SERVER_VERSION: &str = \"6.2.25\";\n"
        );
        let root = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        assert_eq!(root, ROOT_MANIFEST.replace("6.2.0-alpha.0", "6.2.1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    const ROOT_MANIFEST: &str = "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"6.2.0-alpha.0\"\nedition = \"2024\"\n\n[workspace.dependencies.ravendb-client]\npath = \"crates/ravendb-client\"\nversion = \"6.2.0-alpha.0\"\n\n[workspace.dependencies.ravendb-client-derive]\npath = \"crates/ravendb-client-derive\"\nversion = \"6.2.0-alpha.0\" # same\n\n[workspace.dependencies.ravendb-embedded]\npath = \"crates/ravendb-embedded\"\nversion = \"6.2.0-alpha.0\"\n\n[workspace.dependencies.ravendb-test-driver]\npath = \"crates/ravendb-test-driver\"\n";

    #[test]
    fn crate_version_stays_on_the_line() {
        assert_eq!(
            crate_version_for("6.2", None, "6.2.0-alpha.0").unwrap(),
            "6.2.0-alpha.0"
        );
        assert_eq!(
            crate_version_for("6.2", Some("6.2.1"), "6.2.0-alpha.0").unwrap(),
            "6.2.1"
        );
        // A line change (cutting v8.0 from v7.2) needs an explicit crate version.
        let e = crate_version_for("8.0", None, "7.2.3").unwrap_err();
        assert!(e.to_string().contains("--crate-version"), "{e}");
        assert_eq!(
            crate_version_for("8.0", Some("8.0.0-alpha.0"), "7.2.3").unwrap(),
            "8.0.0-alpha.0"
        );
        for bad in ["7.2.0", "6.2", "6.2.x", "6.2.1+meta", "6.2.1-"] {
            assert!(
                crate_version_for("6.2", Some(bad), "6.2.0").is_err(),
                "{bad}"
            );
        }
    }

    /// Crates that ship their own LICENSE and NOTICE (cargo only packages files inside the
    /// crate) keep them identical to the root files.
    #[test]
    fn crate_license_copies_match_the_root() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let read = |p: &std::path::Path| std::fs::read_to_string(p).unwrap().replace("\r\n", "\n");
        let mut copies = 0;
        for entry in std::fs::read_dir(root.join("crates")).unwrap() {
            let dir = entry.unwrap().path();
            for file in ["LICENSE", "NOTICE"] {
                if dir.join(file).exists() {
                    assert_eq!(
                        read(&dir.join(file)),
                        read(&root.join(file)),
                        "{}",
                        dir.join(file).display()
                    );
                    copies += 1;
                }
            }
        }
        assert!(copies >= 2, "ravendb-client ships LICENSE and NOTICE");
    }

    /// The root manifest's internal dependencies that carry a version (`cargo publish` refuses
    /// path dependencies without one). Each must equal `[workspace.package] version`.
    const VERSIONED_INTERNAL_DEPENDENCIES: &[&str] = &[
        "ravendb-client",
        "ravendb-client-derive",
        "ravendb-embedded",
    ];

    /// The real workspace: every internal path dependency of a published crate is versioned
    /// through `[workspace.dependencies]`, at `[workspace.package] version`, and the per-line
    /// table covers each of them.
    #[test]
    fn workspace_internal_dependencies_carry_the_crate_version() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let text = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
        let manifest: toml::Table = toml::from_str(&text).unwrap();
        let version = get_toml_string(&text, "workspace.package", "version").unwrap();
        for (file, slot, field) in PIN_FILES {
            if *field == Field::CrateVersion {
                assert_eq!(*file, "Cargo.toml");
                assert_eq!(read_slot(&text, *slot).as_deref(), Some(version.as_str()));
            }
        }
        let deps = manifest["workspace"]["dependencies"].as_table().unwrap();
        for name in VERSIONED_INTERNAL_DEPENDENCIES {
            assert!(
                PIN_FILES.iter().any(|(_, s, _)| matches!(s, Slot::Toml { section, .. } if *section == format!("workspace.dependencies.{name}"))),
                "{name} is not in PIN_FILES"
            );
            assert_eq!(
                deps[*name]["version"].as_str(),
                Some(version.as_str()),
                "{name}"
            );
        }
        // Published members use the workspace entries, never a bare path, for normal and
        // build dependencies (dev-dependencies may stay unversioned: cargo drops them).
        let members = manifest["workspace"]["members"].as_array().unwrap();
        for member in members.iter().map(|m| m.as_str().unwrap()) {
            let m: toml::Table = toml::from_str(
                &std::fs::read_to_string(root.join(member).join("Cargo.toml")).unwrap(),
            )
            .unwrap();
            let publish = m["package"].get("publish").and_then(toml::Value::as_bool) != Some(false);
            if !publish {
                continue;
            }
            for section in ["dependencies", "build-dependencies"] {
                let Some(table) = m.get(section).and_then(toml::Value::as_table) else {
                    continue;
                };
                for (dep, spec) in table {
                    let path = spec.get("path").is_some();
                    let version = spec.get("version").is_some();
                    let workspace =
                        spec.get("workspace").and_then(toml::Value::as_bool) == Some(true);
                    assert!(
                        !path || version,
                        "{member}: [{section}] {dep} is a path dependency without a version"
                    );
                    if workspace && deps.get(dep).and_then(|d| d.get("path")).is_some() {
                        assert!(
                            deps[dep].get("version").is_some(),
                            "{member}: [{section}] {dep}: the workspace entry has no version"
                        );
                    }
                }
            }
        }
    }
}
