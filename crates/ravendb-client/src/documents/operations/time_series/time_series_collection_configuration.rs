//! Port of `Raven.Client/Documents/Operations/TimeSeries/TimeSeriesCollectionConfiguration.cs`:
//! `TimeSeriesCollectionConfiguration`, `TimeSeriesPolicy` and `RawTimeSeriesPolicy`.
//!
//! The lookups the server uses while rolling up (`GetPolicyByName`, `GetNextPolicy`,
//! `MaxRetention`, …) aren't ported; the validation is.

use crate::exceptions::{Error, Result};
use crate::util::TimeValue;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::ops::Deref;

/// The separator between a time series and its policy in a rollup's name (C#'s
/// `TimeSeriesConfiguration.TimeSeriesRollupSeparator`).
pub(crate) const TIME_SERIES_ROLLUP_SEPARATOR: char = '@';

/// C#'s `OrdinalIgnoreCase` comparison, closely enough for names.
pub(crate) fn eq_ignore_case(a: &str, b: &str) -> bool {
    a == b || a.to_uppercase() == b.to_uppercase()
}

/// `value > TimeValue.Zero`, which never fails: comparing with zero compares values.
fn is_positive(value: &TimeValue) -> bool {
    matches!(value.try_compare(&TimeValue::ZERO), Ok(Ordering::Greater))
}

/// Port of `TimeSeriesPolicy`: a rollup and retention policy. The server aggregates the
/// entries of each time series of the collection into a new time series named
/// `{name}@{policy}`, one entry per [`aggregation_time`](Self::aggregation_time), and deletes
/// entries older than [`retention_time`](Self::retention_time).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesPolicy {
    #[serde(default)]
    name: String,
    #[serde(default)]
    retention_time: TimeValue,
    #[serde(default)]
    aggregation_time: TimeValue,
}

impl TimeSeriesPolicy {
    /// Port of `TimeSeriesPolicy(name, aggregationTime, retentionTime)`: a policy named `name`
    /// that aggregates by `aggregation_time` and keeps the rollup for `retention_time`
    /// ([`TimeValue::MAX_VALUE`] keeps it forever, like C#'s two-argument constructor).
    ///
    /// Fails if the name is empty or either time isn't greater than zero.
    pub fn new(
        name: impl Into<String>,
        aggregation_time: TimeValue,
        retention_time: TimeValue,
    ) -> Result<Self> {
        let name = name.into();
        if name.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'name')",
            ));
        }
        if !is_positive(&aggregation_time) {
            return Err(Error::invalid_argument(
                "Must be greater than zero (Parameter 'aggregationTime')",
            ));
        }
        if !is_positive(&retention_time) {
            return Err(Error::invalid_argument(
                "Must be greater than zero (Parameter 'retentionTime')",
            ));
        }
        Ok(Self {
            name,
            retention_time,
            aggregation_time,
        })
    }

    /// Port of `Name`: unique within the collection.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Port of `RetentionTime`: how long the entries are kept.
    pub fn retention_time(&self) -> &TimeValue {
        &self.retention_time
    }

    /// Port of `AggregationTime`: the time span each rollup entry covers.
    pub fn aggregation_time(&self) -> &TimeValue {
        &self.aggregation_time
    }

    /// Port of `GetTimeSeriesName`: the name of the time series this policy makes from
    /// `raw_name`, `{raw_name}@{policy}` (the raw policy keeps `raw_name`).
    pub fn time_series_name(&self, raw_name: &str) -> String {
        if self.name == RawTimeSeriesPolicy::POLICY_STRING {
            return raw_name.to_owned();
        }
        format!("{raw_name}{TIME_SERIES_ROLLUP_SEPARATOR}{}", self.name)
    }
}

/// Port of `Equals`: equal times and names equal ignoring case.
impl PartialEq for TimeSeriesPolicy {
    fn eq(&self, other: &Self) -> bool {
        self.retention_time == other.retention_time
            && self.aggregation_time == other.aggregation_time
            && eq_ignore_case(&self.name, &other.name)
    }
}

/// Port of `RawTimeSeriesPolicy`: the retention of the time series themselves (the raw data
/// the policies aggregate). Its name is always `rawpolicy` and it doesn't aggregate.
///
/// It dereferences to its [`TimeSeriesPolicy`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RawTimeSeriesPolicy(TimeSeriesPolicy);

impl RawTimeSeriesPolicy {
    /// Port of `PolicyString`: the raw policy's name.
    pub const POLICY_STRING: &'static str = "rawpolicy";

