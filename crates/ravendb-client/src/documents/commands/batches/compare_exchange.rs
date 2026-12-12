//! Port of `Raven.Client/Documents/Commands/Batches/PutCompareExchangeCommandData.cs` and
//! `DeleteCompareExchangeCommandData.cs`. Compare-exchange commands are accepted only in
//! cluster-wide batches.

use super::command_data::{CommandData, CommandType, document_to_raw, to_raw};
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::Result;
use serde::Serialize;
use serde_json::value::RawValue;

/// `CompareExchangePUT`: stores a compare-exchange value if its index matches (0 creates).
///
/// The document is sent as given. The session wraps values as `{"Object": value}`, which is
/// what compare-exchange operations read back.
#[derive(Debug, Clone)]
pub struct PutCompareExchangeCommandData {
    key: String,
    document: Box<RawValue>,
    index: i64,
}

impl PutCompareExchangeCommandData {
    /// Port of `PutCompareExchangeCommandData(key, value, index)`.
    pub fn new<T: Serialize + ?Sized>(
        key: impl Into<String>,
        value: &T,
        index: i64,
    ) -> Result<Self> {
        Ok(Self {
            key: key.into(),
            document: document_to_raw(value, "the compare exchange value")?,
            index,
        })
    }

    /// Port of `Index`.
    pub fn index(&self) -> i64 {
        self.index
    }
}

impl CommandData for PutCompareExchangeCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.key)
    }

    fn command_type(&self) -> CommandType {
        CommandType::CompareExchangePut
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct Json<'a> {
            id: &'a str,
            document: &'a RawValue,
            index: i64,
            #[serde(rename = "Type")]
            command_type: &'static str,
        }
        to_raw(&Json {
            id: &self.key,
            document: &self.document,
            index: self.index,
            command_type: "CompareExchangePUT",
        })
    }
}

/// `CompareExchangeDELETE`: deletes a compare-exchange value if its index matches.
#[derive(Debug, Clone)]
pub struct DeleteCompareExchangeCommandData {
    key: String,
    index: i64,
}

impl DeleteCompareExchangeCommandData {
    /// Port of `DeleteCompareExchangeCommandData(key, index)`.
    pub fn new(key: impl Into<String>, index: i64) -> Self {
        Self {
            key: key.into(),
            index,
        }
    }

    /// Port of `Index`.
    pub fn index(&self) -> i64 {
        self.index
    }
}

impl CommandData for DeleteCompareExchangeCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.key)
    }

    fn command_type(&self) -> CommandType {
        CommandType::CompareExchangeDelete
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct Json<'a> {
            id: &'a str,
            index: i64,
            #[serde(rename = "Type")]
            command_type: &'static str,
        }
        to_raw(&Json {
            id: &self.key,
            index: self.index,
            command_type: "CompareExchangeDELETE",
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
        assert_eq!(
            PutCompareExchangeCommandData::new("emails/a@b.c", &json!({"Object": "users/1"}), 0)
                .unwrap()
                .to_json(&conventions)
                .unwrap()
                .get(),
            r#"{"Id":"emails/a@b.c","Document":{"Object":"users/1"},"Index":0,"Type":"CompareExchangePUT"}"#
        );
        assert_eq!(
            DeleteCompareExchangeCommandData::new("emails/a@b.c", 5)
                .to_json(&conventions)
                .unwrap()
                .get(),
            r#"{"Id":"emails/a@b.c","Index":5,"Type":"CompareExchangeDELETE"}"#
        );
    }
}
