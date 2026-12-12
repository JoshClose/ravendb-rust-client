//! The more-like-this methods of [`DocumentQuery`]: port of
//! `AsyncDocumentQuery.MoreLikeThis.cs` (with `DocumentQuery.MoreLikeThis.cs`, merged).

use super::DocumentQuery;
use crate::documents::queries::more_like_this::{
    MoreLikeThisBase, MoreLikeThisBuilder, MoreLikeThisSource,
};
use crate::exceptions::Error;

impl<'s, T, M> DocumentQuery<'s, T, M> {
    /// Port of `MoreLikeThis(Action<IMoreLikeThisBuilderForAsyncDocumentQuery<T>>)`:
    /// documents similar to a source document, picked by `builder` (the index needs the
    /// compared fields stored or with term vectors).
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// let similar = session
    ///     .query_index::<serde_json::Value>("Articles/ByBody")
    ///     .more_like_this(|b| {
    ///         b.using_document(|q| q.where_equals("id()", "articles/1"));
    ///     })
    ///     .as_projection::<serde_json::Value>()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn more_like_this(
        mut self,
        builder: impl FnOnce(&mut MoreLikeThisBuilder<'s, T, M>),
    ) -> Self {
        let mut b = MoreLikeThisBuilder::new();
        builder(&mut b);
        let MoreLikeThisBuilder { source, options } = b;
        let Some(source) = source else {
            self.inner_mut().fail(Error::invalid_argument(
                "The more-like-this builder needs a source document: call using_any_document, using_document or using_document_json",
            ));
            return self;
        };
        self.inner_mut().apply(|q| q.begin_more_like_this());
        if let Some(options) = &options {
            self.inner_mut()
                .apply(|q| q.more_like_this_options(options));
        }
        match source {
            MoreLikeThisSource::AnyDocument => {}
            MoreLikeThisSource::Document(json) => {
                self.inner_mut().apply(|q| q.more_like_this_document(&json));
            }
            MoreLikeThisSource::Query(predicate) => self = predicate(self),
        }
        self.inner_mut().end_more_like_this();
        self
    }

    /// Port of `MoreLikeThis(MoreLikeThisBase)`: a more-like-this clause on any document or
    /// on a JSON document.
    pub fn more_like_this_base(mut self, more_like_this: MoreLikeThisBase) -> Self {
        let inner = self.inner_mut();
        inner.apply(|q| q.begin_more_like_this());
        if let Some(options) = &more_like_this.options {
            inner.apply(|q| q.more_like_this_options(options));
        }
        if let Some(json) = &more_like_this.document_json {
            inner.apply(|q| q.more_like_this_document(json));
        }
        inner.end_more_like_this();
        self
    }
}
