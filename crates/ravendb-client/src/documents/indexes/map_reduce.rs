//! Port of `Raven.Client.Documents.Indexes.MapReduce`: `OutputReduceToCollectionReference.cs`.

use serde::{Deserialize, Serialize};

/// Port of `OutputReduceToCollectionReference`: a reference document the server writes for
/// [`IndexDefinition::pattern_for_output_reduce_to_collection_references`](super::IndexDefinition::pattern_for_output_reduce_to_collection_references),
/// listing the ids of the reduce output documents it points at. Load it as a document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OutputReduceToCollectionReference {
    /// Port of `Id`.
    #[serde(default)]
    pub id: Option<String>,
    /// Port of `ReduceOutputs`: the ids of the output documents.
    #[serde(default)]
    pub reduce_outputs: Option<Vec<String>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_reference_document() {
        let reference: OutputReduceToCollectionReference = serde_json::from_str(
            r#"{"Id":"reports/1","ReduceOutputs":["DailyTotals/1/1","DailyTotals/1/2"],"@metadata":{}}"#,
        )
        .unwrap();
        assert_eq!(reference.id.as_deref(), Some("reports/1"));
        assert_eq!(reference.reduce_outputs.unwrap().len(), 2);
    }
}
