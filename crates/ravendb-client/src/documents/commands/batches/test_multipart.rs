//! Reading the streamed `multipart/mixed` bodies of [`multipart_body`](super::multipart_body)
//! in unit tests: the batch's, and an AI conversation turn's.

use crate::http::{RavenRequest, RequestBody};
use bytes::Bytes;
use futures_util::{FutureExt, TryStreamExt};

/// One part of a multipart body.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Part {
    /// The part's header lines, such as `Content-Encoding: zstd`.
    pub(crate) headers: Vec<String>,
    /// The part's content as sent.
    pub(crate) content: Vec<u8>,
}

impl Part {
    /// The content, decompressed as the part's `Content-Encoding` says.
    pub(crate) fn plain(&self) -> Vec<u8> {
        match self.headers.iter().map(String::as_str).next() {
            Some("Content-Encoding: gzip") => {
                let mut plain = Vec::new();
                std::io::Read::read_to_end(
                    &mut flate2::read::GzDecoder::new(&self.content[..]),
                    &mut plain,
                )
                .expect("gzip");
                plain
            }
            Some("Content-Encoding: zstd") => {
                zstd::stream::decode_all(&self.content[..]).expect("zstd")
            }
            _ => self.content.clone(),
        }
    }

    /// The content as JSON, decompressed first.
    pub(crate) fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.plain()).expect("a JSON part")
    }
}

/// The boundary of a multipart request.
pub(crate) fn boundary_of(request: &RavenRequest) -> String {
    let content_type = request
        .headers
        .get(http::header::CONTENT_TYPE)
        .map(|value| value.to_str().expect("a text header"))
        .unwrap_or_default();
    content_type
        .strip_prefix("multipart/mixed; boundary=\"")
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or_else(|| panic!("a multipart request, got {content_type:?}"))
        .to_owned()
}

/// Takes the request's streamed body, as sending it does, and reads it. Its chunks must all
/// be in memory.
pub(crate) fn sent_body(request: &RavenRequest) -> Vec<u8> {
    let Some(RequestBody::Stream(body)) = &request.body else {
        panic!("a streamed body, got {:?}", request.body);
    };
    body.take()
        .expect("a body that was not sent")
        .try_collect::<Vec<Bytes>>()
        .now_or_never()
        .expect("a body that is ready")
        .expect("a body whose streams don't fail")
        .concat()
}

/// Splits a multipart body as .NET's `MultipartContent` writes it.
pub(crate) fn parts(body: &[u8], boundary: &str) -> Vec<Part> {
    let find = |haystack: &[u8], needle: &[u8], from: usize| {
        haystack[from..]
            .windows(needle.len())
            .position(|window| window == needle)
            .map(|position| position + from)
    };
    let first = format!("--{boundary}\r\n");
    let divider = format!("\r\n--{boundary}\r\n");
    let last = format!("\r\n--{boundary}--\r\n");
    assert!(
        body.starts_with(first.as_bytes()),
        "the body starts with a boundary"
    );
    assert!(
        body.ends_with(last.as_bytes()),
        "the body ends with the last boundary"
    );
    let mut parts = Vec::new();
    let mut start = first.len();
    let end = body.len() - last.len();
    loop {
        let stop = find(&body[..end], divider.as_bytes(), start).unwrap_or(end);
        let part = &body[start..stop];
        let headers_end = if part.starts_with(b"\r\n") {
            0
        } else {
            find(part, b"\r\n\r\n", 0).expect("the end of the part's headers") + 2
        };
        let headers = String::from_utf8(part[..headers_end].to_vec())
            .expect("text headers")
            .lines()
            .map(str::to_owned)
            .collect();
        parts.push(Part {
            headers,
            content: part[headers_end + 2..].to_vec(),
        });
        if stop == end {
            return parts;
        }
        start = stop + divider.len();
    }
}

/// The parts of a multipart request: takes and reads its body.
pub(crate) fn sent_parts(request: &RavenRequest) -> Vec<Part> {
    parts(&sent_body(request), &boundary_of(request))
}
