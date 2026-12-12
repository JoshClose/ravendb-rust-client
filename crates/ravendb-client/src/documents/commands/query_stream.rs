//! Port of `Raven.Client/Documents/Commands/QueryStreamCommand.cs`.

use super::stream::StreamResultResponse;
use crate::documents::queries::IndexQuery;
use crate::exceptions::Result;
use crate::http::{
    HttpCache, RavenCommand, RavenRequest, RavenResponse, RequestBody, ResponseDisposeHandling,
    ResponseType, ServerNode,
};
use crate::util::escape_data_string;

/// Port of `QueryStreamCommand`: `POST /databases/{db}/streams/queries` with the query as the
/// body (C#'s `WriteIndexQuery`), and the results read while they arrive. The query's
/// [`tag`](IndexQuery::tag), if any, goes in the `tag` query-string parameter (RavenDB 7.2).
/// The result is `None` when the server answers 404 (the index doesn't exist).
///
/// Use
/// [`AdvancedSessionOperations::stream_query`](crate::documents::session::AdvancedSessionOperations::stream_query)
/// to read the results.
///
/// ```
/// use ravendb_client::documents::commands::QueryStreamCommand;
/// use ravendb_client::documents::queries::IndexQuery;
///
/// let command = QueryStreamCommand::new(IndexQuery::new("from Users"));
/// ```
#[derive(Debug)]
pub struct QueryStreamCommand {
    index_query: IndexQuery,
    result: Option<StreamResultResponse>,
}

impl QueryStreamCommand {
    /// Port of `QueryStreamCommand(conventions, query)`.
    pub fn new(index_query: IndexQuery) -> Self {
        Self {
            index_query,
            result: None,
        }
    }
}

impl RavenCommand for QueryStreamCommand {
    type Result = Option<StreamResultResponse>;

    fn is_read_request(&self) -> bool {
        true
    }

    // See StreamCommand: C#'s `Empty` with a `ProcessResponse` override.
    fn response_type(&self) -> ResponseType {
        ResponseType::Raw
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/streams/queries", node.url, node.database);
        if let Some(tag) = self.index_query.tag.as_deref()
            && !tag.trim().is_empty()
        {
            url.push_str("?tag=");
            url.push_str(&escape_data_string(tag));
        }
        let mut request = RavenRequest::post(url);
        request.body = Some(RequestBody::json(&self.index_query)?);
        Ok(request)
    }

    async fn set_response_raw(&mut self, response: Option<RavenResponse>) -> Result<()> {
        self.result = response.map(StreamResultResponse::new);
        Ok(())
    }

    async fn process_response(
        &mut self,
        _cache: &HttpCache,
        response: RavenResponse,
        _url: &str,
    ) -> Result<ResponseDisposeHandling> {
        self.result = Some(StreamResultResponse::new(response));
        Ok(ResponseDisposeHandling::Manually)
    }

    fn into_result(self) -> Option<StreamResultResponse> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posts_the_index_query() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let query = IndexQuery::new("from Users where Name = $name")
            .with_parameter("name", "John")
            .unwrap();
        let command = QueryStreamCommand::new(query);
        let request = command.create_request(&node).unwrap();
        assert_eq!(request.method, http::Method::POST);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/streams/queries"
        );
        let Some(RequestBody::Json(body)) = &request.body else {
            panic!("expected a JSON body");
        };
        assert_eq!(
            std::str::from_utf8(body).unwrap(),
            r#"{"Query":"from Users where Name = $name","QueryParameters":{"name":"John"}}"#
        );
        assert!(command.is_read_request());
        assert_eq!(command.response_type(), ResponseType::Raw);
    }

    #[test]
    fn sends_the_tag_in_the_query_string() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let mut query = IndexQuery::new("from Users");
        query.tag = Some("daily report/1".to_owned());
        let request = QueryStreamCommand::new(query)
            .create_request(&node)
            .unwrap();
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/streams/queries?tag=daily%20report%2F1"
        );
        let mut query = IndexQuery::new("from Users");
        query.tag = Some("  ".to_owned());
        let request = QueryStreamCommand::new(query)
            .create_request(&node)
            .unwrap();
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/streams/queries"
        );
    }

    #[tokio::test]
    async fn a_404_leaves_no_result() {
        let mut command = QueryStreamCommand::new(IndexQuery::new("from index 'Missing'"));
        command.set_response_raw(None).await.unwrap();
        assert!(command.into_result().is_none());
    }
}
