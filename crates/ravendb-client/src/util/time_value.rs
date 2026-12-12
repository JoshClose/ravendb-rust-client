//! Port of `src/Sparrow/TimeValue.cs` (`TimeValue` and `TimeValueUnit`): the durations of
//! time-series policies, which can be counted in seconds or in calendar months.
//!
//! The server-side helpers (`TimesInInterval`, the conversions to `DateTime`, the
//! `DateTimeExtension` methods) aren't ported.

use crate::exceptions::{Error, Result};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::time::Duration;

const SECONDS_PER_DAY: i32 = 86_400;
/// Lower bound of the seconds in a month.
const SECONDS_IN_28_DAYS: i64 = 28 * SECONDS_PER_DAY as i64;
/// Upper bound of the seconds in a month.
const SECONDS_IN_31_DAYS: i64 = 31 * SECONDS_PER_DAY as i64;
/// Lower bound of the seconds in a year.
const SECONDS_IN_365_DAYS: i64 = 365 * SECONDS_PER_DAY as i64;
/// Upper bound of the seconds in a year.
const SECONDS_IN_366_DAYS: i64 = 366 * SECONDS_PER_DAY as i64;

/// Port of `TimeValueUnit`: what a [`TimeValue`] counts.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum TimeValueUnit {
    /// `None`: the unit of [`TimeValue::ZERO`], [`TimeValue::MAX_VALUE`] and
    /// [`TimeValue::MIN_VALUE`].
    #[default]
    None,
    /// `Second`: seconds, minutes, hours and days.
    Second,
    /// `Month`: calendar months and years.
    Month,
    /// A unit this client version doesn't know.
    Unknown(String),
}

impl TimeValueUnit {
    /// The wire name.
    pub fn as_str(&self) -> &str {
        match self {
            TimeValueUnit::None => "None",
            TimeValueUnit::Second => "Second",
            TimeValueUnit::Month => "Month",
            TimeValueUnit::Unknown(value) => value,
        }
    }

    /// The `(Unit as int)` C# mixes into the hash code.
    fn ordinal(&self) -> i32 {
        match self {
            TimeValueUnit::None => 0,
            TimeValueUnit::Second => 1,
            TimeValueUnit::Month => 2,
            TimeValueUnit::Unknown(_) => -1,
        }
    }
}

impl From<String> for TimeValueUnit {
    fn from(value: String) -> Self {
        match value.as_str() {
            "None" => TimeValueUnit::None,
            "Second" => TimeValueUnit::Second,
            "Month" => TimeValueUnit::Month,
            _ => TimeValueUnit::Unknown(value),
        }
    }
}

impl From<TimeValueUnit> for String {
    fn from(value: TimeValueUnit) -> Self {
        value.as_str().to_owned()
    }
}

impl fmt::Display for TimeValueUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Port of `TimeValue`: a duration in seconds or in calendar months, the unit of time-series
/// rollup and retention policies.
///
/// Minutes, hours and days are stored as seconds, years as months. Seconds and months can
/// only be compared when the answer doesn't depend on the length of a month: one month is
/// between 28 and 31 days, one year between 365 and 366 days. That is why ordering is
/// fallible ([`try_compare`](Self::try_compare)); `PartialOrd` answers `None` and `==` answers
/// `false` for values that can't be compared.
///
/// It is written as C# writes it: `{"Value":7200,"Unit":"Second"}`.
///
/// ```
/// use ravendb_client::util::{TimeValue, TimeValueUnit};
///
/// let two_hours = TimeValue::from_hours(2);
/// assert_eq!(two_hours.value(), 7200);
/// assert_eq!(two_hours.unit(), &TimeValueUnit::Second);
/// assert_eq!(two_hours.to_string(), "2 hours");
/// assert_eq!(serde_json::to_string(&two_hours)?, r#"{"Value":7200,"Unit":"Second"}"#);
///
/// assert!(TimeValue::from_days(27) < TimeValue::from_months(1));
/// assert!(TimeValue::from_days(30).try_compare(&TimeValue::from_months(1)).is_err());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct TimeValue {
    #[serde(default)]
    value: i32,
    #[serde(default)]
    unit: TimeValueUnit,
}

impl TimeValue {
    /// Port of `Zero`.
    pub const ZERO: TimeValue = TimeValue {
        value: 0,
        unit: TimeValueUnit::None,
    };

