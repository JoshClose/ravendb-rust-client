//! The session's query entry points: port of `AsyncDocumentSession.Query*` (`Query<T>`,
//! `Query<T, TIndexCreator>`), `AsyncDocumentSession.AsyncDocumentQuery<T>` and
//! `AsyncDocumentSession.AsyncRawQuery<T>`.

use super::abstract_document_query::AbstractDocumentQuery;
use super::document::{Document, entity_type_of};
use super::{AdvancedSessionOperations, DocumentQuery, DocumentSession, RawDocumentQuery};
use crate::constants::documents::collections::ALL_DOCUMENTS_COLLECTION;
use crate::documents::indexes::IndexCreationTask;
use crate::exceptions::{Error, Result};

impl AdvancedSessionOperations {
    /// Port of `ProcessQueryParameters`: the index or collection a query reads.
    fn process_query_parameters<T: Document>(
        &self,
        index_name: Option<&str>,
        collection_name: Option<&str>,
    ) -> Result<(Option<String>, Option<String>)> {
        let index_name = index_name.filter(|name| !name.trim().is_empty());
        let collection_name = collection_name.filter(|name| !name.trim().is_empty());
        match (index_name, collection_name) {
            (Some(_), Some(_)) => Err(Error::invalid_operation(
                "Parameters 'indexName' and 'collectionName' are mutually exclusive. Please specify only one of them.",
            )),
            (Some(index), None) => Ok((Some(index.to_owned()), None)),
            (None, Some(collection)) => Ok((None, Some(collection.to_owned()))),
            (None, None) => {
                let collection = self
                    .conventions
                    .collection_name(&entity_type_of::<T>())?
                    .unwrap_or_else(|| ALL_DOCUMENTS_COLLECTION.to_owned());
                Ok((None, Some(collection)))
            }
        }
    }

    /// Port of `AsyncDocumentQuery<T>(indexName, collectionName, isMapReduce)`: a query
    /// on an index or a collection (by default `T`'s collection). Setting both names fails
    /// when the query runs.
    pub fn document_query<T: Document>(
        &mut self,
        index_name: Option<&str>,
        collection_name: Option<&str>,
        is_map_reduce: bool,
    ) -> DocumentQuery<'_, T> {
        let names = self.process_query_parameters::<T>(index_name, collection_name);
        let (index, collection, error) = match names {
            Ok((index, collection)) => (index, collection, None),
            Err(error) => (None, Some(ALL_DOCUMENTS_COLLECTION.to_owned()), Some(error)),
        };
        let mut inner = AbstractDocumentQuery::new(
            self,
            index,
            collection,
            is_map_reduce,
            T::DESCRIPTOR.identity_property,
        );
        if let Some(error) = error {
            inner.fail(error);
        }
        DocumentQuery::from_inner(inner)
    }

    /// Port of `AsyncRawQuery<T>(query)`: a query given as RQL text.
    pub fn raw_query<T: Document>(&mut self, query: impl Into<String>) -> RawDocumentQuery<'_, T> {
        let inner =
            AbstractDocumentQuery::new(self, None, None, false, T::DESCRIPTOR.identity_property);
        RawDocumentQuery::new(inner, query.into())
    }
}

impl DocumentSession {
    /// Port of `Query<T>()`: a query on `T`'s collection (`from 'Users'`).
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// # #[derive(serde::Serialize, serde::Deserialize, Document)]
    /// # struct User { id: Option<String>, name: String }
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// let johns: Vec<Doc<User>> = session.query::<User>().where_equals("name", "John").await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn query<T: Document>(&mut self) -> DocumentQuery<'_, T> {
        self.advanced.document_query::<T>(None, None, false)
    }

    /// Port of `Query<T>(indexName)`: a query on the index `index_name`.
    pub fn query_index<T: Document>(
        &mut self,
        index_name: impl AsRef<str>,
    ) -> DocumentQuery<'_, T> {
        self.advanced
            .document_query::<T>(Some(index_name.as_ref()), None, false)
    }

    /// Port of `Query<T, TIndexCreator>()`: a query on the index an index creation task
    /// defines.
    pub fn query_index_type<I, T>(&mut self) -> DocumentQuery<'_, T>
    where
        I: IndexCreationTask + Default,
        T: Document,
    {
        let index = I::default();
        let name = index.index_name();
        self.advanced
            .document_query::<T>(Some(&name), None, index.is_map_reduce())
    }

    /// Port of `Query<T>(collectionName: …)`: a query on the collection `collection_name`.
    pub fn query_collection<T: Document>(
        &mut self,
        collection_name: impl AsRef<str>,
    ) -> DocumentQuery<'_, T> {
        self.advanced
            .document_query::<T>(None, Some(collection_name.as_ref()), false)
    }

    /// Port of `Advanced.AsyncRawQuery<T>(query)`: a query given as RQL text.
    pub fn raw_query<T: Document>(&mut self, query: impl Into<String>) -> RawDocumentQuery<'_, T> {
        self.advanced.raw_query::<T>(query)
    }
}
