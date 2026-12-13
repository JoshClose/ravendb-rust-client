//! Port of `Raven.Client/Documents/Commands/Batches/PatchCommandData.cs` and
//! `BatchPatchCommandData.cs`.

use super::command_data::{CommandData, CommandType, document_to_raw, to_raw};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::PatchRequest;
use crate::documents::session::AdvancedSessionOperations;
use crate::exceptions::{Error, Result};
use serde::Serialize;
use serde_json::value::RawValue;

/// `PATCH`: runs a JavaScript patch on a document.
///
/// ```
/// use ravendb_client::documents::commands::batches::PatchCommandData;
/// use ravendb_client::documents::operations::PatchRequest;
///
/// let patch = PatchCommandData::new(
///     "users/1",
///     None,
///     PatchRequest::new("this.Age = args.age;").with_value("age", 31),
/// );
/// ```
#[derive(Debug, Clone)]
pub struct PatchCommandData {
    id: String,
    change_vector: Option<String>,
    patch: PatchRequest,
    patch_if_missing: Option<PatchRequest>,
    create_if_missing: Option<Box<RawValue>>,
    return_document: bool,
}

impl PatchCommandData {
    /// Port of `PatchCommandData(id, changeVector, patch)`.
    pub fn new(id: impl Into<String>, change_vector: Option<&str>, patch: PatchRequest) -> Self {
        Self {
            id: id.into(),
            change_vector: change_vector.map(str::to_owned),
            patch,
            patch_if_missing: None,
            create_if_missing: None,
            return_document: false,
        }
    }

    /// Port of `PatchCommandData(id, changeVector, patch, patchIfMissing)`: the patch that
    /// runs instead when the document doesn't exist.
    pub fn patch_if_missing(mut self, patch_if_missing: PatchRequest) -> Self {
        self.patch_if_missing = Some(patch_if_missing);
        self
    }

    /// Port of `CreateIfMissing`: the document to create when it doesn't exist.
    pub fn create_if_missing<T: Serialize + ?Sized>(mut self, document: &T) -> Result<Self> {
        self.create_if_missing = Some(document_to_raw(document, "the document")?);
        Ok(self)
    }

    /// Port of `Patch`.
    pub fn patch(&self) -> &PatchRequest {
        &self.patch
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct PatchJson<'a> {
    id: &'a str,
    change_vector: Option<&'a str>,
    patch: &'a PatchRequest,
    #[serde(rename = "Type")]
    command_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    patch_if_missing: Option<&'a PatchRequest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    create_if_missing: Option<&'a RawValue>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    return_document: bool,
}

impl CommandData for PatchCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.id)
    }

    fn change_vector(&self) -> Option<&str> {
        self.change_vector.as_deref()
    }

    fn command_type(&self) -> CommandType {
        CommandType::Patch
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        to_raw(&PatchJson {
            id: &self.id,
            change_vector: self.change_vector.as_deref(),
            patch: &self.patch,
            command_type: "PATCH",
            patch_if_missing: self.patch_if_missing.as_ref(),
            create_if_missing: self.create_if_missing.as_deref(),
            return_document: self.return_document,
        })
    }

    /// Port of `OnBeforeSaveChanges`: `ReturnDocument = session.IsLoaded(Id)`, so the
    /// session can update the entity it tracks with the patched document.
    fn on_before_save_changes(&mut self, session: &AdvancedSessionOperations) -> Result<()> {
        self.return_document = session.is_loaded(&self.id);
        Ok(())
    }
}

/// `BatchPATCH`: runs one patch on several documents. As in C#, the session doesn't update
/// its state from the result of this command.
#[derive(Debug, Clone)]
pub struct BatchPatchCommandData {
    ids: Vec<(String, Option<String>)>,
    patch: PatchRequest,
    patch_if_missing: Option<PatchRequest>,
}

