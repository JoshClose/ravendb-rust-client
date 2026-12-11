//! Port of `Raven.Client/Documents/Commands/Batches/PutCommandDataBase.cs`
//! (`PutCommandDataBase<T>`, `PutCommandData` and the internal
//! `PutCommandDataWithBlittableJson`, which differ only in the document's C# type).

use super::command_data::{CommandData, CommandType, document_to_raw, to_raw};
use crate::documents::conventions::DocumentConventions;
use crate::documents::session::ForceRevisionStrategy;
use crate::exceptions::Result;
use serde::Serialize;
use serde_json::value::RawValue;

/// `PUT`: stores a document as is (raw JSON, including any `@metadata`).
///
/// ```
/// use ravendb_client::documents::commands::batches::PutCommandData;
///
/// let put = PutCommandData::new("users/1", None, &serde_json::json!({ "Name": "John" }))?;
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct PutCommandData {
    id: String,
    change_vector: Option<String>,
    original_change_vector: Option<String>,
    document: Box<RawValue>,
    force_revision_creation_strategy: ForceRevisionStrategy,
    skip_overwrite_if_unchanged: bool,
}

impl PutCommandData {
    /// Port of `PutCommandData(id, changeVector, document)`. With a change vector the put
    /// fails with [`Error::Concurrency`](crate::Error::Concurrency) unless the stored document
    /// has it; the original change vector is set to the same value, as in C#.
    pub fn new<T: Serialize + ?Sized>(
        id: impl Into<String>,
        change_vector: Option<&str>,
        document: &T,
    ) -> Result<Self> {
        Ok(Self {
            id: id.into(),
            change_vector: change_vector.map(str::to_owned),
            original_change_vector: change_vector.map(str::to_owned),
            document: document_to_raw(document, "the document")?,
            force_revision_creation_strategy: ForceRevisionStrategy::None,
            skip_overwrite_if_unchanged: false,
        })
    }

    /// Port of the `originalChangeVector` constructor parameter: the change vector the
    /// session loaded, used by cluster-wide transactions.
    pub fn original_change_vector(mut self, original_change_vector: Option<&str>) -> Self {
        self.original_change_vector = original_change_vector.map(str::to_owned);
        self
    }

    /// Port of the `strategy` constructor parameter (`ForceRevisionCreationStrategy`).
    pub fn force_revision_creation_strategy(mut self, strategy: ForceRevisionStrategy) -> Self {
        self.force_revision_creation_strategy = strategy;
        self
    }

    /// Port of `Document`: the document's JSON.
    pub fn document(&self) -> &RawValue {
        &self.document
    }

    /// Port of the internal `SkipOverwriteIfUnchanged`: the server leaves the document alone
    /// when its content is unchanged. Only the server's Raven ETL sets it in C#.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn skip_overwrite_if_unchanged(mut self, skip: bool) -> Self {
        self.skip_overwrite_if_unchanged = skip;
        self
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Json<'a> {
    id: &'a str,
    change_vector: Option<&'a str>,
    document: &'a RawValue,
    #[serde(rename = "Type")]
    command_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    original_change_vector: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    force_revision_creation_strategy: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    skip_overwrite_if_unchanged: bool,
}

impl CommandData for PutCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.id)
    }

    fn change_vector(&self) -> Option<&str> {
        self.change_vector.as_deref()
    }

    fn command_type(&self) -> CommandType {
        CommandType::Put
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        to_raw(&Json {
            id: &self.id,
            change_vector: self.change_vector.as_deref(),
            document: &self.document,
            command_type: "PUT",
            original_change_vector: self.original_change_vector.as_deref(),
            force_revision_creation_strategy: (self.force_revision_creation_strategy
                != ForceRevisionStrategy::None)
                .then(|| self.force_revision_creation_strategy.to_string()),
            skip_overwrite_if_unchanged: self.skip_overwrite_if_unchanged,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn writes_json_like_csharp() {
        let conventions = DocumentConventions::default();
        let put = PutCommandData::new("users/1", None, &json!({"Name": "John"})).unwrap();
        assert_eq!(
            put.to_json(&conventions).unwrap().get(),
            r#"{"Id":"users/1","ChangeVector":null,"Document":{"Name":"John"},"Type":"PUT"}"#
        );
        let put = PutCommandData::new("users/1", Some("A:1-x"), &json!({"Name": "John"}))
            .unwrap()
            .original_change_vector(Some("A:0-y"))
            .force_revision_creation_strategy(ForceRevisionStrategy::Before);
        assert_eq!(
            put.to_json(&conventions).unwrap().get(),
            r#"{"Id":"users/1","ChangeVector":"A:1-x","Document":{"Name":"John"},"Type":"PUT","OriginalChangeVector":"A:0-y","ForceRevisionCreationStrategy":"Before"}"#
        );
        assert_eq!(put.id(), Some("users/1"));
        assert_eq!(put.change_vector(), Some("A:1-x"));
        assert_eq!(put.command_type(), CommandType::Put);
    }

    #[test]
    fn writes_skip_overwrite_if_unchanged_only_when_set() {
        let conventions = DocumentConventions::default();
        let put = PutCommandData::new("users/1", None, &json!({"Name": "John"}))
            .unwrap()
            .force_revision_creation_strategy(ForceRevisionStrategy::Before)
            .skip_overwrite_if_unchanged(true);
        assert_eq!(
            put.to_json(&conventions).unwrap().get(),
            r#"{"Id":"users/1","ChangeVector":null,"Document":{"Name":"John"},"Type":"PUT","ForceRevisionCreationStrategy":"Before","SkipOverwriteIfUnchanged":true}"#
        );
        let put = put.skip_overwrite_if_unchanged(false);
        assert!(
            !put.to_json(&conventions)
                .unwrap()
                .get()
                .contains("SkipOverwriteIfUnchanged")
        );
    }
}
