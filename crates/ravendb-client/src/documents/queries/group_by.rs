//! Port of `Raven.Client/Documents/Queries/GroupBy.cs`.

use super::GroupByMethod;
use super::field_path::FieldPath;

/// Port of `GroupBy`: a `group by` field, possibly wrapped in a method such as `array()`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct GroupBy {
    /// Port of `Field`.
    pub field: String,
    /// Port of `Method`.
    pub method: GroupByMethod,
}

impl GroupBy {
    /// Port of `GroupBy.Field(fieldName)`.
    pub fn field(field: impl Into<FieldPath>) -> Self {
        Self {
            field: field.into().into_string(),
            method: GroupByMethod::None,
        }
    }

    /// Port of `GroupBy.Array(fieldName)`: one group per item of the array field.
    pub fn array(field: impl Into<FieldPath>) -> Self {
        Self {
            field: field.into().into_string(),
            method: GroupByMethod::Array,
        }
    }
}

impl<T: Into<FieldPath>> From<T> for GroupBy {
    fn from(field: T) -> Self {
        GroupBy::field(field)
    }
}
