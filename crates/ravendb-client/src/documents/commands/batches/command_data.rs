//! Port of `Raven.Client/Documents/Commands/Batches/ICommandData.cs` (`ICommandData` and
//! `CommandType`).

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::fmt;

/// One command of a batch (C#'s `ICommandData`), sent with
/// [`SingleNodeBatchCommand`](super::SingleNodeBatchCommand).
///
/// The crate implements it for every command type of `Raven.Client.Documents.Commands.Batches`
/// ([`PutCommandData`](super::PutCommandData), [`DeleteCommandData`](super::DeleteCommandData),
/// [`PatchCommandData`](super::PatchCommandData), …). Custom implementations write whatever
/// JSON object the server's `bulk_docs` endpoint accepts.
pub trait CommandData: fmt::Debug + Send + Sync {
    /// Port of `Id`: the document id (or compare-exchange key) the command applies to.
    /// `None` for commands without one ([`BatchPatchCommandData`](super::BatchPatchCommandData),
    /// where C# throws `NotSupportedException`).
    fn id(&self) -> Option<&str>;

    /// Port of `Name`: the attachment, counter or time-series name, if any.
    fn name(&self) -> Option<&str> {
        None
    }

    /// Port of `ChangeVector`: the expected change vector, if any.
    fn change_vector(&self) -> Option<&str> {
        None
    }

    /// Port of `Type`.
    fn command_type(&self) -> CommandType;

    /// Port of `ToJson`: the command as the JSON object `bulk_docs` expects, with the
    /// properties in the order C# writes them.
    fn to_json(&self, conventions: &DocumentConventions) -> Result<Box<RawValue>>;

    /// The attachment content sent after the commands in a multipart request; only
    /// [`PutAttachmentCommandData`](super::PutAttachmentCommandData) has one.
    fn attachment_content(&self) -> Option<&Bytes> {
        None
    }
}

/// Port of `CommandType`: the kind of a batch command, as the server names it in requests
/// and in batch results.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum CommandType {
    /// `None`.
    None,
    /// `PUT`: store a document.
    Put,
    /// `PATCH`: patch a document with a script.
    Patch,
    /// `DELETE`: delete a document (or every document with an id prefix).
    Delete,
    /// `AttachmentPUT`.
    AttachmentPut,
    /// `AttachmentDELETE`.
    AttachmentDelete,
    /// `AttachmentMOVE`.
    AttachmentMove,
    /// `AttachmentCOPY`.
    AttachmentCopy,
    /// `CompareExchangePUT`.
    CompareExchangePut,
    /// `CompareExchangeDELETE`.
    CompareExchangeDelete,
    /// `ForceRevisionCreation`.
    ForceRevisionCreation,
    /// `Counters`.
    Counters,
    /// `TimeSeries`.
    TimeSeries,
    /// `TimeSeriesWithIncrements`.
    TimeSeriesWithIncrements,
    /// `TimeSeriesBulkInsert`.
    TimeSeriesBulkInsert,
    /// `TimeSeriesCopy`.
    TimeSeriesCopy,
    /// `BatchPATCH`: patch several documents with one script.
    BatchPatch,
    /// `JsonPatch`.
    JsonPatch,
    /// `ClientAnyCommand` (used by the session).
    ClientAnyCommand,
    /// `ClientModifyDocumentCommand` (used by the session).
    ClientModifyDocumentCommand,
    /// `HeartBeat`.
    HeartBeat,
    /// `BatchTrackChanges`: the change vectors of the documents a session tracks, checked by
    /// the server (used by the session).
    BatchTrackChanges,
    /// A type this client version doesn't know.
    Unknown(String),
}