    /// Port of `MaxValue`: forever, as a retention time.
    pub const MAX_VALUE: TimeValue = TimeValue {
        value: i32::MAX,
        unit: TimeValueUnit::None,
    };

    /// Port of `MinValue`.
    pub const MIN_VALUE: TimeValue = TimeValue {
        value: i32::MIN,
        unit: TimeValueUnit::None,
    };

    const fn new(value: i32, unit: TimeValueUnit) -> Self {
        Self { value, unit }
    }

    /// Port of `FromSeconds`.
    pub const fn from_seconds(seconds: i32) -> Self {
        Self::new(seconds, TimeValueUnit::Second)
    }

    /// Port of `FromMinutes`. Like C# (unchecked arithmetic), a count too large for `i32`
    /// seconds wraps around.
    pub const fn from_minutes(minutes: i32) -> Self {
        Self::new(minutes.wrapping_mul(60), TimeValueUnit::Second)
    }

    /// Port of `FromHours`. Like C#, a count too large for `i32` seconds wraps around.
    pub const fn from_hours(hours: i32) -> Self {
        Self::new(hours.wrapping_mul(3_600), TimeValueUnit::Second)
    }

    /// Port of `FromDays`. Like C#, a count too large for `i32` seconds wraps around.
    pub const fn from_days(days: i32) -> Self {
        Self::new(days.wrapping_mul(SECONDS_PER_DAY), TimeValueUnit::Second)
    }

    /// Port of `FromMonths`.
    pub const fn from_months(months: i32) -> Self {
        Self::new(months, TimeValueUnit::Month)
    }

    /// Port of `FromYears`. Like C#, a count too large for `i32` months wraps around.
    pub const fn from_years(years: i32) -> Self {
        Self::new(years.wrapping_mul(12), TimeValueUnit::Month)
    }

    /// Port of `Value`: the count of [`unit`](Self::unit)s.
    pub fn value(&self) -> i32 {
        self.value
    }

    /// Port of `Unit`.
    pub fn unit(&self) -> &TimeValueUnit {
        &self.unit
    }

    fn is_max(&self) -> bool {
        self.unit == TimeValueUnit::None && self.value == i32::MAX
    }

    fn is_min(&self) -> bool {
        self.unit == TimeValueUnit::None && self.value == i32::MIN
    }

    /// Port of `IsSpecialCompare`: [`MAX_VALUE`](Self::MAX_VALUE) and
    /// [`MIN_VALUE`](Self::MIN_VALUE) are beyond every other value.
    fn special_compare(&self, other: &TimeValue) -> Option<Ordering> {
        if self.is_max() {
            return Some(if other.is_max() {
                Ordering::Equal
            } else {
                Ordering::Greater
            });
        }
        if other.is_max() {
            return Some(Ordering::Less);
        }
        if self.is_min() {
            return Some(if other.is_min() {
                Ordering::Equal
            } else {
                Ordering::Less
            });
        }
        if other.is_min() {
            return Some(Ordering::Greater);
        }
        None
    }

    /// Port of `GetBoundsInSeconds`: `(lower, upper)`. Computed in `i64`, where C# overflows
    /// `int` for more than 67 years.
    fn bounds_in_seconds(&self) -> Result<(i64, i64)> {
        match self.unit {
            TimeValueUnit::Second => Ok((i64::from(self.value), i64::from(self.value))),
            TimeValueUnit::Month => {
                let years = i64::from(self.value / 12);
                let months = i64::from(self.value % 12);
                Ok((
                    years * SECONDS_IN_365_DAYS + months * SECONDS_IN_28_DAYS,
                    years * SECONDS_IN_366_DAYS + months * SECONDS_IN_31_DAYS,
                ))
            }
            _ => Err(Error::invalid_argument(format!(
                "Not supported time value unit '{}'",
                self.unit
            ))),
        }
    }

