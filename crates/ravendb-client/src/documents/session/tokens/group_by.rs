//! Ports of `GroupByToken.cs`, `GroupByKeyToken.cs`, `GroupBySumToken.cs` and
//! `GroupByCountToken.cs`.

use super::write_field;
use crate::documents::queries::GroupByMethod;

/// Port of `GroupByToken`: a field of `group by`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GroupByToken {
    pub(crate) field_name: String,
    pub(crate) method: GroupByMethod,
}

impl GroupByToken {
    pub(crate) fn create(field_name: String, method: GroupByMethod) -> Self {
        Self { field_name, method }
    }

    pub(crate) fn write_to(&self, writer: &mut String) {
        if self.method == GroupByMethod::Array {
            writer.push_str("Array(");
        }
        write_field(writer, &self.field_name);
        if self.method == GroupByMethod::Array {
            writer.push(')');
        }
    }
}

/// Port of `GroupByKeyToken`: `select key()` or a group-by field, with its projected name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GroupByKeyToken {
    pub(crate) field_name: Option<String>,
    pub(crate) projected_name: Option<String>,
}

impl GroupByKeyToken {
    pub(crate) fn create(field_name: Option<String>, projected_name: Option<String>) -> Self {
        Self {
            field_name,
            projected_name,
        }
    }

    pub(crate) fn write_to(&self, writer: &mut String) {
        write_field(writer, self.field_name.as_deref().unwrap_or("key()"));
        let Some(projected) = &self.projected_name else {
            return;
        };
        if Some(projected) == self.field_name.as_ref() {
            return;
        }
        writer.push_str(" as '");
        writer.push_str(projected);
        writer.push('\'');
    }
}

/// Port of `GroupBySumToken`: `sum(field)[ as name]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GroupBySumToken {
    pub(crate) field_name: String,
    pub(crate) projected_name: Option<String>,
}

impl GroupBySumToken {
    pub(crate) fn create(field_name: String, projected_name: Option<String>) -> Self {
        Self {
            field_name,
            projected_name,
        }
    }

    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str("sum(");
        writer.push_str(&self.field_name);
        writer.push(')');
        if let Some(projected) = &self.projected_name {
            writer.push_str(" as ");
            writer.push_str(projected);
        }
    }
}

/// Port of `GroupByCountToken`: `count()[ as name]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GroupByCountToken {
    pub(crate) field_name: Option<String>,
}

impl GroupByCountToken {
    pub(crate) fn create(field_name: Option<String>) -> Self {
        Self { field_name }
    }

    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str("count()");
        if let Some(field) = &self.field_name {
            writer.push_str(" as ");
            writer.push_str(field);
        }
    }
}
