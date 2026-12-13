//! Port of `Raven.Client/Documents/Subscriptions/SubscriptionCriteria.cs`:
//! `SubscriptionCreationOptions`, `SubscriptionUpdateOptions` and `Revision<T>`, with
//! `SubscriptionCreationOptions<T>` folded into [`SubscriptionCreationOptions`] (see
//! [`DocumentSubscriptions::create_for`](super::DocumentSubscriptions::create_for)).
//!
//! Not ported: the `Filter` and `Projection` expressions of `SubscriptionCreationOptions<T>`
//! (LINQ, compiled to JavaScript by `Lambda2Js`; write the RQL instead).
//!
//! [`SubscriptionTryout`] is the DTO only, as in C# (where it is internal) and in the Node.js
//! and Java clients: no client sends it. It is the body of the server's
//! `POST /databases/{db}/subscriptions/try` endpoint, which the Studio uses.

use super::SubscriptionIncludeBuilder;
use crate::documents::data_archival::ArchivedDataProcessingBehavior;
use crate::documents::indexes::escape_string;
use crate::exceptions::Result;
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};

/// Port of `SubscriptionCreationOptions`: what to create a subscription with.
///
/// It is written as C# writes it: every property, `null` included, in C#'s order.
///
/// ```
/// use ravendb_client::documents::subscriptions::SubscriptionCreationOptions;
///
/// let options = SubscriptionCreationOptions::new()
///     .name("orders-to-ship")
///     .query("from Orders where ShippedAt = null");
/// ```
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SubscriptionCreationOptions {
    /// Port of `Name`: the server generates one when `None`.
    pub name: Option<String>,
    /// Port of `Query`: the subscription's RQL, such as `from Orders where Freight > 10`.
    pub query: Option<String>,
    /// Port of `ChangeVector`: where to start, as a change vector, `LastDocument` or
    /// `DoNotChange` (updates); from the beginning when `None`.
    pub change_vector: Option<String>,
    /// Port of `MentorNode`: the node preferred to process the subscription.
    pub mentor_node: Option<String>,
    /// Port of `Disabled`: create it disabled.
    pub disabled: bool,
    /// Port of `PinToMentorNode`: only the mentor node may process it.
    pub pin_to_mentor_node: bool,
    /// Port of `ArchivedDataProcessingBehavior`: whether archived documents are sent; the
    /// database's default when `None`.
    pub archived_data_processing_behavior: Option<ArchivedDataProcessingBehavior>,
    #[serde(skip)]
    includes: Option<SubscriptionIncludeBuilder>,
}

impl SubscriptionCreationOptions {
    /// Empty options: a server-generated name, starting from the first document.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`name`](Self::name).
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Sets [`query`](Self::query).
    #[must_use]
    pub fn query(mut self, query: impl Into<String>) -> Self {
        self.query = Some(query.into());
        self
    }

    /// Sets [`change_vector`](Self::change_vector).
    #[must_use]
    pub fn change_vector(mut self, change_vector: impl Into<String>) -> Self {
        self.change_vector = Some(change_vector.into());
        self
    }

    /// Sets [`mentor_node`](Self::mentor_node).
    #[must_use]
    pub fn mentor_node(mut self, node_tag: impl Into<String>) -> Self {
        self.mentor_node = Some(node_tag.into());
        self
    }

    /// Sets [`disabled`](Self::disabled).
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets [`pin_to_mentor_node`](Self::pin_to_mentor_node).
    #[must_use]
    pub fn pin_to_mentor_node(mut self, pin: bool) -> Self {
        self.pin_to_mentor_node = pin;
        self
    }

    /// Sets [`archived_data_processing_behavior`](Self::archived_data_processing_behavior).
    #[must_use]
    pub fn archived_data_processing_behavior(
        mut self,
        behavior: ArchivedDataProcessingBehavior,
    ) -> Self {
        self.archived_data_processing_behavior = Some(behavior);
        self
    }