    /// Port of `Compare`. Fails when seconds and months can't be compared because the answer
    /// depends on the length of a month (C# throws `InvalidOperationException`), or for an
    /// unknown unit.
    ///
    /// Zero (in any unit) compares by value, [`MAX_VALUE`](Self::MAX_VALUE) and
    /// [`MIN_VALUE`](Self::MIN_VALUE) are beyond everything else, and values of the same unit
    /// compare by value.
    pub fn try_compare(&self, other: &TimeValue) -> Result<Ordering> {
        if self.value == 0 || other.value == 0 {
            // C# subtracts, which overflows for MinValue; comparing doesn't.
            return Ok(self.value.cmp(&other.value));
        }
        if let Some(ordering) = self.special_compare(other) {
            return Ok(ordering);
        }
        if self.unit == other.unit {
            return Ok(self.value.cmp(&other.value));
        }
        let (my_lower, my_upper) = self.bounds_in_seconds()?;
        let (other_lower, other_upper) = other.bounds_in_seconds()?;
        if other_upper < my_lower {
            return Ok(Ordering::Greater);
        }
        if other_lower > my_upper {
            return Ok(Ordering::Less);
        }
        Err(Error::invalid_operation(format!(
            "Unable to compare {self} with {other}, since a month might have different number of days."
        )))
    }

    /// Port of `IsMultiple`: whether `multiple` is a whole multiple of this value. Any value
    /// that divides a day divides a month. A zero value has no multiples (C# divides by zero).
    pub fn is_multiple(&self, multiple: &TimeValue) -> bool {
        if self.unit == multiple.unit {
            return multiple
                .value
                .checked_rem(self.value)
                .is_some_and(|r| r == 0);
        }
        if multiple.unit == TimeValueUnit::Month {
            return SECONDS_PER_DAY
                .checked_rem(self.value)
                .is_some_and(|r| r == 0);
        }
        false
    }

    fn assert_same_units(a: &TimeValue, b: &TimeValue) -> Result<()> {
        if a.unit != b.unit {
            return Err(Error::invalid_operation(format!(
                "Unit isn't the same {} != {}",
                a.unit, b.unit
            )));
        }
        Ok(())
    }

    /// Port of `operator +`. Zero is neutral; otherwise both values must have the same unit
    /// and the sum must fit an `i32`.
    pub fn checked_add(&self, other: &TimeValue) -> Result<TimeValue> {
        if self.value == 0 {
            return Ok(other.clone());
        }
        if other.value == 0 {
            return Ok(self.clone());
        }
        Self::assert_same_units(self, other)?;
        let value = self.value.checked_add(other.value).ok_or_else(overflow)?;
        Ok(Self::new(value, self.unit.clone()))
    }

    /// Port of `operator -` (binary). Subtracting from zero negates; otherwise both values
    /// must have the same unit and the difference must fit an `i32`.
    pub fn checked_sub(&self, other: &TimeValue) -> Result<TimeValue> {
        if self.value == 0 {
            return Ok(-other.clone());
        }
        if other.value == 0 {
            return Ok(self.clone());
        }
        Self::assert_same_units(self, other)?;
        let value = self.value.checked_sub(other.value).ok_or_else(overflow)?;
        Ok(Self::new(value, self.unit.clone()))
    }

    /// Port of `operator *(TimeValue, double)`: scales the value, truncating toward zero.
    /// Fails when the result doesn't fit an `i32`.
    pub fn checked_mul(&self, factor: f64) -> Result<TimeValue> {
        let value = (f64::from(self.value) * factor).trunc();
        if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&value) {
            return Err(overflow());
        }
        Ok(Self::new(value as i32, self.unit.clone()))
    }
}

fn overflow() -> Error {
    Error::invalid_operation("Arithmetic operation resulted in an overflow.")
}

/// Port of `operator -` (unary). Like C#, negating [`TimeValue::MIN_VALUE`] wraps around.
impl std::ops::Neg for TimeValue {
    type Output = TimeValue;

    fn neg(self) -> TimeValue {
        TimeValue::new(self.value.wrapping_neg(), self.unit)
    }
}

/// Port of `Equals`/`operator ==`: `try_compare` answers `Equal`. Values that can't be
/// compared aren't equal.
impl PartialEq for TimeValue {
    fn eq(&self, other: &Self) -> bool {
        matches!(self.try_compare(other), Ok(Ordering::Equal))
    }
}

impl Eq for TimeValue {}

/// Port of `GetHashCode`: equal values (every zero, for one) hash alike.
impl Hash for TimeValue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.value.hash(state);
        if self.value != 0 && self.value != i32::MIN && self.value != i32::MAX {
            self.unit.ordinal().hash(state);
            if let TimeValueUnit::Unknown(unit) = &self.unit {
                unit.hash(state);
            }
        }
    }
}

