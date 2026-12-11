//! Port of `Raven.Client/Http/LoadBalanceBehavior.cs`.

use serde::{Deserialize, Serialize};
use std::fmt;

/// How sessions are spread over the nodes of a database group, for reads and writes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum LoadBalanceBehavior {
    /// `None`: use the read balance behavior.
    #[default]
    None,
    /// `UseSessionContext`: sessions with the same context use the same node.
    UseSessionContext,
    /// A value this client version doesn't know.
    Unknown(String),
}

impl From<String> for LoadBalanceBehavior {
    fn from(value: String) -> Self {
        match value.as_str() {
            "None" => Self::None,
            "UseSessionContext" => Self::UseSessionContext,
            _ => Self::Unknown(value),
        }
    }
}

impl From<LoadBalanceBehavior> for String {
    fn from(value: LoadBalanceBehavior) -> Self {
        value.to_string()
    }
}

impl fmt::Display for LoadBalanceBehavior {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::None => "None",
            Self::UseSessionContext => "UseSessionContext",
            Self::Unknown(value) => value,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let value: LoadBalanceBehavior = serde_json::from_str("\"UseSessionContext\"").unwrap();
        assert_eq!(value, LoadBalanceBehavior::UseSessionContext);
        assert_eq!(
            serde_json::to_string(&value).unwrap(),
            "\"UseSessionContext\""
        );
    }
}
