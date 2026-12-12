//! Port of `Raven.Client/Documents/Session/Operations/StreamOperation.cs`: `StreamOperation`
//! (building the stream requests) and `YieldStreamResults` (reading the results while the
//! response arrives).
//!
//! C# reads the body with its streaming JSON parser (`UnmanagedJsonParser`) and builds one
//! blittable object per result. Here [`JsonStreamReader`] splits the body into JSON values as
//! the chunks arrive, holding only the value being read (plus the rest of the last chunk),
//! and each result is parsed with serde. The body is never buffered as a whole.
//!
//! The response is an object: `{"Results":[…]}` for document streams, and
//! `{"ResultEtag":…,"IsStale":…,"IndexName":…,"TotalResults":…,"IndexTimestamp":…,"Results":[…]}`
//! for query streams. C# requires exactly these properties in this order; this reader keeps
//! the ones it knows wherever they are and skips others, so a newer server that adds a
//! property doesn't break it. An `Error` property, before or after the results, fails the
//! stream with the server's message.
//!
//! A time-series query result is read as a whole, its entries included; C#'s
//! `SetResultForTimeSeries` and `TimeSeriesStreamEnumerator` stream the entries of each result
//! one by one. `TimeSeriesStreamOperation` (streaming one document's time series) isn't
//! ported.

use crate::documents::commands::{QueryStreamCommand, StreamCommand, StreamResultResponse};
use crate::documents::queries::IndexQuery;
use crate::documents::session::AdvancedSessionOperations;
use crate::documents::session::stream_query_statistics::StreamQueryStatistics;
use crate::exceptions::{Error, Result};
use crate::util::escape_data_string;
use bytes::{Buf, Bytes, BytesMut};
use futures_util::stream::BoxStream;
use futures_util::{Stream, StreamExt};
use http::StatusCode;
use serde_json::{Map, Value};
use std::fmt::Write;

/// Port of `StreamOperation`.
#[derive(Debug, Default)]
pub(crate) struct StreamOperation {
    is_query_stream: bool,
}

impl StreamOperation {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Port of `CreateRequest(IndexQuery)`: counts as a session request.
    pub(crate) fn create_query_request(
        &mut self,
        session: &mut AdvancedSessionOperations,
        query: IndexQuery,
    ) -> Result<QueryStreamCommand> {
        self.is_query_stream = true;
        if query.wait_for_non_stale_results {
            return Err(Error::not_supported(
                "Since Stream() does not wait for indexing (by design), streaming query with WaitForNonStaleResults is not supported.",
            ));
        }
        session.increment_request_count()?;
        Ok(QueryStreamCommand::new(query))
    }

    /// Port of `CreateRequest(startsWith, matches, start, pageSize, exclude, startAfter)`.
    /// Unlike query streams, it doesn't count as a session request (as in C#).
    pub(crate) fn create_request(
        starts_with: Option<&str>,
        matches: Option<&str>,
        start: i32,
        page_size: i32,
        exclude: Option<&str>,
        start_after: Option<&str>,
    ) -> StreamCommand {
        create_stream_command(
            starts_with,
            matches,
            start,
            page_size,
            exclude,
            start_after,
            None,
        )
    }

    /// Port of `EnsureIsAcceptable`: a query stream without a response (a 404) means the
    /// index doesn't exist.
    ///
    /// C# throws only when it knows the index name and fails later with a
    /// `NullReferenceException` otherwise; here both report [`Error::IndexDoesNotExist`],
    /// with the Node.js client's message when the name is unknown.
    pub(crate) fn ensure_is_acceptable(
        index_name: Option<&str>,
        result: Option<StreamResultResponse>,
    ) -> Result<StreamResultResponse> {
        result.ok_or_else(|| Error::IndexDoesNotExist {
            message: match index_name {
                Some(index_name) => format!("There is no index with '{index_name}' name."),
                None => "The index does not exists, failed to stream results.".to_owned(),
            },
        })
    }

    /// Port of `SetResultAsync`: reads the start of the response (and the query statistics
    /// of a query stream) and returns the reader of the results.
    pub(crate) async fn set_result(
        &self,
        response: StreamResultResponse,
    ) -> Result<YieldStreamResults> {
        YieldStreamResults::initialize(response, self.is_query_stream).await
    }
}