/// Port of the comparison operators: `None` when [`TimeValue::try_compare`] fails.
impl PartialOrd for TimeValue {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        self.try_compare(other).ok()
    }
}

/// Port of the implicit conversion from `TimeSpan`: whole seconds. Fails past `i32::MAX`
/// seconds.
impl TryFrom<Duration> for TimeValue {
    type Error = Error;

    fn try_from(value: Duration) -> Result<Self> {
        let seconds = i32::try_from(value.as_secs()).map_err(|_| overflow())?;
        Ok(TimeValue::from_seconds(seconds))
    }
}

/// Port of the explicit conversion to `TimeSpan`: only values in seconds, and not negative
/// ones (a [`Duration`] can't be negative).
impl TryFrom<&TimeValue> for Duration {
    type Error = Error;

    fn try_from(value: &TimeValue) -> Result<Self> {
        if value.unit != TimeValueUnit::Second {
            return Err(Error::invalid_argument("The value must be in seconds"));
        }
        let seconds = u64::try_from(value.value)
            .map_err(|_| Error::invalid_argument("A negative time value isn't a Duration"))?;
        Ok(Duration::from_secs(seconds))
    }
}

/// Port of `ToString`: `Zero`, `MaxValue`, `MinValue`, or the value in words, such as
/// `1 day 2 hours` or `3 years 1 month`.
impl fmt::Display for TimeValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.value == i32::MAX {
            return f.write_str("MaxValue");
        }
        if self.value == i32::MIN {
            return f.write_str("MinValue");
        }
        if self.value == 0 {
            return f.write_str("Zero");
        }
        let mut parts: Vec<String> = Vec::new();
        let mut append = |value: i32, singular: &str| {
            if value <= 0 {
                return;
            }
            let plural = if value == 1 { "" } else { "s" };
            parts.push(format!("{value} {singular}{plural}"));
        };
        match self.unit {
            TimeValueUnit::Second => {
                // C#'s thresholds are strict: exactly one day is written as 24 hours.
                let mut remaining = self.value;
                if remaining > SECONDS_PER_DAY {
                    let days = self.value / SECONDS_PER_DAY;
                    append(days, "day");
                    remaining -= days * SECONDS_PER_DAY;
                }
                if remaining > 3_600 {
                    let hours = remaining / 3_600;
                    append(hours, "hour");
                    remaining -= hours * 3_600;
                }
                if remaining > 60 {
                    let minutes = remaining / 60;
                    append(minutes, "minute");
                    remaining -= minutes * 60;
                }
                if remaining > 0 {
                    append(remaining, "second");
                }
            }
            TimeValueUnit::Month => {
                if self.value >= 12 {
                    append(self.value / 12, "year");
                }
                if self.value % 12 > 0 {
                    append(self.value % 12, "month");
                }
            }
            _ => return f.write_str("Unknown time unit"),
        }
        f.write_str(&parts.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::hash_map::DefaultHasher;

    fn hash(value: &TimeValue) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    // Ported from TimeSeriesConfiguration.ts (testSerialization, testDeserialization) in the
    // Node.js client and test_time_series_configuration.py in the Python client.
    #[test]
    fn serializes_like_csharp() {
        assert_eq!(
            serde_json::to_string(&TimeValue::from_hours(2)).unwrap(),
            r#"{"Value":7200,"Unit":"Second"}"#
        );
        assert_eq!(
            serde_json::to_string(&TimeValue::MAX_VALUE).unwrap(),
            r#"{"Value":2147483647,"Unit":"None"}"#
        );
        let value: TimeValue = serde_json::from_str(r#"{"Value":7200,"Unit":"Second"}"#).unwrap();
        assert_eq!(value.unit(), &TimeValueUnit::Second);
        assert_eq!(value.value(), 7200);
        let value: TimeValue = serde_json::from_str(r#"{"Value":2,"Unit":"Month"}"#).unwrap();
        assert_eq!(value.unit(), &TimeValueUnit::Month);
        assert_eq!(value.value(), 2);
        let value: TimeValue = serde_json::from_str(r#"{"Value":0,"Unit":"None"}"#).unwrap();
        assert_eq!(value.unit(), &TimeValueUnit::None);
        assert_eq!(value.value(), 0);
        let value: TimeValue = serde_json::from_str(r#"{"Value":3,"Unit":"Week"}"#).unwrap();
        assert_eq!(value.unit(), &TimeValueUnit::Unknown("Week".into()));
        assert_eq!(
            serde_json::to_string(&value).unwrap(),
            r#"{"Value":3,"Unit":"Week"}"#
        );
    }

    #[test]
    fn constructors_store_seconds_or_months() {
        assert_eq!(TimeValue::from_seconds(5).value(), 5);
        assert_eq!(TimeValue::from_minutes(3).value(), 180);
        assert_eq!(TimeValue::from_hours(2).value(), 7_200);
        assert_eq!(TimeValue::from_days(2).value(), 172_800);
        assert_eq!(TimeValue::from_days(2).unit(), &TimeValueUnit::Second);
        assert_eq!(TimeValue::from_months(5).value(), 5);
        assert_eq!(TimeValue::from_years(3).value(), 36);
        assert_eq!(TimeValue::from_years(3).unit(), &TimeValueUnit::Month);
        assert_eq!(TimeValue::ZERO.unit(), &TimeValueUnit::None);
    }

    #[test]
    fn displays_like_csharp() {
        let cases = [
            (TimeValue::ZERO, "Zero"),
            (TimeValue::from_seconds(0), "Zero"),
            (TimeValue::MAX_VALUE, "MaxValue"),
            (TimeValue::MIN_VALUE, "MinValue"),
            (TimeValue::from_seconds(1), "1 second"),
            (TimeValue::from_seconds(60), "60 seconds"),
            (TimeValue::from_minutes(1), "60 seconds"),
            (TimeValue::from_minutes(2), "2 minutes"),
            (TimeValue::from_hours(1), "60 minutes"),
            (TimeValue::from_hours(2), "2 hours"),
            (TimeValue::from_days(1), "24 hours"),
            (TimeValue::from_days(30), "30 days"),
            (
                TimeValue::from_seconds(90_061),
                "1 day 1 hour 1 minute 1 second",
            ),
            (TimeValue::from_seconds(-5), ""),
            (TimeValue::from_months(1), "1 month"),
            (TimeValue::from_years(1), "1 year"),
            (TimeValue::from_months(14), "1 year 2 months"),
            (TimeValue::from_years(5), "5 years"),
            (TimeValue::new(5, TimeValueUnit::None), "Unknown time unit"),
        ];
        for (value, expected) in cases {
            assert_eq!(value.to_string(), expected, "{value:?}");
        }
    }

    #[test]
    fn compares_seconds_and_months_when_the_month_length_does_not_matter() {
        use Ordering::*;
        let cases = [
            (TimeValue::from_days(27), TimeValue::from_months(1), Less),
            (TimeValue::from_days(32), TimeValue::from_months(1), Greater),
            (TimeValue::from_days(364), TimeValue::from_years(1), Less),
            (TimeValue::from_days(367), TimeValue::from_years(1), Greater),
            (TimeValue::from_months(1), TimeValue::from_days(27), Greater),
            (TimeValue::from_hours(1), TimeValue::from_minutes(60), Equal),
            (
                TimeValue::from_hours(1),
                TimeValue::from_minutes(59),
                Greater,
            ),
            (TimeValue::from_years(1), TimeValue::from_months(12), Equal),
            (TimeValue::ZERO, TimeValue::from_seconds(1), Less),
            (TimeValue::from_months(0), TimeValue::from_seconds(0), Equal),
            (TimeValue::ZERO, TimeValue::MIN_VALUE, Greater),
            (TimeValue::MAX_VALUE, TimeValue::from_years(1000), Greater),
            (TimeValue::MAX_VALUE, TimeValue::MAX_VALUE, Equal),
            (
                TimeValue::from_seconds(i32::MAX),
                TimeValue::MAX_VALUE,
                Less,
            ),
            (TimeValue::MIN_VALUE, TimeValue::from_seconds(-5), Less),
            (TimeValue::from_seconds(-5), TimeValue::MIN_VALUE, Greater),
            // C# overflows int computing these bounds; i64 doesn't.
            (
                TimeValue::from_years(100),
                TimeValue::from_days(36_000),
                Greater,
            ),
        ];
        for (a, b, expected) in cases {
            assert_eq!(a.try_compare(&b).unwrap(), expected, "{a} vs {b}");
        }
        assert!(TimeValue::from_days(27) < TimeValue::from_months(1));
        assert!(TimeValue::from_hours(1) == TimeValue::from_minutes(60));
    }

    // Ported from notValidConfigureShouldThrow in TimeSeriesConfiguration.ts (Node.js
    // client): the server fails with these messages, which come from Compare.
    #[test]
    fn comparing_seconds_with_an_uncertain_month_fails() {
        let error = TimeValue::from_months(1)
            .try_compare(&TimeValue::from_days(30))
            .unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }));
        assert!(error.to_string().contains(
            "Unable to compare 1 month with 30 days, since a month might have different number of days."
        ));
        let error = TimeValue::from_months(12)
            .try_compare(&TimeValue::from_seconds(365 * 24 * 3600))
            .unwrap_err();
        assert!(error.to_string().contains(
            "Unable to compare 1 year with 365 days, since a month might have different number of days."
        ));
        assert!(
            TimeValue::from_months(1)
                .partial_cmp(&TimeValue::from_days(30))
                .is_none()
        );
        assert!(TimeValue::from_months(1) != TimeValue::from_days(30));
        let unknown = TimeValue::new(5, TimeValueUnit::Unknown("Week".into()));
        assert!(matches!(
            unknown.try_compare(&TimeValue::from_seconds(5)),
            Err(Error::InvalidArgument { .. })
        ));
    }

    #[test]
    fn equal_values_hash_alike() {
        assert_eq!(hash(&TimeValue::ZERO), hash(&TimeValue::from_months(0)));
        assert_eq!(
            hash(&TimeValue::from_hours(1)),
            hash(&TimeValue::from_minutes(60))
        );
        assert_ne!(
            hash(&TimeValue::from_seconds(1)),
            hash(&TimeValue::from_months(1))
        );
    }

    #[test]
    fn is_multiple_like_csharp() {
        assert!(TimeValue::from_minutes(1).is_multiple(&TimeValue::from_hours(1)));
        assert!(!TimeValue::from_days(27).is_multiple(&TimeValue::from_days(364)));
        assert!(TimeValue::from_months(1).is_multiple(&TimeValue::from_years(1)));
        assert!(TimeValue::from_hours(1).is_multiple(&TimeValue::from_months(1)));
        assert!(!TimeValue::from_seconds(7).is_multiple(&TimeValue::from_months(1)));
        assert!(!TimeValue::from_months(1).is_multiple(&TimeValue::from_days(30)));
        assert!(!TimeValue::ZERO.is_multiple(&TimeValue::from_seconds(0)));
    }

    #[test]
    fn arithmetic_like_csharp() {
        let sum = TimeValue::from_hours(1)
            .checked_add(&TimeValue::from_minutes(30))
            .unwrap();
        assert_eq!(sum.value(), 5_400);
        assert_eq!(
            TimeValue::ZERO
                .checked_add(&TimeValue::from_months(2))
                .unwrap()
                .unit(),
            &TimeValueUnit::Month
        );
        let difference = TimeValue::ZERO
            .checked_sub(&TimeValue::from_seconds(5))
            .unwrap();
        assert_eq!(difference.value(), -5);
        assert!(matches!(
            TimeValue::from_months(1).checked_add(&TimeValue::from_days(1)),
            Err(Error::InvalidOperation { .. })
        ));
        assert!(
            TimeValue::from_seconds(i32::MAX)
                .checked_add(&TimeValue::from_seconds(1))
                .is_err()
        );
        assert_eq!(
            TimeValue::from_hours(1).checked_mul(1.5).unwrap().value(),
            5_400
        );
        assert!(TimeValue::from_seconds(i32::MAX).checked_mul(2.0).is_err());
        assert_eq!((-TimeValue::from_months(2)).value(), -2);
        assert_eq!(
            TimeValue::try_from(Duration::from_secs(90)).unwrap(),
            TimeValue::from_seconds(90)
        );
        assert!(TimeValue::try_from(Duration::from_secs(u64::MAX)).is_err());
        assert_eq!(
            Duration::try_from(&TimeValue::from_minutes(2)).unwrap(),
            Duration::from_secs(120)
        );
        assert!(Duration::try_from(&TimeValue::from_months(2)).is_err());
    }
}
