//! Port of `Raven.Client/Http/ReadBalanceBehavior.cs`.

use serde::{Deserialize, Serialize};
use std::fmt;

/// How read requests are spread over the nodes of a database group.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum ReadBalanceBehavior {
    /// `None`: reads go to the preferred node.
    #[default]
    None,
    /// `RoundRobin`: each session picks a node by its session id.
    RoundRobin,
    /// `FastestNode`: reads go to the node that answered fastest in a speed test.
    FastestNode,
    /// A value this client version doesn't know.
    Unknown(String),
}

impl From<String> for ReadBalanceBehavior {
    fn from(value: String) -> Self {
        match value.as_str() {
            "None" => Self::None,
            "RoundRobin" => Self::RoundRobin,
            "FastestNode" => Self::FastestNode,
            _ => Self::Unknown(value),
        }
    }
}

impl From<ReadBalanceBehavior> for String {
    fn from(value: ReadBalanceBehavior) -> Self {
        value.to_string()
    }
}

impl fmt::Display for ReadBalanceBehavior {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::None => "None",
            Self::RoundRobin => "RoundRobin",
            Self::FastestNode => "FastestNode",
            Self::Unknown(value) => value,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let value: ReadBalanceBehavior = serde_json::from_str("\"FastestNode\"").unwrap();
        assert_eq!(value, ReadBalanceBehavior::FastestNode);
        assert_eq!(serde_json::to_string(&value).unwrap(), "\"FastestNode\"");
        let value: ReadBalanceBehavior = serde_json::from_str("\"Nearest\"").unwrap();
        assert_eq!(value, ReadBalanceBehavior::Unknown("Nearest".into()));
    }
}