    /// Port of `SubscriptionCreationOptions<T>.Includes`: what to send along with each
    /// document. The include clause is appended to the query when the subscription is
    /// created, as C# appends it.
    #[must_use]
    pub fn includes(
        mut self,
        includes: impl FnOnce(SubscriptionIncludeBuilder) -> SubscriptionIncludeBuilder,
    ) -> Self {
        self.includes = Some(includes(self.includes.take().unwrap_or_default()));
        self
    }

    /// Port of `DocumentSubscriptions.CreateSubscriptionOptionsFromGeneric`: when there is
    /// no query, `from '{collection}' as doc` (with `(Revisions = true)` for revisions), then
    /// the include clause.
    pub(crate) fn with_generated_query(
        mut self,
        collection: Option<&str>,
        revisions: bool,
    ) -> Result<Self> {
        let mut query = match (self.query.take(), collection) {
            (Some(query), _) => query,
            (None, Some(collection)) => {
                let mut query = "from '".to_owned();
                escape_string(&mut query, collection);
                query.push('\'');
                if revisions {
                    query.push(' ');
                    query.push_str(INCLUDE_REVISIONS_RQL);
                }
                query.push_str(" as doc");
                query
            }
            (None, None) => {
                self.query = None;
                return Ok(self);
            }
        };
        if let Some(includes) = &self.includes {
            includes.write_to(&mut query)?;
        }
        self.query = Some(query);
        Ok(self)
    }
}

/// Port of `SubscriptionTryout`: a subscription query to try without creating a subscription.
///
/// This is the body of the server's `POST /databases/{db}/subscriptions/try?pageSize=…`
/// endpoint, which answers with the documents the subscription would send (the Studio's
/// "test subscription"). The C# client declares the type (as `internal`) and has no command
/// that sends it, and neither do the Node.js and Java clients, so this port has none either;
/// send it with a command of your own.
///
/// It is written as C# writes it: every property, `null` included, in C#'s order.
///
/// ```
/// use ravendb_client::documents::subscriptions::SubscriptionTryout;
///
/// let tryout = SubscriptionTryout::new("from Orders where Total > 100");
/// assert_eq!(
///     serde_json::to_string(&tryout).unwrap(),
///     r#"{"ChangeVector":null,"Query":"from Orders where Total > 100","ArchivedDataProcessingBehavior":null}"#
/// );
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SubscriptionTryout {
    /// Port of `ChangeVector`: where to start, as a change vector or `LastDocument`; from the
    /// beginning when `None`.
    #[serde(default)]
    pub change_vector: Option<String>,
    /// Port of `Query`: the subscription's RQL.
    #[serde(default)]
    pub query: Option<String>,
    /// Port of `ArchivedDataProcessingBehavior`: whether archived documents are sent; the
    /// database's default when `None`.
    #[serde(default)]
    pub archived_data_processing_behavior: Option<ArchivedDataProcessingBehavior>,
}

impl SubscriptionTryout {
    /// A tryout of `query`, from the first document.
    pub fn new(query: impl Into<String>) -> Self {
        Self {
            query: Some(query.into()),
            ..Self::default()
        }
    }

    /// Sets [`change_vector`](Self::change_vector).
    #[must_use]
    pub fn change_vector(mut self, change_vector: impl Into<String>) -> Self {
        self.change_vector = Some(change_vector.into());
        self
    }

    /// Sets [`archived_data_processing_behavior`](Self::archived_data_processing_behavior).
    #[must_use]
    pub fn archived_data_processing_behavior(
        mut self,
        behavior: ArchivedDataProcessingBehavior,
    ) -> Self {
        self.archived_data_processing_behavior = Some(behavior);
        self
    }
}

/// Port of `DocumentSubscriptions.IncludeRevisionsRQL`.
const INCLUDE_REVISIONS_RQL: &str = "(Revisions = true)";

