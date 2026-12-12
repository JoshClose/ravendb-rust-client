//! Port of `Raven.Client/Documents/Commands/Batches/BatchTrackChangesCommandData.cs`
//! (internal in C#; the session's `SaveChanges` sends it).

use super::command_data::{CommandData, CommandType, to_raw};
use crate::documents::conventions::DocumentConventions;
use crate::documents::conventions::casing::to_upper_invariant;
use crate::exceptions::Result;
use serde::Serialize;
use serde::ser::{SerializeMap, Serializer};
use serde_json::value::RawValue;
use std::collections::HashSet;

/// `BatchTrackChanges`: the change vectors of the documents a session tracks, which the
/// server checks so the batch fails if one of them changed since the session read it.
#[derive(Debug, Clone)]
pub(crate) struct BatchTrackChangesCommandData {
    /// Port of `TrackedEntities`: document id and change vector (`None` is written as
    /// `null`, as C# writes the null a new entity is tracked with), in the order given.
    tracked_entities: Vec<(String, Option<String>)>,
    /// The ids left out of the JSON, upper-cased as .NET's `OrdinalIgnoreCase` compares them
    /// (the session's sets use that comparer).
    ids_to_skip: HashSet<String>,
}

impl BatchTrackChangesCommandData {
    /// Port of `BatchTrackChangesCommandData(trackedEntities, idsToSkip)`.
    pub(crate) fn new(
        tracked_entities: Vec<(String, Option<String>)>,
        ids_to_skip: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            tracked_entities,
            ids_to_skip: ids_to_skip.into_iter().map(|id| ignore_case(&id)).collect(),
        }
    }

    /// Port of `TrackedEntities`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn tracked_entities(&self) -> &[(String, Option<String>)] {
        &self.tracked_entities
    }
}

/// The key .NET's `StringComparer.OrdinalIgnoreCase` compares by.
fn ignore_case(id: &str) -> String {
    id.chars().map(to_upper_invariant).collect()
}

/// The tracked entities that aren't skipped, as a JSON object in their order.
struct TrackedEntities<'a>(&'a BatchTrackChangesCommandData);

impl Serialize for TrackedEntities<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        for (id, change_vector) in &self.0.tracked_entities {
            if !self.0.ids_to_skip.contains(&ignore_case(id)) {
                map.serialize_entry(id, change_vector)?;
            }
        }
        map.end()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Json<'a> {
    #[serde(rename = "Type")]
    command_type: &'static str,
    tracked_entities: TrackedEntities<'a>,
}

impl CommandData for BatchTrackChangesCommandData {
    /// C# throws `NotSupportedException`.
    fn id(&self) -> Option<&str> {
        None
    }

    fn command_type(&self) -> CommandType {
        CommandType::BatchTrackChanges
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        to_raw(&Json {
            command_type: "BatchTrackChanges",
            tracked_entities: TrackedEntities(self),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_tracked_entities_that_are_not_skipped() {
        let command = BatchTrackChangesCommandData::new(
            vec![
                ("users/1".to_owned(), Some("A:1-x".to_owned())),
                ("Users/2".to_owned(), Some("A:2-y".to_owned())),
                ("users/3".to_owned(), Some("A:3-z".to_owned())),
                ("users/4".to_owned(), None),
            ],
            ["USERS/2".to_owned()],
        );
        assert_eq!(
            command
                .to_json(&DocumentConventions::default())
                .unwrap()
                .get(),
            r#"{"Type":"BatchTrackChanges","TrackedEntities":{"users/1":"A:1-x","users/3":"A:3-z","users/4":null}}"#
        );
        assert_eq!(command.id(), None);
        assert_eq!(command.name(), None);
        assert_eq!(command.change_vector(), None);
        assert_eq!(command.command_type(), CommandType::BatchTrackChanges);
        assert_eq!(command.tracked_entities().len(), 4);
    }
}
