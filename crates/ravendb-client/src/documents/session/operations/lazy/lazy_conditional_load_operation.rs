//! Port of `Raven.Client/Documents/Session/Operations/Lazy/LazyConditionalLoadOperation.cs`.

use super::{LazyOperation, LazySlot};
use crate::constants::headers;
use crate::documents::commands::ConditionalGetResult;
use crate::documents::commands::multi_get::{GetRequest, GetResponse};
use crate::documents::session::document::Document;
use crate::documents::session::{AdvancedSessionOperations, ConditionalLoadResult};
use crate::exceptions::Result;
use crate::util::escape_data_string;
use http::StatusCode;
use std::sync::Arc;

/// Port of `LazyConditionalLoadOperation<T>`.
pub(crate) struct LazyConditionalLoadOperation<T> {
    id: String,
    change_vector: String,
    slot: Arc<LazySlot<ConditionalLoadResult<T>>>,
    requires_retry: bool,
}

impl<T> LazyConditionalLoadOperation<T> {
    pub(crate) fn new(
        id: String,
        change_vector: String,
        slot: Arc<LazySlot<ConditionalLoadResult<T>>>,
    ) -> Self {
        Self {
            id,
            change_vector,
            slot,
            requires_retry: false,
        }
    }

    fn set(
        &self,
        entity: Option<crate::documents::session::Doc<T>>,
        change_vector: Option<String>,
    ) {
        self.slot.set(ConditionalLoadResult {
            entity,
            change_vector,
        });
    }
}

impl<T: Document> LazyOperation for LazyConditionalLoadOperation<T> {
    fn create_request(
        &mut self,
        _session: &mut AdvancedSessionOperations,
    ) -> Result<Option<GetRequest>> {
        Ok(Some(
            GetRequest::new("/docs")
                .method(http::Method::GET)
                .query(format!("?id={}", escape_data_string(&self.id)))
                .header(
                    headers::IF_NONE_MATCH,
                    format!("\"{}\"", self.change_vector),
                ),
        ))
    }

    fn handle_response(
        &mut self,
        session: &mut AdvancedSessionOperations,
        response: &GetResponse,
    ) -> Result<()> {
        if response.force_retry {
            self.requires_retry = true;
            return Ok(());
        }
        self.requires_retry = false;
        match response.status_code {
            // Not modified: the caller's copy is current.
            StatusCode::NOT_MODIFIED => {
                self.set(None, Some(self.change_vector.clone()));
                return Ok(());
            }
            StatusCode::NOT_FOUND => {
                session.register_missing(&self.id);
                self.set(None, None);
                return Ok(());
            }
            _ => {}
        }
        let result: Option<ConditionalGetResult> = response.result_as()?;
        let document = result
            .and_then(|result| result.results.into_iter().next())
            .filter(|document| !document.is_null());
        let Some(document) = document else {
            session.register_missing(&self.id);
            self.set(None, None);
            return Ok(());
        };
        let change_vector = response.header(headers::ETAG).map(str::to_owned);
        let entity = session.track_entity(document, false)?;
        self.set(Some(entity), change_vector);
        Ok(())
    }

    fn requires_retry(&self) -> bool {
        self.requires_retry
    }
}
