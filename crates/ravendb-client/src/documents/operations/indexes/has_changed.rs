//! Port of `Raven.Client/Documents/Operations/Indexes/IndexHasChangedOperation.cs`.

use super::read;
use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::IndexDefinition;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use serde::Deserialize;

/// Asks whether a definition differs from the deployed index of the same name (C#'s
/// `IndexHasChangedOperation`): `true` when putting it would change the index, or when there
/// is no such index.
#[derive(Debug, Clone)]
pub struct IndexHasChangedOperation {
    definition: IndexDefinition,
}

impl IndexHasChangedOperation {
    /// An operation comparing `definition` with the deployed index.
    pub fn new(definition: IndexDefinition) -> Self {
        Self { definition }
    }
}

impl MaintenanceOperation for IndexHasChangedOperation {
    type Command = IndexHasChangedCommand;

    fn get_command(&self, conventions: &DocumentConventions) -> Result<Self::Command> {
        IndexHasChangedCommand::new(conventions, &self.definition)
    }
}

/// `POST /databases/{database}/indexes/has-changed` (C#'s private
/// `IndexHasChangedOperation.IndexHasChangedCommand`).
#[derive(Debug, Clone)]
pub struct IndexHasChangedCommand {
    body: RequestBody,
    result: Option<bool>,
}

impl IndexHasChangedCommand {
    /// A command comparing `definition` with the deployed index.
    pub fn new(_conventions: &DocumentConventions, definition: &IndexDefinition) -> Result<Self> {
        if definition.name.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'Name')",
            ));
        }
        definition.index_type()?;
        definition.source_type()?;
        Ok(Self {
            body: RequestBody::json(definition)?,
            result: None,
        })
    }
}

#[derive(Deserialize)]
struct Changed {
    #[serde(rename = "Changed")]
    changed: bool,
}

impl RavenCommand for IndexHasChangedCommand {
    type Result = bool;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/indexes/has-changed",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let changed: Changed = read(response, "the index has-changed result")?;
        self.result = Some(changed.changed);
        Ok(())
    }

    fn into_result(self) -> bool {
        take_result(self.result, "IndexHasChangedCommand")
    }
}