/// Port of `CreateStreamCommand`: `streams/docs?` plus the given parameters, each followed by
/// `&`, as C# builds it.
pub(crate) fn create_stream_command(
    starts_with: Option<&str>,
    matches: Option<&str>,
    start: i32,
    page_size: i32,
    exclude: Option<&str>,
    start_after: Option<&str>,
    format: Option<&str>,
) -> StreamCommand {
    let mut url = String::from("streams/docs?");
    let parameters = [
        ("startsWith", starts_with),
        ("matches", matches),
        ("exclude", exclude),
        ("startAfter", start_after),
        ("format", format),
    ];
    for (name, value) in parameters {
        if let Some(value) = value {
            let _ = write!(url, "{name}={}&", escape_data_string(value));
        }
    }
    if start != 0 {
        let _ = write!(url, "start={start}&");
    }
    if page_size != i32::MAX {
        let _ = write!(url, "pageSize={page_size}&");
    }
    StreamCommand::new(url)
}

/// Port of `YieldStreamResults`: the results of a stream response, read one at a time.
pub(crate) struct YieldStreamResults {
    reader: JsonStreamReader,
    status: StatusCode,
    statistics: Option<StreamQueryStatistics>,
    first_result: bool,
    done: bool,
}

impl YieldStreamResults {
    /// Port of `InitializeAsync` (with `HandleStreamQueryStats`): reads up to the start of
    /// the `Results` array.
    async fn initialize(response: StreamResultResponse, is_query_stream: bool) -> Result<Self> {
        let status = response.status;
        Self::initialize_body(response.into_stream(), status, is_query_stream).await
    }

    async fn initialize_body(
        body: impl Stream<Item = Result<Bytes>> + Send + 'static,
        status: StatusCode,
        is_query_stream: bool,
    ) -> Result<Self> {
        let mut reader = JsonStreamReader::new(body);
        reader.expect(b'{').await?;
        let mut properties = Map::new();
        loop {
            let name = reader.read_property_name().await?;
            reader.expect(b':').await?;
            if name == "Results" {
                reader.expect(b'[').await?;
                break;
            }
            let value = reader.read_parsed_value().await?;
            if name == "Error" {
                return Err(stream_error(value, status));
            }
            properties.insert(name, value);
            reader.expect(b',').await?;
        }
        let statistics = if is_query_stream {
            Some(
                serde_json::from_value(Value::Object(properties))
                    .map_err(|e| Error::deserialization("the stream query statistics", e))?,
            )
        } else {
            None
        };
        Ok(Self {
            reader,
            status,
            statistics,
            first_result: true,
            done: false,
        })
    }

    /// The query statistics, read before the first result (query streams only).
    pub(crate) fn statistics(&self) -> Option<&StreamQueryStatistics> {
        self.statistics.as_ref()
    }

    /// Port of `MoveNextAsync`: the next result, or `None` after the last one.
    pub(crate) async fn next(&mut self) -> Result<Option<Value>> {
        if self.done {
            return Ok(None);
        }
        match self.reader.peek().await? {
            Some(b']') => {
                self.reader.advance(1);
                self.finish().await?;
                self.done = true;
                return Ok(None);
            }
            Some(b',') if !self.first_result => self.reader.advance(1),
            Some(_) if self.first_result => {}
            found => {
                return Err(invalid_json(format!(
                    "expected ',' or ']' in the results, found {}",
                    describe(found)
                )));
            }
        }
        self.first_result = false;
        self.reader.read_parsed_value().await.map(Some)
    }

    /// After the results: C# expects the end of the object. Properties written after the
    /// results are skipped, except `Error`.
    async fn finish(&mut self) -> Result<()> {
        loop {
            match self.reader.peek().await? {
                Some(b'}') => {
                    self.reader.advance(1);
                    return Ok(());
                }
                Some(b',') => {
                    self.reader.advance(1);
                    let name = self.reader.read_property_name().await?;
                    self.reader.expect(b':').await?;
                    let value = self.reader.read_parsed_value().await?;
                    if name == "Error" {
                        return Err(stream_error(value, self.status));
                    }
                }
                found => {
                    return Err(invalid_json(format!(
                        "expected '}}' after the results, found {}",
                        describe(found)
                    )));
                }
            }
        }
    }