    /// Port of `RawTimeSeriesPolicy(retentionTime)`: keeps the raw entries for
    /// `retention_time`. Fails unless it is greater than zero.
    pub fn new(retention_time: TimeValue) -> Result<Self> {
        if !is_positive(&retention_time) {
            return Err(Error::invalid_argument(
                "Must be greater than zero (Parameter 'retentionTime')",
            ));
        }
        Ok(Self(TimeSeriesPolicy {
            name: Self::POLICY_STRING.to_owned(),
            retention_time,
            aggregation_time: TimeValue::ZERO,
        }))
    }

    /// Port of `IsRaw`: whether `policy` is the raw policy.
    pub fn is_raw(policy: &TimeSeriesPolicy) -> bool {
        policy.name == Self::POLICY_STRING
    }
}

/// Port of `RawTimeSeriesPolicy()` and `Default`: keeps the raw entries forever.
impl Default for RawTimeSeriesPolicy {
    fn default() -> Self {
        Self(TimeSeriesPolicy {
            name: Self::POLICY_STRING.to_owned(),
            retention_time: TimeValue::MAX_VALUE,
            aggregation_time: TimeValue::ZERO,
        })
    }
}

impl Deref for RawTimeSeriesPolicy {
    type Target = TimeSeriesPolicy;

    fn deref(&self) -> &TimeSeriesPolicy {
        &self.0
    }
}

impl From<RawTimeSeriesPolicy> for TimeSeriesPolicy {
    fn from(policy: RawTimeSeriesPolicy) -> Self {
        policy.0
    }
}

/// Port of `TimeSeriesCollectionConfiguration`: the rollup and retention policies of one
/// collection.
///
/// It is written as C#'s `ToJson` writes it: `RawPolicy` (`null` when unset), `Disabled`, and
/// `Policies` only when set.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesCollectionConfiguration {
    /// Port of `RawPolicy`: the retention of the raw time series; `None` keeps them forever.
    #[serde(default)]
    pub raw_policy: Option<RawTimeSeriesPolicy>,
    /// Port of `Disabled`: turns the policies of the collection off.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `Policies`: each policy aggregates the time series the previous one made
    /// (the first one aggregates the raw data).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policies: Option<Vec<TimeSeriesPolicy>>,
}

impl TimeSeriesCollectionConfiguration {
    /// An enabled configuration without policies.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the policies.
    pub fn with_policies(mut self, policies: impl IntoIterator<Item = TimeSeriesPolicy>) -> Self {
        self.policies = Some(policies.into_iter().collect());
        self
    }

    /// Sets the raw policy.
    pub fn with_raw_policy(mut self, raw_policy: RawTimeSeriesPolicy) -> Self {
        self.raw_policy = Some(raw_policy);
        self
    }

    /// Sets [`disabled`](Self::disabled).
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Port of the internal `ValidateAndInitialize`, the checks the server runs: sets the
    /// default raw policy if there is none, sorts the policies by aggregation time and fails
    /// (with C#'s messages) when two policies share a name or an aggregation time, when a
    /// policy keeps its entries for less than the next one aggregates, or when an aggregation
    /// time isn't a multiple of the previous one.
    pub fn validate_and_initialize(&mut self) -> Result<()> {
        let raw_policy = self
            .raw_policy
            .get_or_insert_with(RawTimeSeriesPolicy::default);
        if !is_positive(&raw_policy.retention_time) {
            return Err(Error::invalid_operation(
                "Retention time of the RawPolicy must be greater than zero",
            ));
        }
        let raw_policy = raw_policy.0.clone();
        let Some(policies) = self.policies.as_mut() else {
            return Ok(());
        };
        if policies.is_empty() {
            return Ok(());
        }
        sort_by_aggregation_time(policies)?;

        let mut names = HashSet::new();
        for index in 0..policies.len() {
            let policy = &policies[index];
            if !names.insert(policy.name.to_uppercase()) {
                return Err(Error::invalid_operation(format!(
                    "Policy names must be unique, policy with the name '{}' has duplicates.",
                    policy.name
                )));
            }
            if !is_positive(&policy.aggregation_time) {
                return Err(Error::invalid_operation(format!(
                    "Aggregation time of '{}' must be greater than zero",
                    policy.name
                )));
            }
            if !is_positive(&policy.retention_time) {
                return Err(Error::invalid_operation(format!(
                    "Retention time of '{}' must be greater than zero",
                    policy.name
                )));
            }
            // Port of GetPreviousPolicy(index + 1).
            let prev = if index == 0 {
                &raw_policy
            } else {
                &policies[index - 1]
            };
            if prev
                .aggregation_time
                .try_compare(&policy.aggregation_time)?
                == Ordering::Equal
            {
                return Err(Error::invalid_operation(format!(
                    "The policy '{}' has the same aggregation time as the policy '{}'",
                    prev.name, policy.name
                )));
            }
            if prev.retention_time.try_compare(&policy.aggregation_time)? == Ordering::Less {
                return Err(Error::invalid_operation(format!(
                    "The policy '{}' has a retention time of '{}' but should be aggregated by policy '{}' with the aggregation time frame of {}",
                    prev.name, prev.retention_time, policy.name, policy.aggregation_time
                )));
            }
            // The first policy is always fine: its source is the raw data.
            if index > 0 && !prev.aggregation_time.is_multiple(&policy.aggregation_time) {
                return Err(Error::invalid_operation(format!(
                    "The aggregation time of the policy '{}' ({}) must be divided by the aggregation time of '{}' ({}) without a remainder.",
                    policy.name, policy.aggregation_time, prev.name, prev.aggregation_time
                )));
            }
        }
        Ok(())
    }
}