/// Port of `SubscriptionUpdateOptions`: what to change in an existing subscription, found by
/// [`name`](Self::name) or [`id`](Self::id).
///
/// `disabled` and `pin_to_mentor_node` are sent only when set (C#'s `DisabledWasSet` and
/// `PinToMentorNodeWasSet`). C# inherits `ArchivedDataProcessingBehavior` from the creation
/// options but never sends it on update, so it isn't here.
///
/// ```
/// use ravendb_client::documents::subscriptions::SubscriptionUpdateOptions;
///
/// let options = SubscriptionUpdateOptions::new("orders").query("from Orders where Freight > 10");
/// ```
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct SubscriptionUpdateOptions {
    /// Port of `Id`: the subscription's task id (instead of, or with, the name).
    pub id: Option<i64>,
    /// Port of `CreateNew`: create the subscription if it doesn't exist.
    pub create_new: bool,
    /// Port of `Name`.
    pub name: Option<String>,
    /// Port of `Query`: the new query (`None` keeps the current one).
    pub query: Option<String>,
    /// Port of `ChangeVector`: where to continue from (`None` keeps the current position).
    pub change_vector: Option<String>,
    /// Port of `MentorNode`.
    pub mentor_node: Option<String>,
    /// Port of `Disabled` (sent only when set).
    pub disabled: Option<bool>,
    /// Port of `PinToMentorNode` (sent only when set).
    pub pin_to_mentor_node: Option<bool>,
}

impl SubscriptionUpdateOptions {
    /// Options for the subscription `name`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::default()
        }
    }

    /// Options for the subscription with the task id `id`.
    pub fn with_id(id: i64) -> Self {
        Self {
            id: Some(id),
            ..Self::default()
        }
    }

    /// Sets [`create_new`](Self::create_new).
    #[must_use]
    pub fn create_new(mut self, create_new: bool) -> Self {
        self.create_new = create_new;
        self
    }

    /// Sets [`query`](Self::query).
    #[must_use]
    pub fn query(mut self, query: impl Into<String>) -> Self {
        self.query = Some(query.into());
        self
    }

    /// Sets [`change_vector`](Self::change_vector).
    #[must_use]
    pub fn change_vector(mut self, change_vector: impl Into<String>) -> Self {
        self.change_vector = Some(change_vector.into());
        self
    }

    /// Sets [`mentor_node`](Self::mentor_node).
    #[must_use]
    pub fn mentor_node(mut self, node_tag: impl Into<String>) -> Self {
        self.mentor_node = Some(node_tag.into());
        self
    }

    /// Sets [`disabled`](Self::disabled).
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = Some(disabled);
        self
    }

    /// Sets [`pin_to_mentor_node`](Self::pin_to_mentor_node).
    #[must_use]
    pub fn pin_to_mentor_node(mut self, pin: bool) -> Self {
        self.pin_to_mentor_node = Some(pin);
        self
    }
}

/// Port of `BlittableJsonTextWriterExtensions.WriteSubscriptionUpdateOptions`.
impl Serialize for SubscriptionUpdateOptions {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        if let Some(id) = self.id {
            map.serialize_entry("Id", &id)?;
        }
        if let Some(pin) = self.pin_to_mentor_node {
            map.serialize_entry("PinToMentorNode", &pin)?;
        }
        map.serialize_entry("CreateNew", &self.create_new)?;
        map.serialize_entry("Name", &self.name)?;
        map.serialize_entry("Query", &self.query)?;
        map.serialize_entry("ChangeVector", &self.change_vector)?;
        map.serialize_entry("MentorNode", &self.mentor_node)?;
        if let Some(disabled) = self.disabled {
            map.serialize_entry("Disabled", &disabled)?;
        }
        map.end()
    }
}