    /// The results as a stream; it ends after the first error.
    pub(crate) fn into_stream(self) -> impl Stream<Item = Result<Value>> + Send + 'static {
        futures_util::stream::try_unfold(self, |mut results| async move {
            Ok(results.next().await?.map(|value| (value, results)))
        })
    }
}

#[cfg(test)]
impl YieldStreamResults {
    /// The results of a document stream whose body is `body`.
    pub(crate) async fn for_test(body: &'static [u8]) -> Self {
        let chunks = futures_util::stream::iter([Ok(Bytes::from_static(body))]);
        Self::initialize_body(chunks, StatusCode::OK, false)
            .await
            .unwrap()
    }
}

/// The error of an `Error` property in a stream response.
fn stream_error(value: Value, status: StatusCode) -> Error {
    let message = match value {
        Value::String(message) => message,
        other => other.to_string(),
    };
    Error::Server {
        type_name: String::new(),
        message,
        status,
    }
}

/// Port of `UnmanagedJsonParserHelper.ThrowInvalidJson`.
fn invalid_json(details: String) -> Error {
    Error::InvalidData {
        message: format!("Invalid JSON in the stream response: {details}"),
        source: None,
    }
}

fn unexpected_end() -> Error {
    invalid_json("the response ended unexpectedly".to_owned())
}

fn describe(byte: Option<u8>) -> String {
    match byte {
        Some(byte) if byte.is_ascii_graphic() => format!("'{}'", byte as char),
        Some(byte) => format!("byte 0x{byte:02x}"),
        None => "the end of the response".to_owned(),
    }
}

fn is_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

/// Reads JSON tokens and whole JSON values from a body that arrives in chunks. It holds the
/// value being read and what is left of the last chunk, never the whole body.
pub(crate) struct JsonStreamReader {
    source: BoxStream<'static, Result<Bytes>>,
    buffer: BytesMut,
    eof: bool,
}

impl JsonStreamReader {
    pub(crate) fn new(source: impl Stream<Item = Result<Bytes>> + Send + 'static) -> Self {
        Self {
            source: source.boxed(),
            buffer: BytesMut::new(),
            eof: false,
        }
    }

    /// Appends the next chunk to the buffer; `false` at the end of the body.
    async fn fill(&mut self) -> Result<bool> {
        while !self.eof {
            match self.source.next().await {
                Some(chunk) => {
                    let chunk = chunk?;
                    if !chunk.is_empty() {
                        self.buffer.extend_from_slice(&chunk);
                        return Ok(true);
                    }
                }
                None => self.eof = true,
            }
        }
        Ok(false)
    }

    /// The next byte that isn't whitespace, without consuming it; `None` at the end.
    pub(crate) async fn peek(&mut self) -> Result<Option<u8>> {
        loop {
            let whitespace = self
                .buffer
                .iter()
                .take_while(|byte| is_whitespace(**byte))
                .count();
            self.buffer.advance(whitespace);
            if let Some(&byte) = self.buffer.first() {
                return Ok(Some(byte));
            }
            if !self.fill().await? {
                return Ok(None);
            }
        }
    }

    /// Consumes `count` bytes already seen with [`peek`](Self::peek).
    pub(crate) fn advance(&mut self, count: usize) {
        self.buffer.advance(count);
    }

    /// Consumes the next non-whitespace byte, which must be `expected`.
    pub(crate) async fn expect(&mut self, expected: u8) -> Result<()> {
        match self.peek().await? {
            Some(byte) if byte == expected => {
                self.advance(1);
                Ok(())
            }
            found => Err(invalid_json(format!(
                "expected '{}', found {}",
                expected as char,
                describe(found)
            ))),
        }
    }

