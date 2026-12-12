//! `upstream check`: is anything due? (PLAN §3, §5.4, §5.7)
//!
//! For every line in `lines.toml`: stable NuGet releases newer than the line's pin, and an
//! end of support within 60 days. Also the first stable release of a line newer than all
//! listed lines. Exit status: 0 = nothing due, 3 = something due, anything else = failure.

use std::fmt::Write as _;
use std::io::Write as _;

use anyhow::{Result, bail};
use serde::Serialize;

use super::config::{LinesToml, UpstreamToml};
use super::lines::{self, LinePin};
use super::version::{Date, Version};
use super::{Ctx, http};

/// Warn this many days before a line's end of support.
pub const END_OF_SUPPORT_WARNING_DAYS: i64 = 60;
/// The exit status when something is due.
pub const EXIT_DUE: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Format {
    Text,
    Markdown,
    Json,
}

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Output format.
    #[arg(long, value_enum, default_value_t = Format::Text)]
    pub format: Format,
    /// Pretend today is this date (YYYY-MM-DD), for end-of-support checks.
    #[arg(long, hide = true)]
    pub today: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Report {
    pub due: bool,
    pub today: String,
    pub latest_stable: Option<String>,
    pub lines: Vec<LineReport>,
    pub new_lines: Vec<NewLine>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct LineReport {
    pub line: String,
    pub branch: String,
    pub kind: String,
    pub status: String,
    pub pin: Option<String>,
    pub pin_source: String,
    /// Stable releases newer than the pin, oldest first.
    pub newer: Vec<String>,
    pub end_of_support: Option<String>,
    pub days_to_end_of_support: Option<i64>,
    pub end_of_support_due: bool,
    pub due: bool,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct NewLine {
    pub line: String,
    pub first_release: String,
    pub releases: Vec<String>,
}

/// Builds the report. Pure: `nuget` is the raw NuGet version list.
pub fn build_report(pins: &[LinePin], nuget: &[String], today: Date) -> Report {
    let mut stable: Vec<Version> = nuget
        .iter()
        .map(|v| Version::parse(v))
        .filter(|v| v.is_stable() && v.parts.len() >= 3)
        .collect();
    stable.sort();
    stable.dedup();
    let mut warnings = Vec::new();
    let mut lines = Vec::new();
    for pin in pins {
        let eol = pin.line.status == "eol";
        let newer: Vec<String> = match &pin.version {
            Some(p) => stable
                .iter()
                .filter(|v| v.line() == pin.line.line && v > &p)
                .map(ToString::to_string)
                .collect(),
            None => {
                warnings.push(format!(
                    "line {}: pin unknown ({})",
                    pin.line.line, pin.source
                ));
                Vec::new()
            }
        };
        let eos = Date::parse(&pin.line.end_of_support);
        if eos.is_none() && !pin.line.end_of_support.trim().is_empty() {
            warnings.push(format!(
                "line {}: cannot parse end_of_support `{}`",
                pin.line.line, pin.line.end_of_support
            ));
        }
        let days = eos.map(|d| d.days() - today.days());
        let end_of_support_due = !eol && days.is_some_and(|d| d <= END_OF_SUPPORT_WARNING_DAYS);
        lines.push(LineReport {
            line: pin.line.line.clone(),
            branch: pin.line.branch.clone(),
            kind: pin.line.kind.clone(),
            status: pin.line.status.clone(),
            pin: pin.version.as_ref().map(ToString::to_string),
            pin_source: pin.source.to_string(),
            due: !eol && (!newer.is_empty() || end_of_support_due),
            newer,
            end_of_support: eos.map(|d| d.to_string()),
            days_to_end_of_support: days,
            end_of_support_due,
        });
    }
    let newest_listed = pins.iter().map(|p| p.line.version()).max();
    let mut new_lines: Vec<NewLine> = Vec::new();
    for v in &stable {
        let line = v.line();
        if newest_listed
            .as_ref()
            .is_some_and(|n| Version::parse(&line) <= *n)
        {
            continue;
        }
        match new_lines.iter_mut().find(|n| n.line == line) {
            Some(n) => n.releases.push(v.to_string()),
            None => new_lines.push(NewLine {
                line,
                first_release: v.to_string(),
                releases: vec![v.to_string()],
            }),
        }
    }
    Report {
        due: lines.iter().any(|l| l.due) || !new_lines.is_empty(),
        today: today.to_string(),
        latest_stable: stable.last().map(ToString::to_string),
        lines,
        new_lines,
        warnings,
    }
}

fn eos_phrase(l: &LineReport) -> Option<String> {
    let (date, days) = (l.end_of_support.as_ref()?, l.days_to_end_of_support?);
    Some(match days {
        d if d < 0 => format!("end of support {date} ({} days ago)", -d),
        0 => format!("end of support {date} (today)"),
        d => format!("end of support {date} (in {d} days)"),
    })
}

pub fn render_text(r: &Report) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "RavenDB.Client on NuGet: latest stable {} (checked {})",
        r.latest_stable.as_deref().unwrap_or("?"),
        r.today
    );
    for l in &r.lines {
        let pin = l.pin.as_deref().unwrap_or("unknown");
        let state = if l.newer.is_empty() {
            "up to date".to_owned()
        } else {
            format!("NEW RELEASES {}", l.newer.join(", "))
        };
        let _ = write!(
            out,
            "line {} ({} {}, {}): pin {pin} from {}: {state}",
            l.line, l.kind, l.status, l.branch, l.pin_source
        );
        if let Some(e) = eos_phrase(l) {
            let _ = write!(
                out,
                "; {e}{}",
                if l.end_of_support_due {
                    " — END OF SUPPORT DUE"
                } else {
                    ""
                }
            );
        }
        out.push('\n');
    }
    for n in &r.new_lines {
        let _ = writeln!(
            out,
            "NEW LINE {}: first stable release {} (releases: {})",
            n.line,
            n.first_release,
            n.releases.join(", ")
        );
    }
    for w in &r.warnings {
        let _ = writeln!(out, "warning: {w}");
    }
    out.push_str(if r.due {
        "something is due\n"
    } else {
        "nothing due\n"
    });
    out
}

