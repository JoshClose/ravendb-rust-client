//! Version strings (`6.2.24`, `v7.2.7`, `7.2.11-rc-72072`, `7.2.7.post1`) and civil dates.

use std::cmp::Ordering;
use std::fmt;

/// A dotted numeric version with an optional suffix. Ordering is numeric on the components;
/// a pre-release (`-…`) sorts before the same release, anything else after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub parts: Vec<u64>,
    pub suffix: String,
}

impl Version {
    pub fn parse(s: &str) -> Self {
        let s = s.trim().trim_start_matches(['v', 'V']);
        let mut parts = Vec::new();
        let mut rest = s;
        loop {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 {
                break;
            }
            parts.push(rest[..digits].parse().unwrap_or(u64::MAX));
            rest = &rest[digits..];
            match rest.strip_prefix('.') {
                Some(r) if r.starts_with(|c: char| c.is_ascii_digit()) => rest = r,
                _ => break,
            }
        }
        Self {
            parts,
            suffix: rest.to_owned(),
        }
    }

    /// A stable release: numbers only (NuGet pre-releases look like `7.2.11-rc-72072`).
    pub fn is_stable(&self) -> bool {
        !self.parts.is_empty() && self.suffix.is_empty()
    }

    /// `MAJOR.MINOR`, the RavenDB line.
    pub fn line(&self) -> String {
        let major = self.parts.first().copied().unwrap_or(0);
        let minor = self.parts.get(1).copied().unwrap_or(0);
        format!("{major}.{minor}")
    }

    fn part(&self, i: usize) -> u64 {
        self.parts.get(i).copied().unwrap_or(0)
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let n = self.parts.len().max(other.parts.len());
        for i in 0..n {
            match self.part(i).cmp(&other.part(i)) {
                Ordering::Equal => {}
                o => return o,
            }
        }
        let rank = |v: &Self| match v.suffix.as_str() {
            "" => 1,
            s if s.starts_with('-') => 0,
            _ => 2,
        };
        rank(self)
            .cmp(&rank(other))
            .then_with(|| self.suffix.cmp(&other.suffix))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let nums: Vec<String> = self.parts.iter().map(u64::to_string).collect();
        write!(f, "{}{}", nums.join("."), self.suffix)
    }
}

/// A civil (proleptic Gregorian) date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i64,
    pub month: u32,
    pub day: u32,
}

impl Date {
    /// Today in UTC.
    pub fn today() -> Self {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self::from_days((secs / 86_400) as i64)
    }

    /// Parses `YYYY-MM-DD`.
    pub fn parse(s: &str) -> Option<Self> {
        let mut it = s.trim().splitn(3, '-');
        let year = it.next()?.parse().ok()?;
        let month = it.next()?.parse().ok()?;
        let day = it.next()?.parse().ok()?;
        ((1..=12).contains(&month) && (1..=31).contains(&day)).then_some(Self { year, month, day })
    }

    /// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
    pub fn days(self) -> i64 {
        let y = if self.month <= 2 {
            self.year - 1
        } else {
            self.year
        };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let mp = if m > 2 { m - 3 } else { m + 9 };
        let doy = (153 * mp + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// The inverse of [`Date::days`].
    pub fn from_days(z: i64) -> Self {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = yoe + era * 400 + i64::from(month <= 2);
        Self { year, month, day }
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s)
    }

    #[test]
    fn parse_and_order() {
        assert_eq!(v("6.2.24").parts, [6, 2, 24]);
        assert_eq!(v("v7.2.7").parts, [7, 2, 7]);
        assert!(v("7.2.11-rc-72072").suffix.starts_with("-rc"));
        assert!(!v("7.2.11-rc-72072").is_stable());
        assert!(v("6.2.24").is_stable());
        assert!(v("6.2.9") < v("6.2.24"));
        assert!(v("6.2.24") < v("7.2.0"));
        assert!(v("7.2.11-rc-72072") < v("7.2.11"));
        assert!(v("7.2.7") < v("7.2.7.post1"));
        assert_eq!(v("7.2.7.post1").parts, [7, 2, 7]);
        assert_eq!(v("6.2"), v("6.2"));
        assert!(v("6.2") < v("7.2"));
        assert_eq!(v("6.2.24").line(), "6.2");
        assert_eq!(v("6.2.24").to_string(), "6.2.24");
    }

    #[test]
    fn dates() {
        let d = Date::parse("2027-06-30").unwrap();
        assert_eq!(d.to_string(), "2027-06-30");
        assert_eq!(Date::from_days(d.days()), d);
        assert_eq!(Date::parse("1970-01-01").unwrap().days(), 0);
        assert_eq!(
            Date::parse("2027-06-30").unwrap().days() - Date::parse("2026-12-11").unwrap().days(),
            201
        );
        assert_eq!(
            Date::parse("2024-03-01").unwrap().days() - Date::parse("2024-02-28").unwrap().days(),
            2
        );
        assert!(Date::parse("").is_none());
        assert!(Date::parse("2026-13-01").is_none());
    }
}
