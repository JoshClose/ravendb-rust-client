//! Port of `RevisionsConfiguration.cs`, `RevisionsCollectionConfiguration.cs` and
//! `RevisionsBinConfiguration.cs` (`Raven.Client.Documents.Operations.Revisions`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

/// Port of `RevisionsConfiguration`: the database's revisions settings, a default for every
/// collection plus per-collection overrides.
///
/// Serializes like C#'s `DefaultConverter` (`Default` and `Collections`, `null` when unset).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct RevisionsConfiguration {
    /// Port of `Default`: the settings for collections not listed in
    /// [`collections`](Self::collections). `None` means no revisions for them.
    #[serde(rename = "Default")]
    pub default_config: Option<RevisionsCollectionConfiguration>,
    /// Port of `Collections`: settings by collection name. The server compares collection
    /// names without regard to case and rejects two names that differ only in case.
    pub collections: Option<BTreeMap<String, RevisionsCollectionConfiguration>>,
}

impl RevisionsConfiguration {
    /// No default and no collections.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`default_config`](Self::default_config).
    #[must_use]
    pub fn default_config(mut self, configuration: RevisionsCollectionConfiguration) -> Self {
        self.default_config = Some(configuration);
        self
    }

    /// Adds (or replaces) the settings of one collection.
    #[must_use]
    pub fn collection(
        mut self,
        name: impl Into<String>,
        configuration: RevisionsCollectionConfiguration,
    ) -> Self {
        self.collections
            .get_or_insert_with(BTreeMap::new)
            .insert(name.into(), configuration);
        self
    }
}

/// Port of `RevisionsCollectionConfiguration`: the revisions settings of one collection (or
/// the default, or the conflict revisions).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct RevisionsCollectionConfiguration {
    /// Port of `MinimumRevisionsToKeep`: how many revisions to keep at least. `None` keeps
    /// them all.
    pub minimum_revisions_to_keep: Option<i64>,
    /// Port of `MinimumRevisionAgeToKeep`: how long to keep a revision at least. `None` keeps
    /// them regardless of age.
    #[serde(with = "crate::serde::time_span::option")]
    pub minimum_revision_age_to_keep: Option<Duration>,
    /// Port of `Disabled`: create no new revisions (existing ones are kept).
    pub disabled: bool,
    /// Port of `PurgeOnDelete`: delete a document's revisions when it is deleted.
    pub purge_on_delete: bool,
    /// Port of `MaximumRevisionsToDeleteUponDocumentUpdate`: how many obsolete revisions one
    /// document update may delete. `None` is no limit.
    pub maximum_revisions_to_delete_upon_document_update: Option<i64>,
}

impl RevisionsCollectionConfiguration {
    /// Revisions enabled, nothing limited.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`minimum_revisions_to_keep`](Self::minimum_revisions_to_keep).
    #[must_use]
    pub fn minimum_revisions_to_keep(mut self, count: i64) -> Self {
        self.minimum_revisions_to_keep = Some(count);
        self
    }

    /// Sets [`minimum_revision_age_to_keep`](Self::minimum_revision_age_to_keep).
    #[must_use]
    pub fn minimum_revision_age_to_keep(mut self, age: Duration) -> Self {
        self.minimum_revision_age_to_keep = Some(age);
        self
    }

    /// Sets [`disabled`](Self::disabled).
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets [`purge_on_delete`](Self::purge_on_delete).
    #[must_use]
    pub fn purge_on_delete(mut self, purge_on_delete: bool) -> Self {
        self.purge_on_delete = purge_on_delete;
        self
    }

    /// Sets
    /// [`maximum_revisions_to_delete_upon_document_update`](Self::maximum_revisions_to_delete_upon_document_update).
    #[must_use]
    pub fn maximum_revisions_to_delete_upon_document_update(mut self, count: i64) -> Self {
        self.maximum_revisions_to_delete_upon_document_update = Some(count);
        self
    }
}

