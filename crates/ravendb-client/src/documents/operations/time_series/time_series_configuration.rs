//! Port of `Raven.Client/Documents/Operations/TimeSeries/TimeSeriesConfiguration.cs`.

use super::TimeSeriesCollectionConfiguration;
use super::time_series_collection_configuration::eq_ignore_case;
use crate::exceptions::{Error, Result};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

/// Port of `DefaultPolicyCheckFrequency`: how often the server applies the policies when the
/// configuration doesn't say.
pub const DEFAULT_POLICY_CHECK_FREQUENCY: Duration = Duration::from_secs(600);

/// Port of `TimeSeriesConfiguration`: the time-series settings of a database, its rollup
/// and retention policies per collection and the names of the values of its time series.
///
/// It is written as C#'s `ToJson` writes it: `Collections`, `PolicyCheckFrequency` (`null`
/// when unset) and `NamedValues` only when set. It reads the `TimeSeries` property of a
/// database record:
///
/// ```
/// use ravendb_client::documents::operations::time_series::TimeSeriesConfiguration;
///
/// let record_part = serde_json::json!({
///     "Collections": {"Users": {"Disabled": false, "Policies": [], "RawPolicy": null}},
///     "PolicyCheckFrequency": "00:10:00",
///     "NamedValues": {"Users": {"HeartRate": ["BPM"]}}
/// });
/// let configuration: TimeSeriesConfiguration = serde_json::from_value(record_part)?;
/// assert!(configuration.collection("users").is_some());
/// assert_eq!(configuration.names("users", "heartrate"), Some(&["BPM".to_owned()][..]));
/// # Ok::<(), serde_json::Error>(())
/// ```
///
/// Collections and named values are kept in key order. C# looks them up ignoring case; use
/// [`collection`](Self::collection) and [`names`](Self::names) to do the same.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesConfiguration {
    /// Port of `Collections`: the policies of each collection.
    #[serde(default, deserialize_with = "null_as_default")]
    pub collections: BTreeMap<String, TimeSeriesCollectionConfiguration>,
    /// Port of `PolicyCheckFrequency`: how often the server applies the policies; `None`
    /// means [`DEFAULT_POLICY_CHECK_FREQUENCY`].
    #[serde(with = "crate::serde::time_span::option", default)]
    pub policy_check_frequency: Option<Duration>,
    /// Port of `NamedValues`: collection → time series → the names of its values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub named_values: Option<BTreeMap<String, BTreeMap<String, Vec<String>>>>,
}

fn null_as_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// The entry of `map` whose key equals `key` ignoring case.
fn find_ignore_case<'a, V>(map: &'a BTreeMap<String, V>, key: &str) -> Option<(&'a String, &'a V)> {
    map.get_key_value(key)
        .or_else(|| map.iter().find(|(k, _)| eq_ignore_case(k, key)))
}

/// The key of `map` that equals `key` ignoring case, or `key` itself.
fn existing_key<V>(map: &BTreeMap<String, V>, key: &str) -> String {
    find_ignore_case(map, key)
        .map(|(k, _)| k.clone())
        .unwrap_or_else(|| key.to_owned())
}

impl TimeSeriesConfiguration {
    /// An empty configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds (or replaces) the configuration of a collection.
    pub fn with_collection(
        mut self,
        collection: impl Into<String>,
        configuration: TimeSeriesCollectionConfiguration,
    ) -> Self {
        self.collections.insert(collection.into(), configuration);
        self
    }

    /// Sets [`policy_check_frequency`](Self::policy_check_frequency).
    pub fn with_policy_check_frequency(mut self, frequency: Duration) -> Self {
        self.policy_check_frequency = Some(frequency);
        self
    }

    /// The configuration of `collection`, ignoring case like C#'s dictionary.
    pub fn collection(&self, collection: &str) -> Option<&TimeSeriesCollectionConfiguration> {
        find_ignore_case(&self.collections, collection).map(|(_, v)| v)
    }

    /// Port of `AddValueName`: sets the value names of a time series of a collection,
    /// replacing earlier ones. Names match ignoring case.
    pub fn add_value_name(
        &mut self,
        collection: &str,
        time_series: &str,
        names: impl IntoIterator<Item = impl Into<String>>,
    ) {
        let names = names.into_iter().map(Into::into).collect();
        let holder = self.time_series_holder(collection);
        let key = existing_key(holder, time_series);
        holder.insert(key, names);
    }

    /// Port of `TryAddValueName`: like [`add_value_name`](Self::add_value_name), but leaves
    /// existing names alone and returns `false` when the time series has some.
    pub fn try_add_value_name(
        &mut self,
        collection: &str,
        time_series: &str,
        names: impl IntoIterator<Item = impl Into<String>>,
    ) -> bool {
        let holder = self.time_series_holder(collection);
        if find_ignore_case(holder, time_series).is_some() {
            return false;
        }
        holder.insert(
            time_series.to_owned(),
            names.into_iter().map(Into::into).collect(),
        );
        true
    }

    fn time_series_holder(&mut self, collection: &str) -> &mut BTreeMap<String, Vec<String>> {
        let named_values = self.named_values.get_or_insert_with(BTreeMap::new);
        let key = existing_key(named_values, collection);
        named_values.entry(key).or_default()
    }