/// `Policies.Sort(TimeSeriesDownSamplePolicyComparer.Instance)`, failing (where C#'s sort
/// throws) when two aggregation times can't be compared. A stable insertion sort: the lists
/// are short.
fn sort_by_aggregation_time(policies: &mut [TimeSeriesPolicy]) -> Result<()> {
    for i in 1..policies.len() {
        let mut j = i;
        while j > 0
            && policies[j - 1]
                .aggregation_time
                .try_compare(&policies[j].aggregation_time)?
                == Ordering::Greater
        {
            policies.swap(j - 1, j);
            j -= 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(name: &str, aggregation: TimeValue, retention: TimeValue) -> TimeSeriesPolicy {
        TimeSeriesPolicy::new(name, aggregation, retention).unwrap()
    }

    fn configuration(
        raw: TimeValue,
        policies: Vec<TimeSeriesPolicy>,
    ) -> TimeSeriesCollectionConfiguration {
        TimeSeriesCollectionConfiguration::new()
            .with_raw_policy(RawTimeSeriesPolicy::new(raw).unwrap())
            .with_policies(policies)
    }

    #[test]
    fn policies_are_validated_on_construction() {
        let error =
            TimeSeriesPolicy::new("", TimeValue::from_hours(1), TimeValue::MAX_VALUE).unwrap_err();
        assert!(matches!(error, Error::InvalidArgument { .. }));
        assert!(TimeSeriesPolicy::new("ByHour", TimeValue::ZERO, TimeValue::MAX_VALUE).is_err());
        assert!(
            TimeSeriesPolicy::new(
                "ByHour",
                TimeValue::from_hours(1),
                TimeValue::from_hours(-1)
            )
            .is_err()
        );
        assert!(RawTimeSeriesPolicy::new(TimeValue::ZERO).is_err());
        let raw = RawTimeSeriesPolicy::new(TimeValue::from_hours(96)).unwrap();
        assert_eq!(raw.name(), "rawpolicy");
        assert!(RawTimeSeriesPolicy::is_raw(&raw));
        assert_eq!(
            RawTimeSeriesPolicy::default().retention_time(),
            &TimeValue::MAX_VALUE
        );
    }

    #[test]
    fn time_series_names_of_policies() {
        let by_hour = policy("ByHour", TimeValue::from_hours(1), TimeValue::MAX_VALUE);
        assert_eq!(by_hour.time_series_name("HeartRate"), "HeartRate@ByHour");
        assert_eq!(
            RawTimeSeriesPolicy::default().time_series_name("HeartRate"),
            "HeartRate"
        );
        assert_eq!(
            by_hour,
            policy("byhour", TimeValue::from_minutes(60), TimeValue::MAX_VALUE)
        );
    }

    #[test]
    fn serializes_like_to_json() {
        let configuration = configuration(
            TimeValue::from_hours(96),
            vec![policy(
                "ByMonthForever",
                TimeValue::from_months(1),
                TimeValue::MAX_VALUE,
            )],
        );
        assert_eq!(
            serde_json::to_string(&configuration).unwrap(),
            concat!(
                r#"{"RawPolicy":{"Name":"rawpolicy","RetentionTime":{"Value":345600,"Unit":"Second"},"AggregationTime":{"Value":0,"Unit":"None"}},"#,
                r#""Disabled":false,"Policies":[{"Name":"ByMonthForever","RetentionTime":{"Value":2147483647,"Unit":"None"},"AggregationTime":{"Value":1,"Unit":"Month"}}]}"#
            )
        );
        assert_eq!(
            serde_json::to_string(&TimeSeriesCollectionConfiguration::new().with_disabled(true))
                .unwrap(),
            r#"{"RawPolicy":null,"Disabled":true}"#
        );
        let read: TimeSeriesCollectionConfiguration =
            serde_json::from_str(&serde_json::to_string(&configuration).unwrap()).unwrap();
        assert_eq!(read, configuration);
    }

    #[test]
    fn validation_sorts_policies_and_sets_the_raw_policy() {
        let mut configuration = TimeSeriesCollectionConfiguration::new().with_policies([
            policy("ByYear", TimeValue::from_years(1), TimeValue::from_years(3)),
            policy(
                "ByHour",
                TimeValue::from_hours(1),
                TimeValue::from_hours(48),
            ),
            policy("ByDay", TimeValue::from_days(1), TimeValue::from_months(1)),
            policy(
                "ByMonth",
                TimeValue::from_months(1),
                TimeValue::from_years(1),
            ),
            policy(
                "ByMinute",
                TimeValue::from_minutes(1),
                TimeValue::from_minutes(180),
            ),
        ]);
        configuration.validate_and_initialize().unwrap();
        let names: Vec<_> = configuration
            .policies
            .as_ref()
            .unwrap()
            .iter()
            .map(TimeSeriesPolicy::name)
            .collect();
        assert_eq!(names, ["ByMinute", "ByHour", "ByDay", "ByMonth", "ByYear"]);
        assert_eq!(
            configuration.raw_policy,
            Some(RawTimeSeriesPolicy::default())
        );
    }

    // The three configurations of notValidConfigureShouldThrow in TimeSeriesConfiguration.ts
    // (Node.js client), which the server rejects with the messages validation produces.
    #[test]
    fn invalid_configurations_fail_like_the_server() {
        let mut first = configuration(
            TimeValue::from_months(1),
            vec![policy(
                "By30DaysFor5Years",
                TimeValue::from_days(30),
                TimeValue::from_years(5),
            )],
        );
        let error = first.validate_and_initialize().unwrap_err();
        assert!(error.to_string().contains(
            "Unable to compare 1 month with 30 days, since a month might have different number of days."
        ), "{error}");

        let mut second = configuration(
            TimeValue::from_months(12),
            vec![policy(
                "By365DaysFor5Years",
                TimeValue::from_seconds(365 * 24 * 3600),
                TimeValue::from_years(5),
            )],
        );
        let error = second.validate_and_initialize().unwrap_err();
        assert!(error.to_string().contains(
            "Unable to compare 1 year with 365 days, since a month might have different number of days."
        ), "{error}");

        let mut third = configuration(
            TimeValue::from_months(1),
            vec![
                policy(
                    "By27DaysFor1Year",
                    TimeValue::from_days(27),
                    TimeValue::from_years(1),
                ),
                policy(
                    "By364daysFor5Years",
                    TimeValue::from_days(364),
                    TimeValue::from_years(5),
                ),
            ],
        );
        let error = third.validate_and_initialize().unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }));
        assert!(error.to_string().contains(
            "The aggregation time of the policy 'By364daysFor5Years' (364 days) must be divided by the aggregation time of 'By27DaysFor1Year' (27 days) without a remainder."
        ), "{error}");
    }

    #[test]
    fn retention_shorter_than_the_next_aggregation_fails() {
        let mut configuration = configuration(
            TimeValue::from_seconds(10),
            vec![policy(
                "By15SecondsFor1Minute",
                TimeValue::from_seconds(15),
                TimeValue::from_seconds(60),
            )],
        );
        let error = configuration.validate_and_initialize().unwrap_err();
        assert!(error.to_string().contains(
            "The policy 'rawpolicy' has a retention time of '10 seconds' but should be aggregated by policy 'By15SecondsFor1Minute' with the aggregation time frame of 15 seconds"
        ), "{error}");

        let mut duplicates = TimeSeriesCollectionConfiguration::new().with_policies([
            policy("ByHour", TimeValue::from_hours(1), TimeValue::MAX_VALUE),
            policy("byhour", TimeValue::from_hours(2), TimeValue::MAX_VALUE),
        ]);
        assert!(
            duplicates
                .validate_and_initialize()
                .unwrap_err()
                .to_string()
                .contains(
                    "Policy names must be unique, policy with the name 'byhour' has duplicates."
                )
        );

        let mut same_aggregation = TimeSeriesCollectionConfiguration::new().with_policies([
            policy("A", TimeValue::from_hours(1), TimeValue::MAX_VALUE),
            policy("B", TimeValue::from_minutes(60), TimeValue::MAX_VALUE),
        ]);
        assert!(
            same_aggregation
                .validate_and_initialize()
                .unwrap_err()
                .to_string()
                .contains("The policy 'A' has the same aggregation time as the policy 'B'")
        );
    }
}
