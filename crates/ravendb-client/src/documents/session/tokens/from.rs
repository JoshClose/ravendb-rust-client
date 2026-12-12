//! Port of `FromToken.cs`.

use crate::documents::indexes::escape_string;

/// Port of `FromToken`: `from 'Collection'` or `from index 'Name'`, with an optional alias.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct FromToken {
    pub(crate) collection_name: Option<String>,
    pub(crate) index_name: Option<String>,
    pub(crate) alias: Option<String>,
}

impl FromToken {
    /// Port of `FromToken.Create`.
    pub(crate) fn create(
        index_name: Option<String>,
        collection_name: Option<String>,
        alias: Option<String>,
    ) -> Self {
        Self {
            collection_name,
            index_name,
            alias,
        }
    }

    /// Port of `IsDynamic`: a collection query.
    pub(crate) fn is_dynamic(&self) -> bool {
        self.collection_name.is_some()
    }

    /// Port of `WriteTo`. C# throws `NotSupportedException` when neither name is set; the
    /// builder never creates such a token.
    pub(crate) fn write_to(&self, writer: &mut String) {
        if let Some(collection) = &self.collection_name {
            writer.push_str("from '");
            escape_string(writer, collection);
            writer.push('\'');
        } else {
            writer.push_str("from index '");
            writer.push_str(self.index_name.as_deref().unwrap_or_default());
            writer.push('\'');
        }
        if let Some(alias) = &self.alias {
            writer.push_str(" as ");
            writer.push_str(alias);
        }
    }
}