    /// Port of `GetNames`: the value names of a time series of a collection, matched
    /// ignoring case; `None` when there are none.
    pub fn names(&self, collection: &str, time_series: &str) -> Option<&[String]> {
        let named_values = self.named_values.as_ref()?;
        let (_, holder) = find_ignore_case(named_values, collection)?;
        find_ignore_case(holder, time_series).map(|(_, names)| names.as_slice())
    }

    /// Port of the internal `InitializeRollupAndRetention`, the checks the server runs: when
    /// there are collections, defaults the policy check frequency to 10 minutes, fails when it
    /// is zero, and validates every collection
    /// ([`TimeSeriesCollectionConfiguration::validate_and_initialize`]).
    pub fn initialize_rollup_and_retention(&mut self) -> Result<()> {
        if self.collections.is_empty() {
            return Ok(());
        }
        let frequency = self
            .policy_check_frequency
            .get_or_insert(DEFAULT_POLICY_CHECK_FREQUENCY);
        if frequency.is_zero() {
            return Err(Error::invalid_argument(
                "PolicyCheckFrequency must be positive.",
            ));
        }
        for configuration in self.collections.values_mut() {
            configuration.validate_and_initialize()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::time_series::{RawTimeSeriesPolicy, TimeSeriesPolicy};
    use crate::util::TimeValue;

    #[test]
    fn named_values_ignore_case() {
        let mut configuration = TimeSeriesConfiguration::new();
        assert_eq!(configuration.names("Users", "HeartRate"), None);
        configuration.add_value_name("Users", "HeartRate", ["BPM"]);
        configuration.add_value_name("users", "heartrate", ["Beats"]);
        assert!(!configuration.try_add_value_name("USERS", "HEARTRATE", ["X"]));
        assert!(configuration.try_add_value_name("users", "Location", ["Lat", "Lon"]));
        assert_eq!(
            configuration.names("USERS", "heartRate"),
            Some(&["Beats".to_owned()][..])
        );
        assert_eq!(
            serde_json::to_value(&configuration).unwrap()["NamedValues"],
            serde_json::json!({"Users": {"HeartRate": ["Beats"], "Location": ["Lat", "Lon"]}})
        );
        assert_eq!(configuration.names("Users", "Missing"), None);
        assert_eq!(configuration.names("Orders", "HeartRate"), None);
    }

    #[test]
    fn serializes_like_to_json() {
        assert_eq!(
            serde_json::to_string(&TimeSeriesConfiguration::new()).unwrap(),
            r#"{"Collections":{},"PolicyCheckFrequency":null}"#
        );
        let configuration = TimeSeriesConfiguration::new()
            .with_collection(
                "Orders",
                TimeSeriesCollectionConfiguration::new().with_disabled(true),
            )
            .with_policy_check_frequency(Duration::from_secs(90));
        assert_eq!(
            serde_json::to_string(&configuration).unwrap(),
            r#"{"Collections":{"Orders":{"RawPolicy":null,"Disabled":true}},"PolicyCheckFrequency":"00:01:30"}"#
        );
    }

    #[test]
    fn reads_what_the_server_sends() {
        let configuration: TimeSeriesConfiguration = serde_json::from_str(
            r#"{"Collections":null,"PolicyCheckFrequency":null,"NamedValues":null}"#,
        )
        .unwrap();
        assert_eq!(configuration, TimeSeriesConfiguration::new());

        let configuration: TimeSeriesConfiguration = serde_json::from_str(
            r#"{"Collections":{"Users":{"Disabled":false,"Policies":[{"Name":"ByHour","RetentionTime":{"Value":172800,"Unit":"Second"},"AggregationTime":{"Value":3600,"Unit":"Second"}}],"RawPolicy":{"Name":"rawpolicy","RetentionTime":{"Value":2147483647,"Unit":"None"},"AggregationTime":{"Value":0,"Unit":"None"}}}},"PolicyCheckFrequency":"00:10:00","NamedValues":null}"#,
        )
        .unwrap();
        let users = configuration.collection("USERS").unwrap();
        assert_eq!(users.raw_policy, Some(RawTimeSeriesPolicy::default()));
        assert_eq!(
            users.policies.as_deref().unwrap(),
            [
                TimeSeriesPolicy::new("ByHour", TimeValue::from_hours(1), TimeValue::from_days(2))
                    .unwrap()
            ]
        );
        assert_eq!(
            configuration.policy_check_frequency,
            Some(DEFAULT_POLICY_CHECK_FREQUENCY)
        );
    }

    #[test]
    fn initialize_defaults_the_check_frequency() {
        let mut empty = TimeSeriesConfiguration::new();
        empty.initialize_rollup_and_retention().unwrap();
        assert_eq!(empty.policy_check_frequency, None);

        let mut configuration = TimeSeriesConfiguration::new()
            .with_collection("Users", TimeSeriesCollectionConfiguration::new());
        configuration.initialize_rollup_and_retention().unwrap();
        assert_eq!(
            configuration.policy_check_frequency,
            Some(DEFAULT_POLICY_CHECK_FREQUENCY)
        );
        assert!(configuration.collections["Users"].raw_policy.is_some());

        configuration.policy_check_frequency = Some(Duration::ZERO);
        assert!(matches!(
            configuration.initialize_rollup_and_retention(),
            Err(Error::InvalidArgument { .. })
        ));
    }
}