/// Port of `RevisionsBinConfiguration`: the cleaner that removes old entries from the
/// revisions bin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct RevisionsBinConfiguration {
    /// Port of `Disabled`: don't run the cleaner.
    pub disabled: bool,
    /// Port of `MinimumEntriesAgeToKeepInMin`: entries younger than this many minutes are
    /// kept (default 30 days).
    pub minimum_entries_age_to_keep_in_min: i32,
    /// Port of `CleanerFrequencyInSec`: how often the cleaner runs, in seconds (default 5
    /// minutes).
    pub cleaner_frequency_in_sec: i64,
}

impl Default for RevisionsBinConfiguration {
    fn default() -> Self {
        Self {
            disabled: false,
            minimum_entries_age_to_keep_in_min: 30 * 24 * 60,
            cleaner_frequency_in_sec: 5 * 60,
        }
    }
}

impl RevisionsBinConfiguration {
    /// The C# defaults: enabled, keep 30 days, run every 5 minutes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`disabled`](Self::disabled).
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets [`minimum_entries_age_to_keep_in_min`](Self::minimum_entries_age_to_keep_in_min).
    #[must_use]
    pub fn minimum_entries_age_to_keep_in_min(mut self, minutes: i32) -> Self {
        self.minimum_entries_age_to_keep_in_min = minutes;
        self
    }

    /// Sets [`cleaner_frequency_in_sec`](Self::cleaner_frequency_in_sec).
    #[must_use]
    pub fn cleaner_frequency_in_sec(mut self, seconds: i64) -> Self {
        self.cleaner_frequency_in_sec = seconds;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_server_writes() {
        // The server writes `ToJson`'s order and may add fields.
        let configuration: RevisionsConfiguration = serde_json::from_str(
            r#"{"Default":{"Disabled":false,"MinimumRevisionsToKeep":5,"MinimumRevisionAgeToKeep":"1.02:03:04","PurgeOnDelete":false,"MaximumRevisionsToDeleteUponDocumentUpdate":null},
                "Collections":{"Users":{"Disabled":true,"New":1}}}"#,
        )
        .unwrap();
        let default = configuration.default_config.as_ref().unwrap();
        assert_eq!(default.minimum_revisions_to_keep, Some(5));
        assert_eq!(
            default.minimum_revision_age_to_keep,
            Some(Duration::from_secs(93_784))
        );
        assert!(configuration.collections.as_ref().unwrap()["Users"].disabled);

        let empty: RevisionsConfiguration = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, RevisionsConfiguration::new());

        let bin: RevisionsBinConfiguration = serde_json::from_str(r#"{"Disabled":true}"#).unwrap();
        assert_eq!(bin, RevisionsBinConfiguration::new().disabled(true));
        assert_eq!(bin.minimum_entries_age_to_keep_in_min, 43_200);
        assert_eq!(bin.cleaner_frequency_in_sec, 300);
    }

    #[test]
    fn builders_set_fields() {
        let configuration = RevisionsCollectionConfiguration::new()
            .minimum_revisions_to_keep(1)
            .minimum_revision_age_to_keep(Duration::from_secs(60))
            .disabled(true)
            .purge_on_delete(true)
            .maximum_revisions_to_delete_upon_document_update(2);
        assert_eq!(
            serde_json::to_string(&configuration).unwrap(),
            r#"{"MinimumRevisionsToKeep":1,"MinimumRevisionAgeToKeep":"00:01:00","Disabled":true,"PurgeOnDelete":true,"MaximumRevisionsToDeleteUponDocumentUpdate":2}"#
        );
        let bin = RevisionsBinConfiguration::new()
            .minimum_entries_age_to_keep_in_min(1)
            .cleaner_frequency_in_sec(2);
        assert_eq!(
            serde_json::to_string(&bin).unwrap(),
            r#"{"Disabled":false,"MinimumEntriesAgeToKeepInMin":1,"CleanerFrequencyInSec":2}"#
        );
    }
}
