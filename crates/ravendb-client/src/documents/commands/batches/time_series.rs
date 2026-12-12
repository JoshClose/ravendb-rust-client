//! Port of `Raven.Client/Documents/Commands/Batches/TimeSeriesBatchCommandData.cs`
//! (`TimeSeriesCommandData`, `TimeSeriesBatchCommandData`,
//! `IncrementalTimeSeriesBatchCommandData`) and the internal `CopyTimeSeriesCommandData.cs`.

use super::command_data::{CommandData, CommandType, require_not_blank, to_raw};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::time_series::{
    AppendOperation, DeleteOperation, IncrementOperation, TimeSeriesOperation,
};
use crate::exceptions::Result;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::value::RawValue;

/// What both time-series commands share (C#'s abstract `TimeSeriesCommandData`).
#[derive(Debug, Clone)]
struct TimeSeriesCommand {
    id: String,
    time_series: TimeSeriesOperation,
    from_etl: Option<bool>,
}

impl TimeSeriesCommand {
    fn new(document_id: String, name: String) -> Result<Self> {
        require_not_blank(&document_id, "documentId")?;
        require_not_blank(&name, "name")?;
        Ok(Self {
            id: document_id,
            time_series: TimeSeriesOperation::new(name),
            from_etl: None,
        })
    }

    fn to_json(&self, command_type: &'static str) -> Result<Box<RawValue>> {
        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct Json<'a> {
            id: &'a str,
            time_series: &'a TimeSeriesOperation,
            #[serde(rename = "Type")]
            command_type: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            from_etl: Option<bool>,
        }
        to_raw(&Json {
            id: &self.id,
            time_series: &self.time_series,
            command_type,
            from_etl: self.from_etl,
        })
    }
}

/// `TimeSeries`: appends entries to and deletes ranges from one time series of a document.
#[derive(Debug, Clone)]
pub struct TimeSeriesBatchCommandData(TimeSeriesCommand);

impl TimeSeriesBatchCommandData {
    /// Port of `TimeSeriesBatchCommandData(documentId, name, appends, deletes)`.
    pub fn new(
        document_id: impl Into<String>,
        name: impl Into<String>,
        appends: Vec<AppendOperation>,
        deletes: Vec<DeleteOperation>,
    ) -> Result<Self> {
        let mut command = TimeSeriesCommand::new(document_id.into(), name.into())?;
        for append in appends {
            command.time_series.append(append);
        }
        for delete in deletes {
            command.time_series.delete(delete);
        }
        Ok(Self(command))
    }

    /// Port of `TimeSeries`.
    pub fn time_series(&self) -> &TimeSeriesOperation {
        &self.0.time_series
    }

    /// The operation, for the session to add to a deferred command (C#'s
    /// `TimeSeries.Append` on the command found in `DeferredCommandsDictionary`).
    pub(crate) fn time_series_mut(&mut self) -> &mut TimeSeriesOperation {
        &mut self.0.time_series
    }
}

impl CommandData for TimeSeriesBatchCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.0.id)
    }

    fn name(&self) -> Option<&str> {
        Some(&self.0.time_series.name)
    }

    fn command_type(&self) -> CommandType {
        CommandType::TimeSeries
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        self.0.to_json("TimeSeries")
    }
}

/// `TimeSeriesWithIncrements`: increments an incremental time series (`INC:` names).
#[derive(Debug, Clone)]
pub struct IncrementalTimeSeriesBatchCommandData(TimeSeriesCommand);

impl IncrementalTimeSeriesBatchCommandData {
    /// Port of `IncrementalTimeSeriesBatchCommandData(documentId, name, increments)`.
    /// Increments at the same timestamp are summed; they must have as many values.
    pub fn new(
        document_id: impl Into<String>,
        name: impl Into<String>,
        increments: Vec<IncrementOperation>,
    ) -> Result<Self> {
        let mut command = TimeSeriesCommand::new(document_id.into(), name.into())?;
        for increment in increments {
            command.time_series.increment(increment)?;
        }
        Ok(Self(command))
    }

    /// Port of `TimeSeries`.
    pub fn time_series(&self) -> &TimeSeriesOperation {
        &self.0.time_series
    }

    /// The operation, for the session to add to a deferred command (C#'s
    /// `TimeSeries.Append` on the command found in `DeferredCommandsDictionary`).
    pub(crate) fn time_series_mut(&mut self) -> &mut TimeSeriesOperation {
        &mut self.0.time_series
    }
}

impl CommandData for IncrementalTimeSeriesBatchCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.0.id)
    }

    fn name(&self) -> Option<&str> {
        Some(&self.0.time_series.name)
    }

    fn command_type(&self) -> CommandType {
        CommandType::TimeSeriesWithIncrements
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        self.0.to_json("TimeSeriesWithIncrements")
    }
}

