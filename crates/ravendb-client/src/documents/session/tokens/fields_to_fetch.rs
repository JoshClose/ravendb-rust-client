//! Port of `FieldsToFetchToken.cs`.

use super::write_field;
use crate::exceptions::{Error, Result};

/// Port of `FieldsToFetchToken`: the projected fields of a `select`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FieldsToFetchToken {
    /// Port of `FieldsToFetch`; `None` items are written as `null`.
    pub(crate) fields_to_fetch: Vec<Option<String>>,
    /// Port of `Projections`.
    pub(crate) projections: Option<Vec<Option<String>>>,
    /// Port of `IsCustomFunction`.
    pub(crate) is_custom_function: bool,
    /// Port of `SourceAlias`.
    pub(crate) source_alias: Option<String>,
}

impl FieldsToFetchToken {
    /// Port of `FieldsToFetchToken.Create`.
    pub(crate) fn create(
        fields_to_fetch: Vec<Option<String>>,
        projections: Option<Vec<Option<String>>>,
        is_custom_function: bool,
        source_alias: Option<String>,
    ) -> Result<Self> {
        if fields_to_fetch.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'fieldsToFetch')",
            ));
        }
        if !is_custom_function
            && projections
                .as_ref()
                .is_some_and(|projections| projections.len() != fields_to_fetch.len())
        {
            return Err(Error::invalid_argument(
                "Length of projections must be the same as length of fields to fetch. (Parameter 'projections')",
            ));
        }
        Ok(Self {
            fields_to_fetch,
            projections,
            is_custom_function,
            source_alias,
        })
    }

    /// Port of `WriteTo`.
    pub(crate) fn write_to(&self, writer: &mut String) {
        for (i, field) in self.fields_to_fetch.iter().enumerate() {
            if i > 0 {
                writer.push_str(", ");
            }
            match field {
                None => writer.push_str("null"),
                Some(field) => write_field(writer, field),
            }
            if self.is_custom_function {
                continue;
            }
            let projection = self
                .projections
                .as_ref()
                .and_then(|projections| projections.get(i))
                .and_then(Option::as_deref);
            let Some(projection) = projection else {
                continue;
            };
            if field.as_deref() == Some(projection) {
                continue;
            }
            writer.push_str(" as ");
            writer.push_str(projection);
        }
    }
}