pub fn render_markdown(r: &Report) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "## Upstream check, {}\n", r.today);
    let _ = writeln!(
        out,
        "Latest stable `RavenDB.Client` on NuGet: **{}**.\n",
        r.latest_stable.as_deref().unwrap_or("?")
    );
    out.push_str("| Line | Branch | Status | Pin | New releases | End of support |\n|---|---|---|---|---|---|\n");
    for l in &r.lines {
        let newer = if l.newer.is_empty() {
            "none".to_owned()
        } else {
            format!("**{}**", l.newer.join(", "))
        };
        let eos = eos_phrase(l)
            .map(|e| {
                if l.end_of_support_due {
                    format!("**{e}**")
                } else {
                    e
                }
            })
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "| {} | `{}` | {} {} | {} | {newer} | {eos} |",
            l.line,
            l.branch,
            l.kind,
            l.status,
            l.pin.as_deref().unwrap_or("unknown")
        );
    }
    out.push('\n');
    for n in &r.new_lines {
        let _ = writeln!(
            out,
            "- **New line {}**: first stable release {} (cut `v{}` from the newest branch, PLAN §3).",
            n.line, n.first_release, n.line
        );
    }
    for w in &r.warnings {
        let _ = writeln!(out, "- Warning: {w}");
    }
    let _ = writeln!(
        out,
        "\n{}",
        if r.due {
            "**Something is due.**"
        } else {
            "Nothing due."
        }
    );
    out
}

pub fn run(ctx: &Ctx, args: Args) -> Result<()> {
    let upstream = UpstreamToml::load(&ctx.upstream_toml())?;
    let lines_toml = LinesToml::load(&ctx.lines_toml())?;
    let today = match &args.today {
        Some(d) => Date::parse(d).ok_or_else(|| anyhow::anyhow!("bad --today `{d}`"))?,
        None => Date::today(),
    };
    let pins = lines::resolve(ctx, &upstream, &lines_toml)?;
    let nuget = http::nuget_versions()?;
    let report = build_report(&pins, &nuget, today);
    let text = match args.format {
        Format::Text => render_text(&report),
        Format::Markdown => render_markdown(&report),
        Format::Json => serde_json::to_string_pretty(&report)? + "\n",
    };
    print!("{text}");
    std::io::stdout().flush()?;
    if report.lines.iter().any(|l| l.pin.is_none()) {
        bail!("could not resolve every line's pin");
    }
    if report.due {
        std::process::exit(EXIT_DUE);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::config::Line;
    use crate::upstream::lines::PinSource;

    fn pin(line: &str, version: &str, eos: &str, status: &str) -> LinePin {
        LinePin {
            line: Line {
                line: line.into(),
                branch: format!("v{line}"),
                kind: "LTS".into(),
                status: status.into(),
                end_of_support: eos.into(),
            },
            version: Some(Version::parse(version)),
            commit: None,
            source: PinSource::WorkingTree,
        }
    }

    fn nuget(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn nothing_due() {
        let today = Date::parse("2026-12-11").unwrap();
        let pins = [
            pin("6.2", "6.2.24", "2027-06-30", "supported"),
            pin("7.2", "7.2.11", "", "supported"),
        ];
        let r = build_report(
            &pins,
            &nuget(&["6.2.23", "6.2.24", "7.2.11", "7.2.12-rc-72080", "7.1.12"]),
            today,
        );
        assert!(!r.due, "{r:?}");
        assert_eq!(r.latest_stable.as_deref(), Some("7.2.11"));
        assert_eq!(r.lines[0].days_to_end_of_support, Some(201));
        assert!(render_text(&r).ends_with("nothing due\n"));
    }

    #[test]
    fn new_release_new_line_and_end_of_support() {
        let today = Date::parse("2027-05-15").unwrap();
        let pins = [
            pin("6.2", "6.2.24", "2027-06-30", "supported"),
            pin("7.2", "7.2.11", "", "supported"),
        ];
        let r = build_report(
            &pins,
            &nuget(&[
                "6.2.24",
                "6.2.26",
                "6.2.25",
                "7.2.11",
                "8.0.0-rc-1",
                "8.0.1",
                "8.0.0",
            ]),
            today,
        );
        assert!(r.due);
        assert_eq!(r.lines[0].newer, ["6.2.25", "6.2.26"]);
        assert!(r.lines[0].end_of_support_due);
        assert!(!r.lines[1].due);
        assert_eq!(
            r.new_lines,
            [NewLine {
                line: "8.0".into(),
                first_release: "8.0.0".into(),
                releases: vec!["8.0.0".into(), "8.0.1".into()]
            }]
        );
        let md = render_markdown(&r);
        assert!(md.contains("**6.2.25, 6.2.26**") && md.contains("New line 8.0"));
    }

    #[test]
    fn eol_lines_are_never_due() {
        let today = Date::parse("2027-08-01").unwrap();
        let r = build_report(
            &[pin("6.2", "6.2.24", "2027-06-30", "eol")],
            &nuget(&["6.2.30"]),
            today,
        );
        assert!(!r.due);
    }
}
