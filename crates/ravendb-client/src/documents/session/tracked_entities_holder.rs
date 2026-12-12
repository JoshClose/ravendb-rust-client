//! Port of `TrackedEntitiesHolder` (internal, in RavenDB.Client 7.2's
//! `InMemoryDocumentSessionOperations.cs`): the change vectors a session checks when it saves,
//! for `OptimisticConcurrencyMode.WritesAndReads` and `RegisterForConcurrencyCheck`.
//!
//! `KnownMissingIdsHolder`, which records a missing id as "must not exist" here, is the
//! `add_known_missing*` methods of the session.

use super::in_memory_document_session_operations::id_key;
use crate::documents::commands::batches::BatchTrackChangesCommandData;
use indexmap::IndexMap;
use std::collections::HashSet;

/// Document id (as first seen) and change vector, keyed by [`id_key`] (C# uses an
/// `OrdinalIgnoreCase` dictionary).
type Entries = IndexMap<String, (String, Option<String>)>;

/// Port of `TrackedEntitiesHolder`.
#[derive(Debug, Clone, Default)]
pub(crate) struct TrackedEntitiesHolder {
    /// Port of `_trackedEntities`: what the session read, when it tracks reads.
    tracked: Entries,
    /// Port of `_forcedEntities`: registrations made with `register_for_concurrency_check`,
    /// kept apart so loads, refreshes and evictions neither override nor remove them, and
    /// honored in every mode. `None` as the change vector turns the check off for the id.
    forced: Option<Entries>,
    /// Port of `_shouldTrack`: `OptimisticConcurrencyMode::WritesAndReads` when the session
    /// was opened.
    should_track: bool,
}

/// `Dictionary[key] = value`: replaces the value, keeping the id's first spelling.
fn set(entries: &mut Entries, id: &str, change_vector: Option<String>) {
    entries
        .entry(id_key(id))
        .and_modify(|entry| entry.1 = change_vector.clone())
        .or_insert_with(|| (id.to_owned(), change_vector));
}

impl TrackedEntitiesHolder {
    /// Port of `TrackedEntitiesHolder(shouldTrack)`.
    pub(crate) fn new(should_track: bool) -> Self {
        Self {
            should_track,
            ..Self::default()
        }
    }

    /// Port of `ForceRegister`.
    pub(crate) fn force_register(&mut self, id: &str, change_vector: Option<String>) {
        set(
            self.forced.get_or_insert_with(Entries::new),
            id,
            change_vector,
        );
    }

    /// Port of `ClearForcedRegistrations`: a successful `save_changes` consumes them.
    pub(crate) fn clear_forced_registrations(&mut self) {
        self.forced = None;
    }

    /// Port of `TryRemove`.
    pub(crate) fn try_remove(&mut self, id: &str) {
        if self.should_track {
            self.tracked.shift_remove(&id_key(id));
        }
    }

    /// Port of `TryAdd`: records an id the first time only.
    pub(crate) fn try_add(&mut self, id: &str, change_vector: Option<&str>) {
        if self.should_track {
            self.tracked
                .entry(id_key(id))
                .or_insert_with(|| (id.to_owned(), change_vector.map(str::to_owned)));
        }
    }

    /// Port of `Clear`.
    pub(crate) fn clear(&mut self) {
        self.tracked.clear();
        self.forced = None;
    }

    /// Port of `TryUpdate`: changes the change vector of an id already tracked.
    pub(crate) fn try_update(&mut self, id: &str, change_vector: Option<&str>) -> bool {
        if !self.should_track {
            return false;
        }
        match self.tracked.get_mut(&id_key(id)) {
            Some(entry) => {
                entry.1 = change_vector.map(str::to_owned);
                true
            }
            None => false,
        }
    }

    /// Port of the indexer's setter.
    pub(crate) fn set(&mut self, id: &str, change_vector: Option<&str>) {
        if self.should_track {
            set(&mut self.tracked, id, change_vector.map(str::to_owned));
        }
    }

    /// The tracked ids and change vectors, in the order they were first tracked.
    #[cfg(test)]
    pub(crate) fn tracked(&self) -> Vec<(String, Option<String>)> {
        self.tracked.values().cloned().collect()
    }

