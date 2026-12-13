//! Reading a command's request as it goes over the wire.
//!
//! A streamed request body ([`RequestBody::Stream`](ravendb_client::http::RequestBody), such
//! as a multipart request with attachments) is only read while it is sent, so a test can't
//! look at it in the built request. [`send`] sends the command to a socket in the test
//! process and returns what arrived there.

#![allow(dead_code)] // each test binary uses a different part of the support module

use ravendb_client::documents::conventions::DocumentConventions;
use ravendb_client::http::{RavenCommand, RequestExecutor};
use std::collections::HashMap;
use std::io;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

/// A request as a server received it.
#[derive(Debug, Clone)]
pub struct WireRequest {
    /// `GET`, `POST`, ….
    pub method: String,
    /// The path and query string.
    pub path: String,
    /// The headers, their names in lower case.
    pub headers: HashMap<String, String>,
    /// The body, with a chunked transfer decoded.
    pub body: Vec<u8>,
}

impl WireRequest {
    /// The `Content-Type` header.
    pub fn content_type(&self) -> Option<&str> {
        self.headers.get("content-type").map(String::as_str)
    }
}

/// Sends `command` to a local socket standing in for a node of the database `db`, with a
/// request executor that has `conventions`, and returns the request the socket received.
///
/// The socket answers `200` with `response` (a JSON body); what the command makes of it is
/// ignored. Panics when the command sent no request.
pub async fn send<C: RavenCommand>(
    command: &mut C,
    conventions: &DocumentConventions,
    response: &str,
) -> WireRequest {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a socket");
    let url = format!("http://{}", listener.local_addr().expect("its address"));
    let response = response.to_owned();
    let server = tokio::spawn(async move {
        // The first request to the database is the command's.
        loop {
            let (socket, _) = listener.accept().await?;
            let request = serve(socket, &response).await?;
            if request.path.starts_with("/databases/db/") {
                return io::Result::Ok(request);
            }
        }
    });
    let executor = RequestExecutor::create_for_single_node_without_configuration_updates(
        &url,
        "db",
        None,
        conventions.clone(),
    )
    .expect("a request executor");
    let _ = executor.execute(command, None).await;
    executor.close();
    tokio::time::timeout(std::time::Duration::from_secs(15), server)
        .await
        .expect("the command sent a request")
        .expect("the socket's task")
        .expect("a readable request")
}

/// Reads one request, answers it and closes the connection.
async fn serve(socket: TcpStream, response: &str) -> io::Result<WireRequest> {
    let mut socket = BufReader::new(socket);
    let mut line = String::new();
    socket.read_line(&mut line).await?;
    let mut request_line = line.split_whitespace();
    let method = request_line.next().unwrap_or_default().to_owned();
    let path = request_line.next().unwrap_or_default().to_owned();
    let mut headers = HashMap::new();
    loop {
        line.clear();
        socket.read_line(&mut line).await?;
        let Some((name, value)) = line.trim_end().split_once(':') else {
            break;
        };
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    let mut body = Vec::new();
    if headers.get("transfer-encoding").map(String::as_str) == Some("chunked") {
        loop {
            line.clear();
            socket.read_line(&mut line).await?;
            let size = usize::from_str_radix(line.trim(), 16).map_err(io::Error::other)?;
            let mut chunk = vec![0; size + 2];
            socket.read_exact(&mut chunk).await?;
            if size == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..size]);
        }
    } else if let Some(length) = headers.get("content-length") {
        body.resize(length.parse().map_err(io::Error::other)?, 0);
        socket.read_exact(&mut body).await?;
    }
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
        response.len()
    );
    socket.get_mut().write_all(reply.as_bytes()).await?;
    socket.get_mut().shutdown().await?;
    Ok(WireRequest {
        method,
        path,
        headers,
        body,
    })
}

/// A multipart part's content, decompressed as its `Content-Encoding` header says.
pub fn decompress(headers: &[(String, String)], content: &[u8]) -> Vec<u8> {
    let encoding = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("Content-Encoding"))
        .map(|(_, value)| value.as_str());
    match encoding {
        Some("gzip") => {
            let mut plain = Vec::new();
            io::Read::read_to_end(&mut flate2::read::GzDecoder::new(content), &mut plain)
                .expect("gzip");
            plain
        }
        Some("zstd") => zstd::stream::decode_all(content).expect("zstd"),
        _ => content.to_vec(),
    }
}