impl BatchPatchCommandData {
    /// Port of `BatchPatchCommandData(IList<string> ids, patch, patchIfMissing)`.
    pub fn new<I, S>(
        ids: I,
        patch: PatchRequest,
        patch_if_missing: Option<PatchRequest>,
    ) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::with_change_vectors(
            ids.into_iter().map(|id| (id.into(), None)),
            patch,
            patch_if_missing,
        )
    }

    /// Port of `BatchPatchCommandData(IList<(string Id, string ChangeVector)> ids, patch,
    /// patchIfMissing)`: each document is patched only if it has the given change vector.
    pub fn with_change_vectors<I>(
        ids: I,
        patch: PatchRequest,
        patch_if_missing: Option<PatchRequest>,
    ) -> Result<Self>
    where
        I: IntoIterator<Item = (String, Option<String>)>,
    {
        let mut command = Self {
            ids: Vec::new(),
            patch,
            patch_if_missing,
        };
        for (id, change_vector) in ids {
            command.add(id, change_vector)?;
        }
        if command.ids.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be an empty collection. (Parameter 'ids')",
            ));
        }
        Ok(command)
    }

    fn add(&mut self, id: String, change_vector: Option<String>) -> Result<()> {
        if id.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null or whitespace. (Parameter 'id')",
            ));
        }
        // C#'s _seenIds compares case-insensitively.
        if self
            .ids
            .iter()
            .any(|(seen, _)| seen.to_lowercase() == id.to_lowercase())
        {
            return Err(Error::invalid_operation(format!(
                "Could not add ID '{id}' because item with the same ID was already added"
            )));
        }
        self.ids.push((id, change_vector));
        Ok(())
    }

    /// Port of `Ids`: the documents and their expected change vectors.
    pub fn ids(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.ids
            .iter()
            .map(|(id, change_vector)| (id.as_str(), change_vector.as_deref()))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct IdJson<'a> {
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    change_vector: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct BatchPatchJson<'a> {
    ids: Vec<IdJson<'a>>,
    patch: &'a PatchRequest,
    #[serde(rename = "Type")]
    command_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    patch_if_missing: Option<&'a PatchRequest>,
}

impl CommandData for BatchPatchCommandData {
    fn id(&self) -> Option<&str> {
        None
    }

    fn command_type(&self) -> CommandType {
        CommandType::BatchPatch
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        to_raw(&BatchPatchJson {
            ids: self
                .ids()
                .map(|(id, change_vector)| IdJson { id, change_vector })
                .collect(),
            patch: &self.patch,
            command_type: "BatchPATCH",
            patch_if_missing: self.patch_if_missing.as_ref(),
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
        let patch = PatchCommandData::new(
            "users/3",
            Some("A:3-z"),
            PatchRequest::new("this.Name = args.name;").with_value("name", "Jane"),
        )
        .patch_if_missing(PatchRequest::new("this.Name = 'x'"))
        .create_if_missing(&json!({"Name": "Created"}))
        .unwrap();
        assert_eq!(
            patch.to_json(&conventions).unwrap().get(),
            r#"{"Id":"users/3","ChangeVector":"A:3-z","Patch":{"Script":"this.Name = args.name;","Values":{"name":"Jane"}},"Type":"PATCH","PatchIfMissing":{"Script":"this.Name = 'x'","Values":{}},"CreateIfMissing":{"Name":"Created"}}"#
        );
        let mut simple = PatchCommandData::new("users/3", None, PatchRequest::new("this.X = 1"));
        // What `on_before_save_changes` sets for a document the session has loaded.
        simple.return_document = true;
        assert_eq!(
            simple.to_json(&conventions).unwrap().get(),
            r#"{"Id":"users/3","ChangeVector":null,"Patch":{"Script":"this.X = 1","Values":{}},"Type":"PATCH","ReturnDocument":true}"#
        );
    }

    #[test]
    fn batch_patch_validates_and_writes_ids() {
        let conventions = DocumentConventions::default();
        let command = BatchPatchCommandData::with_change_vectors(
            [
                ("users/1".to_owned(), None),
                ("users/2".to_owned(), Some("A:2-x".to_owned())),
            ],
            PatchRequest::new("this.X = 1"),
            None,
        )
        .unwrap();
        assert_eq!(
            command.to_json(&conventions).unwrap().get(),
            r#"{"Ids":[{"Id":"users/1"},{"Id":"users/2","ChangeVector":"A:2-x"}],"Patch":{"Script":"this.X = 1","Values":{}},"Type":"BatchPATCH"}"#
        );
        assert_eq!(command.id(), None);
        assert!(matches!(
            BatchPatchCommandData::new(["users/1", "USERS/1"], PatchRequest::new("x"), None),
            Err(Error::InvalidOperation { .. })
        ));
        assert!(matches!(
            BatchPatchCommandData::new(Vec::<String>::new(), PatchRequest::new("x"), None),
            Err(Error::InvalidArgument { .. })
        ));
        assert!(matches!(
            BatchPatchCommandData::new([" "], PatchRequest::new("x"), None),
            Err(Error::InvalidArgument { .. })
        ));
    }
}