    /// Port of `PrepareForEntitiesTrack`: the command checking the tracked and registered
    /// change vectors, without the ids `ids_already_checked` (keyed by [`id_key`]) writes
    /// check themselves; `None` when there is nothing to check.
    pub(crate) fn command(
        &self,
        ids_already_checked: &HashSet<String>,
    ) -> Option<BatchTrackChangesCommandData> {
        let entities = self.entities_to_check()?;
        let ids_to_skip = ids_already_checked
            .iter()
            .filter(|key| {
                // A write with its own change vector check makes the tracked read check
                // redundant, but must not swallow a check registered explicitly.
                !self
                    .forced
                    .as_ref()
                    .is_some_and(|forced| forced.contains_key(*key))
            })
            .cloned()
            .collect::<Vec<_>>();
        Some(BatchTrackChangesCommandData::new(
            entities.into_values().collect(),
            ids_to_skip,
        ))
    }

    /// Port of `BuildEntitiesToCheck`.
    fn entities_to_check(&self) -> Option<Entries> {
        let has_tracked = self.should_track && !self.tracked.is_empty();
        let Some(forced) = &self.forced else {
            return has_tracked.then(|| self.tracked.clone());
        };
        let mut entities = if has_tracked {
            self.tracked.clone()
        } else {
            Entries::new()
        };
        for (key, (id, change_vector)) in forced {
            // An explicit registration overrides what the session tracked for the id.
            match change_vector {
                None => {
                    entities.shift_remove(key);
                }
                Some(change_vector) => set(&mut entities, id, Some(change_vector.clone())),
            }
        }
        (!entities.is_empty()).then_some(entities)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::commands::batches::CommandData;
    use crate::documents::conventions::DocumentConventions;

    fn json(command: &BatchTrackChangesCommandData) -> String {
        command
            .to_json(&DocumentConventions::default())
            .unwrap()
            .get()
            .to_owned()
    }

    #[test]
    fn tracks_only_when_reads_are_tracked() {
        let mut holder = TrackedEntitiesHolder::new(false);
        holder.try_add("users/1", Some("A:1"));
        holder.set("users/2", Some("A:2"));
        assert!(holder.tracked().is_empty());
        assert!(!holder.try_update("users/1", Some("A:3")));
        assert!(holder.command(&HashSet::new()).is_none());

        // Registrations count in every mode.
        holder.force_register("users/3", Some("A:3".to_owned()));
        let command = holder.command(&HashSet::new()).unwrap();
        assert_eq!(
            json(&command),
            r#"{"Type":"BatchTrackChanges","TrackedEntities":{"users/3":"A:3"}}"#
        );
    }

    #[test]
    fn add_keeps_the_first_value_and_set_and_update_replace_it() {
        let mut holder = TrackedEntitiesHolder::new(true);
        holder.try_add("users/1", Some("A:1"));
        holder.try_add("USERS/1", Some("A:9"));
        assert_eq!(
            holder.tracked(),
            [("users/1".to_owned(), Some("A:1".to_owned()))]
        );
        holder.set("Users/1", Some("A:2"));
        assert!(holder.try_update("users/1", Some("A:3")));
        assert!(!holder.try_update("users/2", Some("A:3")));
        holder.try_add("users/2", None);
        holder.try_add("users/3", Some(""));
        holder.try_remove("USERS/2");
        assert_eq!(
            holder.tracked(),
            [
                ("users/1".to_owned(), Some("A:3".to_owned())),
                ("users/3".to_owned(), Some(String::new())),
            ]
        );
        holder.clear();
        assert!(holder.tracked().is_empty());
    }

    // C#'s BuildEntitiesToCheck and GetIdsToSkip: a registration overrides the tracked value
    // (None removes it), and a write's own check skips a tracked id but not a registered one.
    #[test]
    fn registrations_override_tracking_and_survive_the_writes_own_checks() {
        let mut holder = TrackedEntitiesHolder::new(true);
        holder.try_add("users/1", Some("A:1"));
        holder.try_add("users/2", Some("A:2"));
        holder.try_add("users/3", Some("A:3"));
        holder.force_register("users/2", None);
        holder.force_register("USERS/3", Some("A:30".to_owned()));
        holder.force_register("users/4", Some(String::new()));
        let checked = HashSet::from([id_key("users/1"), id_key("users/3")]);
        let command = holder.command(&checked).unwrap();
        assert_eq!(
            json(&command),
            r#"{"Type":"BatchTrackChanges","TrackedEntities":{"users/3":"A:30","users/4":""}}"#
        );

        holder.clear_forced_registrations();
        let command = holder.command(&checked).unwrap();
        assert_eq!(
            json(&command),
            r#"{"Type":"BatchTrackChanges","TrackedEntities":{"users/2":"A:2"}}"#
        );

        // Only disabled checks: nothing to send.
        let mut holder = TrackedEntitiesHolder::new(false);
        holder.force_register("users/1", Some("A:1".to_owned()));
        holder.force_register("users/1", None);
        assert!(holder.command(&HashSet::new()).is_none());
    }
}
