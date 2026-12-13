//! Port of `Raven.Client/Documents/Commands/Batches/DeleteCommandData.cs` and
//! `DeletePrefixedCommandData.cs`.

use super::command_data::{CommandData, CommandType, document_to_raw, to_raw};
use crate::documents::conventions::DocumentConventions;
use crate::documents::session::{AdvancedSessionOperations, BeforeDeleteEvent};
use crate::exceptions::Result;
use serde::Serialize;
use serde_json::value::RawValue;

/// `DELETE`: deletes a document. Deleting a document that doesn't exist succeeds.
#[derive(Debug, Clone)]
pub struct DeleteCommandData {
    id: String,
    change_vector: Option<String>,
    original_change_vector: Option<String>,
    document: Option<Box<RawValue>>,
}

impl DeleteCommandData {
    /// Port of `DeleteCommandData(id, changeVector)`. With a change vector the delete fails
    /// with [`Error::Concurrency`](crate::Error::Concurrency) unless the stored document has
    /// it; the original change vector is set to the same value, as in C#.
    pub fn new(id: impl Into<String>, change_vector: Option<&str>) -> Self {
        Self {
            id: id.into(),
            change_vector: change_vector.map(str::to_owned),
            original_change_vector: change_vector.map(str::to_owned),
            document: None,
        }
    }

    /// Port of the `originalChangeVector` constructor parameter.
    pub fn original_change_vector(mut self, original_change_vector: Option<&str>) -> Self {
        self.original_change_vector = original_change_vector.map(str::to_owned);
        self
    }

    /// Port of `Document`: the deleted document, which the session sends along for
    /// cluster-wide transactions.
    pub fn document<T: Serialize + ?Sized>(mut self, document: &T) -> Result<Self> {
        self.document = Some(document_to_raw(document, "the document")?);
        Ok(self)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Json<'a> {
    id: &'a str,
    change_vector: Option<&'a str>,
    #[serde(rename = "Type")]
    command_type: &'static str,
    document: Option<&'a RawValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    original_change_vector: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    id_prefixed: Option<bool>,
}

impl DeleteCommandData {
    fn json(&self, id_prefixed: Option<bool>) -> Result<Box<RawValue>> {
        to_raw(&Json {
            id: &self.id,
            change_vector: self.change_vector.as_deref(),
            command_type: "DELETE",
            document: self.document.as_deref(),
            original_change_vector: self.original_change_vector.as_deref(),
            id_prefixed,
        })
    }
}

impl CommandData for DeleteCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.id)
    }

    fn change_vector(&self) -> Option<&str> {
        self.change_vector.as_deref()
    }

    fn command_type(&self) -> CommandType {
        CommandType::Delete
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        self.json(None)
    }

    /// Port of `OnBeforeSaveChanges`: raises the session's `OnBeforeDelete` event for a
    /// deferred delete, with the id and no entity.
    fn on_before_save_changes(&mut self, session: &AdvancedSessionOperations) -> Result<()> {
        session.events.invoke_before_delete(&BeforeDeleteEvent {
            document_id: &self.id,
            entity: None,
            metadata: None,
        });
        Ok(())
    }
}

/// `DELETE` with `IdPrefixed`: deletes every document whose id starts with the prefix.
#[derive(Debug, Clone)]
pub struct DeletePrefixedCommandData {
    inner: DeleteCommandData,
}

impl DeletePrefixedCommandData {
    /// Port of `DeletePrefixedCommandData(prefix)`.
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            inner: DeleteCommandData::new(prefix, None),
        }
    }
}

impl CommandData for DeletePrefixedCommandData {
    fn id(&self) -> Option<&str> {
        self.inner.id()
    }

    fn command_type(&self) -> CommandType {
        CommandType::Delete
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        self.inner.json(Some(true))
    }

    /// Port of the `OnBeforeSaveChanges` C#'s `DeletePrefixedCommandData` inherits from
    /// `DeleteCommandData`: raises `OnBeforeDelete` with the prefix as the id.
    fn on_before_save_changes(&mut self, session: &AdvancedSessionOperations) -> Result<()> {
        self.inner.on_before_save_changes(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_json_like_csharp() {
        let conventions = DocumentConventions::default();
        assert_eq!(
            DeleteCommandData::new("users/2", Some("A:1-x"))
                .to_json(&conventions)
                .unwrap()
                .get(),
            r#"{"Id":"users/2","ChangeVector":"A:1-x","Type":"DELETE","Document":null,"OriginalChangeVector":"A:1-x"}"#
        );
        assert_eq!(
            DeletePrefixedCommandData::new("orders/")
                .to_json(&conventions)
                .unwrap()
                .get(),
            r#"{"Id":"orders/","ChangeVector":null,"Type":"DELETE","Document":null,"IdPrefixed":true}"#
        );
    }
}
