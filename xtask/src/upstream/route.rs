//! `route <file>`: which branch work on a C# file starts on (PLAN §3), decided by comparing the
//! file's blob at every line's pin.

use anyhow::{Context, Result, bail};

use super::Ctx;
use super::config::{LinesToml, UpstreamToml};
use super::lines::{self, LinePin};
use super::mark::normalize;
use super::repo::Upstream;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// A path relative to `src/Raven.Client` (`Documents/Session/DocumentSession.cs`) or a full
    /// repository path (`src/Sparrow/Size.cs`).
    pub file: String,
}

/// The routing decision for one file. `blobs` is ordered oldest line first.
#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    NotFound,
    /// Present and identical in every line.
    Identical {
        start: usize,
    },
    /// Present from line `start` on, with different content in some lines.
    Differs {
        start: usize,
    },
    /// Present from line `start` on (not in the older lines), identical where present.
    NewerOnly {
        start: usize,
        identical: bool,
    },
}

/// Pure routing rule over the per-line blobs (oldest first).
pub fn decide(blobs: &[Option<String>]) -> Route {
    let Some(start) = blobs.iter().position(Option::is_some) else {
        return Route::NotFound;
    };
    let present: Vec<&String> = blobs.iter().flatten().collect();
    let identical = present.windows(2).all(|w| w[0] == w[1]);
    let everywhere = blobs.iter().all(Option::is_some);
    match (start, everywhere, identical) {
        (0, true, true) => Route::Identical { start },
        (0, _, _) => Route::Differs { start },
        _ => Route::NewerOnly { start, identical },
    }
}

pub fn run(ctx: &Ctx, args: Args) -> Result<()> {
    let upstream = UpstreamToml::load(&ctx.upstream_toml())?;
    let lines_toml = LinesToml::load(&ctx.lines_toml())?;
    let repo = Upstream::open(ctx)?;
    let path = normalize(&args.file);
    let pins = lines::resolve(ctx, &upstream, &lines_toml)?;
    if pins.is_empty() {
        bail!("{} lists no lines", ctx.lines_toml().display());
    }

    let mut blobs = Vec::new();
    println!("{path}");
    for pin in &pins {
        let commit = pin_commit(&repo, pin)?;
        let blob = super::git::blob_at(repo.path(), &commit, &path)?;
        let version = pin
            .version
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        println!(
            "  {:<5} {:<8} {:<12} {}   (pin from {})",
            pin.line.line,
            version,
            blob.as_deref().map(|b| &b[..10]).unwrap_or("absent"),
            pin.line.branch,
            pin.source
        );
        blobs.push(blob);
    }

    let branch = |i: usize| pins[i].line.branch.as_str();
    let oldest = 0;
    let newer_lines = |from: usize| -> String {
        pins[from..]
            .iter()
            .map(|p| p.line.line.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let removed: Vec<&str> = pins
        .iter()
        .zip(&blobs)
        .skip_while(|(_, b)| b.is_none())
        .filter(|(_, b)| b.is_none())
        .map(|(p, _)| p.line.line.as_str())
        .collect();
    match decide(&blobs) {
        Route::NotFound => bail!("{path} does not exist at any line's pin"),
        Route::Identical { .. } => println!(
            "→ identical in all lines: implement on {} and merge forward; nothing more to do.",
            branch(oldest)
        ),
        Route::Differs { .. } => println!(
            "→ differs between lines: implement the {} form on {} and merge forward; newer lines then show it as drift and adapt it in their sync.",
            pins[oldest].line.line,
            branch(oldest)
        ),
        Route::NewerOnly { start, identical } => println!(
            "→ only in newer lines ({}): implement directly on {}{}.",
            newer_lines(start),
            branch(start),
            if identical {
                ""
            } else {
                " and merge forward; later lines adapt it in their sync"
            }
        ),
    }
    if !removed.is_empty() {
        println!(
            "  note: absent again in {} (removed upstream in those lines)",
            removed.join(", ")
        );
    }
    Ok(())
}

/// The commit of a line's pin: given, or resolved from the version tag in the clone.
pub fn pin_commit(repo: &Upstream, pin: &LinePin) -> Result<String> {
    if let Some(c) = &pin.commit {
        return repo.require_commit(c);
    }
    let v = pin
        .version
        .as_ref()
        .with_context(|| format!("line {}: no pin and no stable tag found", pin.line.line))?;
    repo.tag_commit(&v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(s: &[Option<&str>]) -> Vec<Option<String>> {
        s.iter().map(|o| o.map(str::to_owned)).collect()
    }

    #[test]
    fn decisions() {
        assert_eq!(
            decide(&b(&[Some("a"), Some("a")])),
            Route::Identical { start: 0 }
        );
        assert_eq!(
            decide(&b(&[Some("a"), Some("b")])),
            Route::Differs { start: 0 }
        );
        assert_eq!(decide(&b(&[Some("a"), None])), Route::Differs { start: 0 });
        assert_eq!(
            decide(&b(&[None, Some("b")])),
            Route::NewerOnly {
                start: 1,
                identical: true
            }
        );
        assert_eq!(
            decide(&b(&[None, Some("b"), Some("c")])),
            Route::NewerOnly {
                start: 1,
                identical: false
            }
        );
        assert_eq!(decide(&b(&[None, None])), Route::NotFound);
        assert_eq!(decide(&b(&[Some("a")])), Route::Identical { start: 0 });
    }
}
