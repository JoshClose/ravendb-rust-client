//! Port of `Raven.Client/Documents/Indexes/IndexFailureInformation.cs`.

use serde::Deserialize;

/// Port of `IndexFailureInformation`: how often an index failed, and whether that makes it
/// invalid (more than 15% of its attempts failed).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexFailureInformation {
    /// Port of `Name`.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `MapAttempts`.
    #[serde(default)]
    pub map_attempts: i64,
    /// Port of `MapSuccesses`.
    #[serde(default)]
    pub map_successes: i64,
    /// Port of `MapErrors`.
    #[serde(default)]
    pub map_errors: i64,
    /// Port of `MapReferenceAttempts`.
    #[serde(default)]
    pub map_reference_attempts: Option<i64>,
    /// Port of `MapReferenceSuccesses`.
    #[serde(default)]
    pub map_reference_successes: Option<i64>,
    /// Port of `MapReferenceErrors`.
    #[serde(default)]
    pub map_reference_errors: Option<i64>,
    /// Port of `ReduceAttempts`.
    #[serde(default)]
    pub reduce_attempts: Option<i64>,
    /// Port of `ReduceSuccesses`.
    #[serde(default)]
    pub reduce_successes: Option<i64>,
    /// Port of `ReduceErrors`.
    #[serde(default)]
    pub reduce_errors: Option<i64>,
}

const FAILURE_THRESHOLD: f32 = 0.15;
const SUFFICIENT_NUMBER_OF_ATTEMPTS_TO_CHECK_FAILURE_RATE: i64 = 100;
// C#: (int)(100 / (0.15f * 100)) = 6.
const MINIMAL_NUMBER_OF_ATTEMPTS_TO_CHECK_FAILURE_RATE: i64 =
    (SUFFICIENT_NUMBER_OF_ATTEMPTS_TO_CHECK_FAILURE_RATE as f32 / (FAILURE_THRESHOLD * 100.0))
        as i64;

impl IndexFailureInformation {
    /// Port of `IsInvalidIndex`.
    pub fn is_invalid_index(&self, is_stale: bool) -> bool {
        Self::check_index_invalid(
            self.map_attempts,
            self.map_errors,
            self.map_reference_attempts,
            self.map_reference_errors,
            self.reduce_attempts,
            self.reduce_errors,
            is_stale,
        )
    }

    /// Port of `CheckIndexInvalid`: more than 15% of the attempts failed. Under 100
    /// attempts, a stale index is never invalid, and under 6 an index is invalid only if
    /// every attempt failed.
    pub fn check_index_invalid(
        map_attempts: i64,
        map_errors: i64,
        map_reference_attempts: Option<i64>,
        map_reference_errors: Option<i64>,
        reduce_attempts: Option<i64>,
        reduce_errors: Option<i64>,
        is_stale: bool,
    ) -> bool {
        let attempts =
            map_attempts + map_reference_attempts.unwrap_or(0) + reduce_attempts.unwrap_or(0);
        let errors = map_errors + map_reference_errors.unwrap_or(0) + reduce_errors.unwrap_or(0);

        if attempts == 0 || errors == 0 {
            return false;
        }
        if attempts > SUFFICIENT_NUMBER_OF_ATTEMPTS_TO_CHECK_FAILURE_RATE {
            return (errors as f32 / attempts as f32) > FAILURE_THRESHOLD;
        }
        // we don't have enough attempts to make a good determination
        if is_stale {
            // an index hasn't complete yet, let it index more docs
            return false;
        }
        if attempts >= MINIMAL_NUMBER_OF_ATTEMPTS_TO_CHECK_FAILURE_RATE {
            // enough to calculate
            return (errors as f32 / attempts as f32) > FAILURE_THRESHOLD;
        }
        // no results and just errors
        attempts == errors
    }

    /// Port of `FailureRate`: failed attempts over all attempts.
    pub fn failure_rate(&self) -> f32 {
        let attempts = self.map_attempts
            + self.map_reference_attempts.unwrap_or(0)
            + self.reduce_attempts.unwrap_or(0);
        if attempts == 0 {
            return 0.0;
        }
        let errors = self.map_errors
            + self.map_reference_errors.unwrap_or(0)
            + self.reduce_errors.unwrap_or(0);
        errors as f32 / attempts as f32
    }

    /// Port of `GetErrorMessage`.
    pub fn error_message(&self) -> String {
        let name = self.name.as_deref().unwrap_or_default();
        let rate = format_percent(self.failure_rate());
        match self.reduce_attempts {
            None => format!(
                "Index {name} is invalid, out of {} map attempts, {} has failed. Error rate of {rate} exceeds allowed 15% error rate",
                self.map_attempts, self.map_errors
            ),
            Some(reduce_attempts) => format!(
                "Index {name} is invalid, out of {} map attempts and {reduce_attempts} reduce attempts, {} and {} has failed respectively. Error rate of {rate} exceeds allowed 15% error rate",
                self.map_attempts,
                self.map_errors,
                self.reduce_errors
                    .map(|e| e.to_string())
                    .unwrap_or_default()
            ),
        }
    }
}

/// .NET's `{value:#.##%}`: a percentage with at most two decimals and no leading zero.
fn format_percent(value: f32) -> String {
    let text = format!("{:.2}", f64::from(value) * 100.0);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    let text = text.strip_prefix('0').unwrap_or(text);
    format!("{text}%")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn checks_invalid_indexes_like_csharp() {
        let helpers: Value =
            serde_json::from_str(include_str!("../../../tests/fixtures/indexes/helpers.json"))
                .unwrap();
        let cases = helpers["check_index_invalid"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            assert_eq!(
                IndexFailureInformation::check_index_invalid(
                    case["map_attempts"].as_i64().unwrap(),
                    case["map_errors"].as_i64().unwrap(),
                    case["map_reference_attempts"].as_i64(),
                    case["map_reference_errors"].as_i64(),
                    case["reduce_attempts"].as_i64(),
                    case["reduce_errors"].as_i64(),
                    case["is_stale"].as_bool().unwrap(),
                ),
                case["invalid"].as_bool().unwrap(),
                "{case}"
            );
        }
    }

    #[test]
    fn writes_error_messages_like_csharp() {
        let helpers: Value =
            serde_json::from_str(include_str!("../../../tests/fixtures/indexes/helpers.json"))
                .unwrap();
        let map = IndexFailureInformation {
            name: Some("Users/ByName".into()),
            map_attempts: 300,
            map_errors: 100,
            ..Default::default()
        };
        assert_eq!(map.error_message(), helpers["failure_messages"][0]);
        let reduce = IndexFailureInformation {
            name: Some("Orders/Totals".into()),
            reduce_attempts: Some(30),
            reduce_errors: Some(7),
            ..map
        };
        assert_eq!(reduce.error_message(), helpers["failure_messages"][1]);
        assert!(reduce.is_invalid_index(false));
        assert_eq!(format_percent(1.0), "100%");
        assert_eq!(format_percent(0.001), ".1%");
        assert_eq!(format_percent(0.5), "50%");
    }
}
