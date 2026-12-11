//! Port of `Raven.Client/ServerWide/RachisEnum.cs` (`RachisState`).

use serde::{Deserialize, Serialize};
use std::fmt;

/// A node's state in the Raft (Rachis) cluster protocol.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum RachisState {
    /// `Passive`: not part of a cluster.
    Passive,
    /// `Candidate`: running for leader.
    Candidate,
    /// `Follower`.
    Follower,
    /// `LeaderElect`: elected, taking over.
    LeaderElect,
    /// `Leader`.
    Leader,
    /// A state this client version doesn't know.
    Unknown(String),
}

impl From<String> for RachisState {
    fn from(value: String) -> Self {
        match value.as_str() {
            "Passive" => Self::Passive,
            "Candidate" => Self::Candidate,
            "Follower" => Self::Follower,
            "LeaderElect" => Self::LeaderElect,
            "Leader" => Self::Leader,
            _ => Self::Unknown(value),
        }
    }
}

impl From<RachisState> for String {
    fn from(value: RachisState) -> Self {
        value.to_string()
    }
}

impl fmt::Display for RachisState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Passive => "Passive",
            Self::Candidate => "Candidate",
            Self::Follower => "Follower",
            Self::LeaderElect => "LeaderElect",
            Self::Leader => "Leader",
            Self::Unknown(value) => value,
        })
    }
}