    /// Reads the bytes of the next complete JSON value (not validated beyond its extent).
    pub(crate) async fn read_value(&mut self) -> Result<Bytes> {
        let Some(first) = self.peek().await? else {
            return Err(unexpected_end());
        };
        let mut scanner = ValueScanner::new(first)?;
        loop {
            if let Some(length) = scanner.scan(&self.buffer, self.eof) {
                return Ok(self.buffer.split_to(length).freeze());
            }
            if !self.fill().await? {
                return match scanner.scan(&self.buffer, true) {
                    Some(length) => Ok(self.buffer.split_to(length).freeze()),
                    None => Err(unexpected_end()),
                };
            }
        }
    }

    /// Reads and parses the next JSON value.
    pub(crate) async fn read_parsed_value(&mut self) -> Result<Value> {
        let bytes = self.read_value().await?;
        serde_json::from_slice(&bytes).map_err(|e| Error::InvalidData {
            message: format!("Invalid JSON in the stream response: {e}"),
            source: Some(Box::new(e)),
        })
    }

    /// Reads a property name (a JSON string).
    pub(crate) async fn read_property_name(&mut self) -> Result<String> {
        match self.peek().await? {
            Some(b'"') => {}
            found => {
                return Err(invalid_json(format!(
                    "expected a property name, found {}",
                    describe(found)
                )));
            }
        }
        let bytes = self.read_value().await?;
        serde_json::from_slice(&bytes).map_err(|e| Error::InvalidData {
            message: format!("Invalid JSON in the stream response: {e}"),
            source: Some(Box::new(e)),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValueKind {
    /// An object or an array.
    Container,
    String,
    /// A number, `true`, `false` or `null`.
    Scalar,
}

/// Finds where a JSON value ends, resuming where it stopped when more bytes arrive. It
/// tracks strings (with escapes) and nesting; serde checks the value itself.
#[derive(Debug)]
struct ValueScanner {
    kind: ValueKind,
    position: usize,
    depth: usize,
    in_string: bool,
    escaped: bool,
}

impl ValueScanner {
    fn new(first: u8) -> Result<Self> {
        let kind = match first {
            b'{' | b'[' => ValueKind::Container,
            b'"' => ValueKind::String,
            b',' | b':' | b'}' | b']' => {
                return Err(invalid_json(format!(
                    "expected a value, found {}",
                    describe(Some(first))
                )));
            }
            _ => ValueKind::Scalar,
        };
        Ok(Self {
            kind,
            position: 0,
            depth: 0,
            in_string: false,
            escaped: false,
        })
    }

    /// The length of the value if `bytes` holds all of it. A scalar ends at a delimiter, or
    /// at the end of the body (`eof`).
    fn scan(&mut self, bytes: &[u8], eof: bool) -> Option<usize> {
        while self.position < bytes.len() {
            let index = self.position;
            let byte = bytes[index];
            match self.kind {
                ValueKind::Scalar => {
                    if is_whitespace(byte) || matches!(byte, b',' | b':' | b'}' | b']') {
                        return Some(index);
                    }
                }
                ValueKind::String => {
                    if index > 0 && self.string_byte(byte) {
                        return Some(index + 1);
                    }
                }
                ValueKind::Container => {
                    if self.in_string {
                        if self.string_byte(byte) {
                            self.in_string = false;
                        }
                    } else {
                        match byte {
                            b'"' => self.in_string = true,
                            b'{' | b'[' => self.depth += 1,
                            b'}' | b']' => {
                                self.depth -= 1;
                                if self.depth == 0 {
                                    return Some(index + 1);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            self.position += 1;
        }
        (self.kind == ValueKind::Scalar && eof && !bytes.is_empty()).then_some(bytes.len())
    }

    /// A byte inside a string; `true` when it is the closing quote.
    fn string_byte(&mut self, byte: u8) -> bool {
        if self.escaped {
            self.escaped = false;
        } else if byte == b'\\' {
            self.escaped = true;
        } else if byte == b'"' {
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use futures_util::TryStreamExt;
    use futures_util::stream;

    const QUERY_BODY: &str = r#"{"ResultEtag":-1234567890123,"IsStale":false,"IndexName":"Users/ByName","TotalResults":3,"IndexTimestamp":"2026-12-11T10:20:30.1234567Z","Results":[{"Name":"a \"quoted\" ]}{[ name","@metadata":{"@id":"users/1-A","@change-vector":"A:1-x"}} , {"Tags":["x",{"y":[1,2.5e3,null,true,false]}],"@metadata":{"@id":"users/2-A","@change-vector":"A:2-x"}},{"Escapes":"\\\"é","Count":1234567,"@metadata":{"@id":"users/3-A","@change-vector":"A:3-x"}}]}"#;

    /// Reads every result of a body delivered in the given chunks.
    async fn read_all(
        chunks: Vec<Bytes>,
        is_query_stream: bool,
    ) -> Result<(Option<StreamQueryStatistics>, Vec<Value>)> {
        let results = results_of(chunks.into_iter().map(Ok).collect(), is_query_stream).await?;
        let statistics = results.statistics().cloned();
        let values = results.into_stream().try_collect().await?;
        Ok((statistics, values))
    }

    async fn results_of(
        chunks: Vec<Result<Bytes>>,
        is_query_stream: bool,
    ) -> Result<YieldStreamResults> {
        YieldStreamResults::initialize_body(stream::iter(chunks), StatusCode::OK, is_query_stream)
            .await
    }

    fn split(body: &[u8], at: &[usize]) -> Vec<Bytes> {
        let mut chunks = Vec::new();
        let mut start = 0;
        for &end in at {
            chunks.push(Bytes::copy_from_slice(&body[start..end]));
            start = end;
        }
        chunks.push(Bytes::copy_from_slice(&body[start..]));
        chunks
    }

    fn expected_values() -> Vec<Value> {
        let full: Value = serde_json::from_str(QUERY_BODY).unwrap();
        full["Results"].as_array().unwrap().clone()
    }

    fn expected_statistics() -> StreamQueryStatistics {
        StreamQueryStatistics {
            index_name: Some("Users/ByName".to_owned()),
            is_stale: false,
            index_timestamp: Utc.with_ymd_and_hms(2026, 12, 11, 10, 20, 30).unwrap()
                + chrono::Duration::nanoseconds(123_456_700),
            total_results: 3,
            result_etag: -1_234_567_890_123,
        }
    }

    #[tokio::test]
    async fn reads_a_query_stream_split_at_every_byte() {
        let body = QUERY_BODY.as_bytes();
        for at in 0..=body.len() {
            let (statistics, values) = read_all(split(body, &[at]), true)
                .await
                .unwrap_or_else(|e| panic!("split at {at}: {e}"));
            assert_eq!(statistics, Some(expected_statistics()), "split at {at}");
            assert_eq!(values, expected_values(), "split at {at}");
        }
    }

    #[tokio::test]
    async fn reads_a_query_stream_one_byte_at_a_time() {
        let body = QUERY_BODY.as_bytes();
        let at: Vec<usize> = (1..body.len()).collect();
        let (statistics, values) = read_all(split(body, &at), true).await.unwrap();
        assert_eq!(statistics, Some(expected_statistics()));
        assert_eq!(values, expected_values());
    }

    #[tokio::test]
    async fn reads_document_streams_and_empty_results() {
        let body = br#"{"Results":[{"@metadata":{"@id":"a"}},{"@metadata":{"@id":"b"}}]}"#;
        for at in 0..=body.len() {
            let (statistics, values) = read_all(split(body, &[at]), false).await.unwrap();
            assert_eq!(statistics, None);
            assert_eq!(values.len(), 2);
            assert_eq!(values[1]["@metadata"]["@id"], "b");
        }
        let (_, values) = read_all(split(b" { \"Results\" : [ ] } ", &[]), false)
            .await
            .unwrap();
        assert!(values.is_empty());
        // Empty chunks are skipped.
        let chunks = vec![
            Bytes::new(),
            Bytes::from_static(b"{\"Results\":["),
            Bytes::new(),
            Bytes::from_static(b"]}"),
        ];
        let (_, values) = read_all(chunks, false).await.unwrap();
        assert!(values.is_empty());
    }

    #[tokio::test]
    async fn skips_unknown_properties_and_reports_errors_from_the_server() {
        let body = br#"{"Extra":{"a":[1]},"Results":[1,2],"After":"x"}"#;
        let (_, values) = read_all(split(body, &[]), false).await.unwrap();
        assert_eq!(values, vec![Value::from(1), Value::from(2)]);

        let body = br#"{"Error":"Index 'X' does not exists"}"#;
        let error = read_all(split(body, &[7]), true).await.unwrap_err();
        assert!(
            matches!(&error, Error::Server { message, .. } if message == "Index 'X' does not exists")
        );

        let body = br#"{"Results":[{"a":1}],"Error":"boom"}"#;
        let chunks = split(body, &[]).into_iter().map(Ok).collect();
        let results = results_of(chunks, false).await.unwrap();
        let items: Vec<Result<Value>> = results.into_stream().collect().await;
        assert_eq!(items.len(), 2);
        assert!(items[0].is_ok());
        assert!(matches!(&items[1], Err(Error::Server { message, .. }) if message == "boom"));
    }

    #[tokio::test]
    async fn fails_on_invalid_or_truncated_json() {
        let cases: &[&[u8]] = &[
            b"",
            b"[]",
            b"{\"Results\":{}}",
            b"{\"Results\":[1 2]}",
            b"{\"Results\":[1,]}",
            b"{\"Results\":[,1]}",
            b"{\"Results\":[{\"a\":1}",
            b"{\"Results\":[{\"a\":1},",
            b"{\"Results\":[{\"a\":tru}]}",
            b"{\"Results\":[\"open",
            b"{\"Results\":[]",
            b"{\"Results\":[] x",
            b"{Results:[]}",
            b"{\"ResultEtag\":1}",
        ];
        for body in cases {
            let result = read_all(split(body, &[]), false).await;
            assert!(
                matches!(result, Err(Error::InvalidData { .. })),
                "{:?} gave {result:?}",
                String::from_utf8_lossy(body)
            );
        }
        // Stream errors pass through.
        let chunks = vec![
            Ok(Bytes::from_static(b"{\"Results\":[")),
            Err(Error::invalid_operation("connection reset")),
        ];
        let results = results_of(chunks, false).await.unwrap();
        let items: Vec<Result<Value>> = results.into_stream().collect().await;
        assert!(matches!(&items[..], [Err(Error::InvalidOperation { .. })]));
    }

    #[tokio::test]
    async fn scalars_at_the_end_of_a_chunk_wait_for_more() {
        let body = b"{\"Results\":[12345,true,null,-1.5e10]}";
        for at in 0..=body.len() {
            let (_, values) = read_all(split(body, &[at]), false).await.unwrap();
            assert_eq!(
                values,
                vec![
                    Value::from(12345),
                    Value::Bool(true),
                    Value::Null,
                    serde_json::json!(-1.5e10)
                ]
            );
        }
    }

    #[test]
    fn builds_stream_urls_like_csharp() {
        let command = StreamOperation::create_request(None, None, 0, i32::MAX, None, None);
        assert_eq!(command.url(), "streams/docs?");
        let command = StreamOperation::create_request(
            Some("users/"),
            Some("j*|a?"),
            10,
            25,
            Some("x y"),
            Some("users/1"),
        );
        assert_eq!(
            command.url(),
            "streams/docs?startsWith=users%2F&matches=j%2A%7Ca%3F&exclude=x%20y&startAfter=users%2F1&start=10&pageSize=25&"
        );
        let command =
            create_stream_command(Some("a"), None, 0, i32::MAX, None, None, Some("jsonl"));
        assert_eq!(command.url(), "streams/docs?startsWith=a&format=jsonl&");
    }

    #[test]
    fn missing_query_results_mean_a_missing_index() {
        let error = StreamOperation::ensure_is_acceptable(Some("Users/ByName"), None).unwrap_err();
        assert!(
            matches!(&error, Error::IndexDoesNotExist { message } if message == "There is no index with 'Users/ByName' name.")
        );
        let error = StreamOperation::ensure_is_acceptable(None, None).unwrap_err();
        assert!(matches!(error, Error::IndexDoesNotExist { .. }));
    }
}
