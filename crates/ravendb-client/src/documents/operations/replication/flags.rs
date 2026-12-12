//! Port of the `[Flags]` enums `PullReplicationMode` (`PullReplicationMode.cs`) and
//! `PreventDeletionsMode` (`PullReplicationDefinition.cs`).
//!
//! C# writes a flags value as the names of its flags in ascending order, joined by `", "`
//! (`"HubToSink, SinkToHub"`), `"None"` for zero, and the number when some bits have no
//! name. Reading accepts the same forms; names this client doesn't know are kept and written
//! back, so a newer server's flags survive a round trip.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Declares a C# `[Flags]` enum: a set of named bits plus the names this client doesn't know.
macro_rules! flags_enum {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $( $(#[$fmeta:meta])* const $flag:ident = $bits:literal as $wire:literal; )+
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Default, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub struct $name {
            bits: u32,
            unknown: Vec<String>,
        }

        impl $name {
            /// No flag (C#'s `None`, the zero value).
            pub const NONE: Self = Self { bits: 0, unknown: Vec::new() };
            $( $(#[$fmeta])* pub const $flag: Self = Self { bits: $bits, unknown: Vec::new() }; )+

            const NAMED: &'static [(u32, &'static str)] = &[$(($bits, $wire)),+];

            /// The value of the known flags.
            pub fn bits(&self) -> u32 {
                self.bits
            }

            /// Whether every flag of `other` is set (C#'s `HasFlag`).
            pub fn contains(&self, other: &Self) -> bool {
                self.bits & other.bits == other.bits
                    && other.unknown.iter().all(|name| self.unknown.contains(name))
            }

            /// Whether no flag is set.
            pub fn is_empty(&self) -> bool {
                self.bits == 0 && self.unknown.is_empty()
            }

            /// Flag names this client version doesn't know, as the server sent them.
            pub fn unknown(&self) -> &[String] {
                &self.unknown
            }
        }

        impl ::std::ops::BitOr for $name {
            type Output = Self;

            fn bitor(mut self, rhs: Self) -> Self {
                self.bits |= rhs.bits;
                for name in rhs.unknown {
                    if !self.unknown.contains(&name) {
                        self.unknown.push(name);
                    }
                }
                self
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write_flags(f, self.bits, Self::NAMED, &self.unknown)
            }
        }

        impl ::std::fmt::Debug for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write!(f, "{}({})", stringify!($name), self)
            }
        }

        impl ::std::str::FromStr for $name {
            type Err = ::std::convert::Infallible;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                let (bits, unknown) = parse_flags(text, Self::NAMED);
                Ok(Self { bits, unknown })
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = String::deserialize(deserializer)?;
                let (bits, unknown) = parse_flags(&text, Self::NAMED);
                Ok(Self { bits, unknown })
            }
        }
    };
}

flags_enum! {
    /// Port of `PullReplicationMode`: the directions a pull replication task replicates in.
    /// Combine flags with `|`.
    pub struct PullReplicationMode {
        /// `HubToSink`: the sink pulls from the hub.
        const HUB_TO_SINK = 1 as "HubToSink";
        /// `SinkToHub`: the sink pushes to the hub.
        const SINK_TO_HUB = 2 as "SinkToHub";
    }
}

flags_enum! {
    /// Port of `PreventDeletionsMode`: whether deletions on the sink reach the hub.
    pub struct PreventDeletionsMode {
        /// `PreventSinkToHubDeletions`: deletions on the sink are not replicated to the hub.
        const PREVENT_SINK_TO_HUB_DELETIONS = 1 as "PreventSinkToHubDeletions";
    }
}

/// C#'s `Enum.ToString()` for a `[Flags]` enum, plus the unknown names.
fn write_flags(
    f: &mut fmt::Formatter<'_>,
    bits: u32,
    named: &[(u32, &str)],
    unknown: &[String],
) -> fmt::Result {
    let covered = named.iter().fold(0, |acc, (value, _)| acc | value);
    let mut parts: Vec<String> = Vec::new();
    if bits & !covered != 0 {
        // Bits without a name: C# writes the number.
        parts.push(bits.to_string());
    } else {
        parts.extend(
            named
                .iter()
                .filter(|(value, _)| bits & value == *value)
                .map(|(_, name)| (*name).to_owned()),
        );
    }
    parts.extend(unknown.iter().cloned());
    if parts.is_empty() {
        f.write_str("None")
    } else {
        f.write_str(&parts.join(", "))
    }
}

/// C#'s `Enum.Parse` for a `[Flags]` enum (names or numbers, separated by commas), keeping
/// names it doesn't know.
fn parse_flags(text: &str, named: &[(u32, &str)]) -> (u32, Vec<String>) {
    let mut bits = 0;
    let mut unknown = Vec::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        if part == "None" {
            continue;
        }
        if let Some((value, _)) = named.iter().find(|(_, name)| *name == part) {
            bits |= value;
        } else if let Ok(value) = part.parse::<u32>() {
            bits |= value;
        } else if !unknown.iter().any(|u: &String| u == part) {
            unknown.push(part.to_owned());
        }
    }
    (bits, unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_flags_like_csharp() {
        let both = PullReplicationMode::HUB_TO_SINK | PullReplicationMode::SINK_TO_HUB;
        assert_eq!(
            serde_json::to_string(&both).unwrap(),
            "\"HubToSink, SinkToHub\""
        );
        assert_eq!(PullReplicationMode::NONE.to_string(), "None");
        assert_eq!(PullReplicationMode::default(), PullReplicationMode::NONE);
        assert_eq!(PullReplicationMode::SINK_TO_HUB.to_string(), "SinkToHub");
        assert_eq!(
            PreventDeletionsMode::PREVENT_SINK_TO_HUB_DELETIONS.to_string(),
            "PreventSinkToHubDeletions"
        );
        assert!(both.contains(&PullReplicationMode::SINK_TO_HUB));
        assert!(!PullReplicationMode::HUB_TO_SINK.contains(&PullReplicationMode::SINK_TO_HUB));
        assert!(PullReplicationMode::NONE.is_empty());
    }

    #[test]
    fn reads_flags_tolerantly() {
        let read: PullReplicationMode = serde_json::from_str("\"SinkToHub, HubToSink\"").unwrap();
        assert_eq!(
            read,
            PullReplicationMode::HUB_TO_SINK | PullReplicationMode::SINK_TO_HUB
        );
        let read: PullReplicationMode = serde_json::from_str("\"None\"").unwrap();
        assert_eq!(read, PullReplicationMode::NONE);
        let read: PullReplicationMode = serde_json::from_str("\"3\"").unwrap();
        assert_eq!(read.bits(), 3);
        let read: PullReplicationMode = serde_json::from_str("\"HubToSink, Teleport\"").unwrap();
        assert!(read.contains(&PullReplicationMode::HUB_TO_SINK));
        assert_eq!(read.unknown(), ["Teleport"]);
        assert_eq!(
            serde_json::to_string(&read).unwrap(),
            "\"HubToSink, Teleport\""
        );
        let read: PullReplicationMode = "8".parse().unwrap();
        assert_eq!(read.to_string(), "8");
        assert_eq!(format!("{read:?}"), "PullReplicationMode(8)");
    }
}