/// Port of `Revision<T>`: one change of a document, for subscriptions on revisions
/// ([`DocumentSubscriptions::create_for_revisions`](super::DocumentSubscriptions::create_for_revisions)).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct Revision<T> {
    /// Port of `Previous`: the document before the change (`None` when it was created).
    pub previous: Option<T>,
    /// Port of `Current`: the document after the change (`None` when it was deleted).
    pub current: Option<T>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::subscriptions::TimeSeriesRangeType;
    use crate::util::TimeValue;

    #[test]
    fn creation_options_are_written_like_csharp() {
        let options = SubscriptionCreationOptions::new()
            .name("s")
            .query("from Users");
        assert_eq!(
            serde_json::to_string(&options).unwrap(),
            r#"{"Name":"s","Query":"from Users","ChangeVector":null,"MentorNode":null,"Disabled":false,"PinToMentorNode":false,"ArchivedDataProcessingBehavior":null}"#
        );
        let archived = SubscriptionCreationOptions::new()
            .archived_data_processing_behavior(ArchivedDataProcessingBehavior::ArchivedOnly);
        assert!(
            serde_json::to_string(&archived)
                .unwrap()
                .ends_with(r#""ArchivedDataProcessingBehavior":"ArchivedOnly"}"#)
        );
    }

    #[test]
    fn tryouts_are_written_like_csharp() {
        assert_eq!(
            serde_json::to_string(&SubscriptionTryout::default()).unwrap(),
            r#"{"ChangeVector":null,"Query":null,"ArchivedDataProcessingBehavior":null}"#
        );
        let tryout = SubscriptionTryout::new("from Users")
            .change_vector("LastDocument")
            .archived_data_processing_behavior(ArchivedDataProcessingBehavior::IncludeArchived);
        let json = serde_json::to_string(&tryout).unwrap();
        assert_eq!(
            json,
            r#"{"ChangeVector":"LastDocument","Query":"from Users","ArchivedDataProcessingBehavior":"IncludeArchived"}"#
        );
        assert_eq!(
            serde_json::from_str::<SubscriptionTryout>(&json).unwrap(),
            tryout
        );
        // Missing and unknown properties are fine.
        let partial: SubscriptionTryout =
            serde_json::from_str(r#"{"Query":"from Users","Newer":1}"#).unwrap();
        assert_eq!(partial, SubscriptionTryout::new("from Users"));
    }

    #[test]
    fn update_options_are_written_like_csharp() {
        let options = SubscriptionUpdateOptions::new("s").query("from Users");
        assert_eq!(
            serde_json::to_string(&options).unwrap(),
            r#"{"CreateNew":false,"Name":"s","Query":"from Users","ChangeVector":null,"MentorNode":null}"#
        );
        let options = SubscriptionUpdateOptions::with_id(5)
            .pin_to_mentor_node(true)
            .disabled(false)
            .create_new(true);
        assert_eq!(
            serde_json::to_string(&options).unwrap(),
            r#"{"Id":5,"PinToMentorNode":true,"CreateNew":true,"Name":null,"Query":null,"ChangeVector":null,"MentorNode":null,"Disabled":false}"#
        );
    }

    #[test]
    fn typed_queries_follow_csharp() {
        let options = SubscriptionCreationOptions::new()
            .with_generated_query(Some("Users"), false)
            .unwrap();
        assert_eq!(options.query.as_deref(), Some("from 'Users' as doc"));
        let revisions = SubscriptionCreationOptions::new()
            .with_generated_query(Some("It's"), true)
            .unwrap();
        assert_eq!(
            revisions.query.as_deref(),
            Some("from 'It\\'s' (Revisions = true) as doc")
        );
        let with_includes = SubscriptionCreationOptions::new()
            .includes(|i| i.include_documents("Company"))
            .includes(|i| {
                i.include_time_series_by_count("Heartrate", TimeSeriesRangeType::Last, 3)
                    .include_all_counters()
            })
            .with_generated_query(Some("Orders"), false)
            .unwrap();
        assert_eq!(
            with_includes.query.as_deref(),
            Some(
                "from 'Orders' as doc\ninclude doc.Company,counters(),timeseries('Heartrate', last(3))"
            )
        );
        // An explicit query keeps its text; the includes still follow it.
        let explicit = SubscriptionCreationOptions::new()
            .query("from Orders where Freight > 1")
            .includes(|i| {
                i.include_time_series("x", TimeSeriesRangeType::Last, TimeValue::from_hours(1))
            })
            .with_generated_query(Some("Ignored"), false)
            .unwrap();
        assert_eq!(
            explicit.query.as_deref(),
            Some("from Orders where Freight > 1\ninclude timeseries('x', last(3600, 'Second'))")
        );
    }

    #[test]
    fn revisions_read_missing_sides_as_none() {
        let revision: Revision<serde_json::Value> =
            serde_json::from_str(r#"{"Current":{"Name":"a"},"@metadata":{}}"#).unwrap();
        assert_eq!(revision.previous, None);
        assert_eq!(revision.current.unwrap()["Name"], "a");
    }
}