/// `TimeSeriesCopy` (internal in C#, where nothing sends it): copies a time series, or a range
/// of it, to another document or name.
#[derive(Debug, Clone)]
#[allow(dead_code)] // Internal and unused in C# too; checked against its fixture.
pub(crate) struct CopyTimeSeriesCommandData {
    id: String,
    name: String,
    destination_id: String,
    destination_name: String,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
}

#[allow(dead_code)] // Internal and unused in C# too; checked against its fixture.
impl CopyTimeSeriesCommandData {
    pub(crate) fn new(
        source_document_id: impl Into<String>,
        source_name: impl Into<String>,
        destination_document_id: impl Into<String>,
        destination_name: impl Into<String>,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
    ) -> Result<Self> {
        let command = Self {
            id: source_document_id.into(),
            name: source_name.into(),
            destination_id: destination_document_id.into(),
            destination_name: destination_name.into(),
            from,
            to,
        };
        require_not_blank(&command.id, "sourceDocumentId")?;
        require_not_blank(&command.name, "sourceName")?;
        require_not_blank(&command.destination_id, "destinationDocumentId")?;
        require_not_blank(&command.destination_name, "destinationName")?;
        Ok(command)
    }
}

impl CommandData for CopyTimeSeriesCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.id)
    }

    fn name(&self) -> Option<&str> {
        Some(&self.name)
    }

    fn command_type(&self) -> CommandType {
        CommandType::TimeSeriesCopy
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct Json<'a> {
            id: &'a str,
            name: &'a str,
            destination_id: &'a str,
            destination_name: &'a str,
            #[serde(rename = "Type")]
            command_type: &'static str,
            #[serde(with = "crate::serde::date_time::option")]
            from: Option<DateTime<Utc>>,
            #[serde(with = "crate::serde::date_time::option")]
            to: Option<DateTime<Utc>>,
        }
        to_raw(&Json {
            id: &self.id,
            name: &self.name,
            destination_id: &self.destination_id,
            destination_name: &self.destination_name,
            command_type: "TimeSeriesCopy",
            from: self.from,
            to: self.to,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        crate::serde::parse_date_time(text).unwrap()
    }

    #[test]
    fn writes_json_like_csharp() {
        let conventions = DocumentConventions::default();
        let command = TimeSeriesBatchCommandData::new(
            "users/1",
            "Heartrate",
            vec![
                AppendOperation::new(at("2024-01-01T00:00:01Z"), [61.0]),
                AppendOperation::new(at("2024-01-01T00:00:00.1234567Z"), [59.0, 60.5])
                    .with_tag("watches/fitbit"),
            ],
            vec![DeleteOperation::new(Some(at("2024-01-01T00:00:00Z")), None)],
        )
        .unwrap();
        assert_eq!(
            command.to_json(&conventions).unwrap().get(),
            r#"{"Id":"users/1","TimeSeries":{"Name":"Heartrate","Appends":[{"Timestamp":"2024-01-01T00:00:00.1230000Z","Values":[59.0,60.5],"Tag":"watches/fitbit"},{"Timestamp":"2024-01-01T00:00:01.0000000Z","Values":[61.0]}],"Deletes":[{"From":"2024-01-01T00:00:00.0000000Z","To":null}],"Increments":null},"Type":"TimeSeries"}"#
        );
        let command = IncrementalTimeSeriesBatchCommandData::new(
            "users/1",
            "INC:Downloads",
            vec![
                IncrementOperation::new(at("2024-01-01T00:00:00Z"), [1.0]),
                IncrementOperation::new(at("2024-01-01T00:00:00Z"), [2.0]),
            ],
        )
        .unwrap();
        assert_eq!(
            command.to_json(&conventions).unwrap().get(),
            r#"{"Id":"users/1","TimeSeries":{"Name":"INC:Downloads","Appends":null,"Deletes":null,"Increments":[{"Timestamp":"2024-01-01T00:00:00.0000000Z","Values":[3.0]}]},"Type":"TimeSeriesWithIncrements"}"#
        );
        let command = CopyTimeSeriesCommandData::new(
            "users/1",
            "Heartrate",
            "users/2",
            "Heartrate2",
            Some(at("2024-01-01T00:00:00Z")),
            None,
        )
        .unwrap();
        assert_eq!(
            command.to_json(&conventions).unwrap().get(),
            r#"{"Id":"users/1","Name":"Heartrate","DestinationId":"users/2","DestinationName":"Heartrate2","Type":"TimeSeriesCopy","From":"2024-01-01T00:00:00.0000000Z","To":null}"#
        );
        assert!(TimeSeriesBatchCommandData::new("users/1", "", vec![], vec![]).is_err());
    }
}
