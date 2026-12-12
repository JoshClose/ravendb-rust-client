//! Port of `Raven.Client/Documents/Operations/ETL/Elasticsearch/ElasticSearchEtlConfiguration.cs`
//! (with `ElasticSearchIndex`).
//!
//! Not ported: `GetDestination` and `UsingEncryptedCommunicationChannel` (they read the
//! connection string the server attaches with `Initialize`), `ToAuditJson` and the internal
//! `Compare`.

use super::ElasticSearchConnectionString;
use crate::documents::operations::etl::EtlType;
use crate::documents::operations::etl::configuration::etl_configuration;
use serde::{Deserialize, Serialize};

etl_configuration! {
    /// Port of `ElasticSearchEtlConfiguration`: ETL to Elasticsearch indexes.
    pub struct ElasticSearchEtlConfiguration {
        etl_type: EtlType::ElasticSearch,
        connection: ElasticSearchConnectionString,
        default_task_name: "ElasticSearch ETL to {}",
        /// Port of `ElasticIndexes`: the indexes the scripts load to.
        #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
        pub elastic_indexes: Vec<ElasticSearchIndex> = Vec::new(),
    }
}

impl ElasticSearchEtlConfiguration {
    fn validate_own(
        &self,
        _connection: Option<&ElasticSearchConnectionString>,
        _errors: &mut Vec<String>,
    ) {
    }
}

/// Port of `ElasticSearchIndex`: an index an Elasticsearch ETL task loads to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct ElasticSearchIndex {
    /// Port of `IndexName`.
    pub index_name: Option<String>,
    /// Port of `DocumentIdProperty`: the property holding the source document's id.
    pub document_id_property: Option<String>,
    /// Port of `InsertOnlyMode`: add documents without deleting the previous ones first.
    pub insert_only_mode: bool,
}

impl ElasticSearchIndex {
    /// The index `index_name`, whose `document_id_property` holds the source document's id.
    pub fn new(index_name: impl Into<String>, document_id_property: impl Into<String>) -> Self {
        Self {
            index_name: Some(index_name.into()),
            document_id_property: Some(document_id_property.into()),
            insert_only_mode: false,
        }
    }
}