impl CommandType {
    /// The wire name, such as `PUT` or `AttachmentPUT`.
    pub fn as_str(&self) -> &str {
        match self {
            CommandType::None => "None",
            CommandType::Put => "PUT",
            CommandType::Patch => "PATCH",
            CommandType::Delete => "DELETE",
            CommandType::AttachmentPut => "AttachmentPUT",
            CommandType::AttachmentDelete => "AttachmentDELETE",
            CommandType::AttachmentMove => "AttachmentMOVE",
            CommandType::AttachmentCopy => "AttachmentCOPY",
            CommandType::CompareExchangePut => "CompareExchangePUT",
            CommandType::CompareExchangeDelete => "CompareExchangeDELETE",
            CommandType::ForceRevisionCreation => "ForceRevisionCreation",
            CommandType::Counters => "Counters",
            CommandType::TimeSeries => "TimeSeries",
            CommandType::TimeSeriesWithIncrements => "TimeSeriesWithIncrements",
            CommandType::TimeSeriesBulkInsert => "TimeSeriesBulkInsert",
            CommandType::TimeSeriesCopy => "TimeSeriesCopy",
            CommandType::BatchPatch => "BatchPATCH",
            CommandType::JsonPatch => "JsonPatch",
            CommandType::ClientAnyCommand => "ClientAnyCommand",
            CommandType::ClientModifyDocumentCommand => "ClientModifyDocumentCommand",
            CommandType::HeartBeat => "HeartBeat",
            CommandType::BatchTrackChanges => "BatchTrackChanges",
            CommandType::Unknown(value) => value,
        }
    }
}

impl From<String> for CommandType {
    fn from(value: String) -> Self {
        match value.as_str() {
            "None" => CommandType::None,
            "PUT" => CommandType::Put,
            "PATCH" => CommandType::Patch,
            "DELETE" => CommandType::Delete,
            "AttachmentPUT" => CommandType::AttachmentPut,
            "AttachmentDELETE" => CommandType::AttachmentDelete,
            "AttachmentMOVE" => CommandType::AttachmentMove,
            "AttachmentCOPY" => CommandType::AttachmentCopy,
            "CompareExchangePUT" => CommandType::CompareExchangePut,
            "CompareExchangeDELETE" => CommandType::CompareExchangeDelete,
            "ForceRevisionCreation" => CommandType::ForceRevisionCreation,
            "Counters" => CommandType::Counters,
            "TimeSeries" => CommandType::TimeSeries,
            "TimeSeriesWithIncrements" => CommandType::TimeSeriesWithIncrements,
            "TimeSeriesBulkInsert" => CommandType::TimeSeriesBulkInsert,
            "TimeSeriesCopy" => CommandType::TimeSeriesCopy,
            "BatchPATCH" => CommandType::BatchPatch,
            "JsonPatch" => CommandType::JsonPatch,
            "ClientAnyCommand" => CommandType::ClientAnyCommand,
            "ClientModifyDocumentCommand" => CommandType::ClientModifyDocumentCommand,
            "HeartBeat" => CommandType::HeartBeat,
            "BatchTrackChanges" => CommandType::BatchTrackChanges,
            _ => CommandType::Unknown(value),
        }
    }
}

impl From<CommandType> for String {
    fn from(value: CommandType) -> Self {
        value.as_str().to_owned()
    }
}

impl fmt::Display for CommandType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Serializes a command's private JSON shape.
pub(crate) fn to_raw<T: Serialize>(value: &T) -> Result<Box<RawValue>> {
    serde_json::value::to_raw_value(value).map_err(|e| Error::serialization("the command", e))
}

/// Serializes a document or value given by the caller, keeping its property order.
pub(crate) fn document_to_raw<T: Serialize + ?Sized>(
    value: &T,
    what: &str,
) -> Result<Box<RawValue>> {
    serde_json::value::to_raw_value(value).map_err(|e| Error::serialization(what, e))
}

/// Port of the `ArgumentNullException` checks on ids and names
/// (`string.IsNullOrWhiteSpace`).
pub(crate) fn require_not_blank(value: &str, name: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(Error::invalid_argument(format!(
            "Value cannot be null. (Parameter '{name}')"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_types_round_trip_their_wire_names() {
        for name in [
            "PUT",
            "PATCH",
            "DELETE",
            "AttachmentPUT",
            "AttachmentDELETE",
            "AttachmentMOVE",
            "AttachmentCOPY",
            "CompareExchangePUT",
            "CompareExchangeDELETE",
            "ForceRevisionCreation",
            "Counters",
            "TimeSeries",
            "TimeSeriesWithIncrements",
            "TimeSeriesBulkInsert",
            "TimeSeriesCopy",
            "BatchPATCH",
            "JsonPatch",
            "BatchTrackChanges",
        ] {
            let parsed: CommandType = serde_json::from_str(&format!("\"{name}\"")).unwrap();
            assert!(!matches!(parsed, CommandType::Unknown(_)), "{name}");
            assert_eq!(parsed.to_string(), name);
        }
        assert_eq!(
            CommandType::from("Future".to_owned()),
            CommandType::Unknown("Future".to_owned())
        );
    }
}
