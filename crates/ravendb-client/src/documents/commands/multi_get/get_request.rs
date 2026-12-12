//! Port of `Raven.Client/Documents/Commands/MultiGet/GetRequest.cs`.

use http::Method;
use serde_json::value::RawValue;

/// Port of `GetRequest`: one request of a [`MultiGetCommand`](super::MultiGetCommand), relative
/// to the database (`/docs`, `/queries`, …).
///
/// ```
/// use ravendb_client::documents::commands::multi_get::GetRequest;
///
/// let request = GetRequest::new("/docs").query("?&id=users%2F1");
/// assert_eq!(request.url_and_query(), "/docs?&id=users%2F1");
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct GetRequest {
    /// Port of `Url`: the path, relative to the database (`/docs`).
    pub url: String,
    /// Port of `Headers`, in insertion order. Names compare ignoring case; set them with
    /// [`header`](Self::header).
    pub headers: Vec<(String, String)>,
    /// Port of `Query`: the query string, usually starting with `?`.
    pub query: Option<String>,
    /// Port of `Method`: `None` means GET (C# sends `null`).
    pub method: Option<Method>,
    /// Port of `CanCacheAggressively` (default `true`).
    pub can_cache_aggressively: bool,
    /// Port of `Content`: the request body, as JSON (`None` sends `null`).
    pub content: Option<Box<RawValue>>,
}

impl GetRequest {
    /// A request for `url` (relative to the database), with no query, headers or body.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            headers: Vec::new(),
            query: None,
            method: None,
            can_cache_aggressively: true,
            content: None,
        }
    }

    /// Sets [`query`](Self::query).
    pub fn query(mut self, query: impl Into<String>) -> Self {
        self.query = Some(query.into());
        self
    }

    /// Sets [`method`](Self::method).
    pub fn method(mut self, method: Method) -> Self {
        self.method = Some(method);
        self
    }

    /// Sets a header, replacing one with the same name (ignoring case).
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.set_header(name.into(), value.into());
        self
    }

    /// Sets [`can_cache_aggressively`](Self::can_cache_aggressively).
    pub fn can_cache_aggressively(mut self, can_cache_aggressively: bool) -> Self {
        self.can_cache_aggressively = can_cache_aggressively;
        self
    }

    /// Sets [`content`](Self::content).
    pub fn content(mut self, content: Box<RawValue>) -> Self {
        self.content = Some(content);
        self
    }

    /// Port of `UrlAndQuery`: the URL followed by the query (adding the `?` if the query
    /// lacks it).
    pub fn url_and_query(&self) -> String {
        match &self.query {
            None => self.url.clone(),
            Some(query) if query.starts_with('?') => format!("{}{query}", self.url),
            Some(query) => format!("{}?{query}", self.url),
        }
    }

    /// The value of a header (the name compares ignoring case).
    pub fn header_value(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub(crate) fn set_header(&mut self, name: String, value: String) {
        match self
            .headers
            .iter_mut()
            .find(|(key, _)| key.eq_ignore_ascii_case(&name))
        {
            Some(entry) => entry.1 = value,
            None => self.headers.push((name, value)),
        }
    }

    pub(crate) fn remove_header(&mut self, name: &str) {
        self.headers
            .retain(|(key, _)| !key.eq_ignore_ascii_case(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_and_query_adds_the_question_mark_when_missing() {
        assert_eq!(GetRequest::new("/docs").url_and_query(), "/docs");
        assert_eq!(
            GetRequest::new("/docs").query("?id=a").url_and_query(),
            "/docs?id=a"
        );
        assert_eq!(
            GetRequest::new("/docs").query("id=a").url_and_query(),
            "/docs?id=a"
        );
    }

    #[test]
    fn headers_are_case_insensitive() {
        let mut request = GetRequest::new("/docs")
            .header("If-None-Match", "\"A\"")
            .header("if-none-match", "\"B\"");
        assert_eq!(request.headers.len(), 1);
        assert_eq!(request.header_value("IF-NONE-MATCH"), Some("\"B\""));
        request.remove_header("If-None-Match");
        assert!(request.headers.is_empty());
        assert!(request.can_cache_aggressively);
    }
}
