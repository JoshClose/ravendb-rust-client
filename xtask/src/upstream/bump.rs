//! `upstream bump <version>`: move this branch's pin (PLAN §5.4). Rewrites exactly the files in
//! [`PIN_FILES`].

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
}

impl PinValues {
    pub fn get(&self, f: Field) -> &str {
        match f {
            Field::Line => &self.line,
            Field::Version => &self.version,
            Field::Commit => &self.commit,
            Field::SyncedOn => &self.synced_on,
            Field::TestImage => &self.test_image,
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
    let values = PinValues {
        line,
        version: args.version.clone(),
        commit,
        synced_on,
        test_image,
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
        let ctx = Ctx { root: dir.clone() };
        let values = PinValues {
            line: "6.2".into(),
            version: "6.2.25".into(),
            commit: "bbb".into(),
            synced_on: "2027-01-02".into(),
            test_image: "ravendb/ravendb:6.2.25-ubuntu.22.04-x64".into(),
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
        let _ = std::fs::remove_dir_all(&dir);
    }
}
