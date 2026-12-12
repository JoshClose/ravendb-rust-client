//! Port of `Raven.Client/Documents/Indexes/Suggestions/SuggestionOptions.cs`: the suggestion
//! settings of an index field (distance and accuracy). Query-time suggestion options are
//! [`queries::suggestions::SuggestionOptions`](crate::documents::queries::suggestions::SuggestionOptions).

use crate::documents::queries::suggestions::StringDistanceTypes;
use serde::{Deserialize, Serialize};

/// Port of `Indexes.Suggestions.SuggestionOptions`: how an index builds suggestions for a
/// field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct SuggestionOptions {
    /// Port of `Distance`: the string distance algorithm (Levenshtein by default).
    pub distance: StringDistanceTypes,
    /// Port of `Accuracy`: how similar a suggestion must be (0.5 by default).
    pub accuracy: f64,
}

impl Default for SuggestionOptions {
    fn default() -> Self {
        Self {
            distance: StringDistanceTypes::Levenshtein,
            accuracy: 0.5,
        }
    }
}

impl SuggestionOptions {
    /// The defaults: Levenshtein distance, accuracy 0.5.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the distance algorithm.
    pub fn with_distance(mut self, distance: StringDistanceTypes) -> Self {
        self.distance = distance;
        self
    }

    /// Sets the accuracy.
    pub fn with_accuracy(mut self, accuracy: f64) -> Self {
        self.accuracy = accuracy;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_and_json_match_csharp() {
        let options = SuggestionOptions::default();
        assert_eq!(
            serde_json::to_value(&options).unwrap(),
            json!({ "Distance": "Levenshtein", "Accuracy": 0.5 })
        );
        let parsed: SuggestionOptions =
            serde_json::from_value(json!({ "Distance": "NGram", "Unknown": 1 })).unwrap();
        assert_eq!(parsed.distance, StringDistanceTypes::NGram);
        assert_eq!(parsed.accuracy, 0.5);
    }
}
