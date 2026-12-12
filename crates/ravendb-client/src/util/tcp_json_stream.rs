//! The JSON message stream of RavenDB's TCP connections: JSON objects written one after the
//! other (the server puts whitespace heartbeats between them), optionally compressed with
//! zstd in each direction.
//!
//! C# reads these with `JsonOperationContext.ParseToMemoryAsync` / `ReadForMemoryAsync` and
//! writes them with `BlittableJsonTextWriter`; compression is Sparrow's
//! `ReadWriteCompressedStream` (one zstd stream per direction: `ZSTD_e_continue` for writes,
//! `ZSTD_e_flush` on every flush). Read and write timeouts follow C#'s `StreamWithTimeout`,
//! with the connection's stream timeout.

use crate::exceptions::{BoxError, Error, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::io;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadHalf, WriteHalf};
use zstd::stream::raw::{Decoder, Encoder, InBuffer, Operation, OutBuffer};

/// A byte stream a TCP connection runs on: plain TCP or TLS.
pub(crate) trait Io: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}

/// A boxed [`Io`].
pub(crate) type BoxedIo = Box<dyn Io>;

const READ_CHUNK: usize = 32 * 1024;

/// A JSON message stream before it is split for concurrent reads and writes.
pub(crate) struct JsonStream {
    reader: JsonReader,
    writer: JsonWriter,
}

impl JsonStream {
    /// A stream on `io`; `url` names the remote end in errors, `timeout` limits each read
    /// and write (`None`: no limit).
    pub(crate) fn new(io: BoxedIo, url: impl Into<String>, timeout: Option<Duration>) -> Self {
        let url = url.into();
        let (read, write) = tokio::io::split(io);
        Self {
            reader: JsonReader {
                io: read,
                url: url.clone(),
                timeout,
                plain: Vec::new(),
                compressed: Vec::new(),
                decoder: None,
                scan: Scan::default(),
            },
            writer: JsonWriter {
                io: write,
                url,
                timeout,
                encoder: None,
            },
        }
    }

    /// Writes one JSON value and flushes it.
    pub(crate) async fn write<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        self.writer.write(value).await
    }

    /// Reads the next JSON object.
    pub(crate) async fn read<T: DeserializeOwned>(&mut self) -> Result<T> {
        self.reader.read().await
    }

    /// Compresses everything written and decompresses everything read from now on (after a
    /// negotiation that agreed on data compression).
    pub(crate) fn enable_compression(&mut self) -> Result<()> {
        self.reader.enable_compression()?;
        self.writer.enable_compression()
    }

    /// Splits the stream so one task reads while another writes.
    pub(crate) fn into_split(self) -> (JsonReader, JsonWriter) {
        (self.reader, self.writer)
    }
}

/// The reading half of a [`JsonStream`].
pub(crate) struct JsonReader {
    io: ReadHalf<BoxedIo>,
    url: String,
    timeout: Option<Duration>,
    /// Bytes read (and decompressed) that aren't part of a returned message yet.
    plain: Vec<u8>,
    /// Compressed bytes not decompressed yet.
    compressed: Vec<u8>,
    decoder: Option<Decoder<'static>>,
    scan: Scan,
}

/// Where the search for the end of the next JSON object in `plain` stands, so a large
/// message isn't scanned again after each read.
#[derive(Debug, Default)]
struct Scan {
    position: usize,
    start: Option<usize>,
    depth: usize,
    in_string: bool,
    escaped: bool,
}

impl JsonReader {
    /// Reads the next JSON object, skipping the whitespace before it.
    pub(crate) async fn read<T: DeserializeOwned>(&mut self) -> Result<T> {
        loop {
            if let Some((start, end)) = self.scan_object()? {
                let value = serde_json::from_slice(&self.plain[start..end]).map_err(|e| {
                    Error::deserialization(&format!("a message from {}", self.url), e)
                });
                self.plain.drain(..end);
                self.scan = Scan::default();
                return value;
            }
            self.fill().await?;
        }
    }

    fn enable_compression(&mut self) -> Result<()> {
        let decoder = Decoder::new().map_err(|e| self.io_error("start zstd decompression", e))?;
        // Whatever followed the last plain message is compressed already.
        let rest = self
            .plain
            .split_off(self.scan.start.unwrap_or(self.scan.position));
        self.compressed.extend(rest);
        self.plain.clear();
        self.scan = Scan::default();
        self.decoder = Some(decoder);
        self.decompress()
    }

    /// Finds the next complete JSON object in `plain`.
    fn scan_object(&mut self) -> Result<Option<(usize, usize)>> {
        let scan = &mut self.scan;
        while scan.position < self.plain.len() {
            let byte = self.plain[scan.position];
            scan.position += 1;
            let Some(start) = scan.start else {
                match byte {
                    b' ' | b'\t' | b'\r' | b'\n' => continue,
                    b'{' => {
                        scan.start = Some(scan.position - 1);
                        scan.depth = 1;
                        continue;
                    }
                    other => {
                        return Err(Error::InvalidData {
                            message: format!(
                                "Expected a JSON object from {}, but got '{}'",
                                self.url,
                                char::from(other).escape_default()
                            ),
                            source: None,
                        });
                    }
                }
            };
            if scan.in_string {
                if scan.escaped {
                    scan.escaped = false;
                } else if byte == b'\\' {
                    scan.escaped = true;
                } else if byte == b'"' {
                    scan.in_string = false;
                }
                continue;
            }
            match byte {
                b'"' => scan.in_string = true,
                b'{' | b'[' => scan.depth += 1,
                b'}' | b']' => {
                    scan.depth -= 1;
                    if scan.depth == 0 {
                        return Ok(Some((start, scan.position)));
                    }
                }
                _ => {}
            }
        }
        // Drop leading whitespace so heartbeats don't accumulate.
        if scan.start.is_none() {
            self.plain.clear();
            scan.position = 0;
        }
        Ok(None)
    }

    /// Reads more bytes from the connection (and decompresses them).
    async fn fill(&mut self) -> Result<()> {
        let target = if self.decoder.is_some() {
            &mut self.compressed
        } else {
            &mut self.plain
        };
        target.reserve(READ_CHUNK);
        let read = self.io.read_buf(target);
        let read = match self.timeout {
            Some(timeout) => {
                tokio::time::timeout(timeout, read)
                    .await
                    .map_err(|_| Error::Timeout {
                        message: format!(
                            "Reading from {} timed out after {timeout:?} without data",
                            self.url
                        ),
                    })?
            }
            None => read.await,
        };
        match read {
            Ok(0) => Err(self.io_error(
                "read",
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the connection was closed by the other side",
                ),
            )),
            Ok(_) => self.decompress(),
            Err(e) => Err(self.io_error("read", e)),
        }
    }

    fn decompress(&mut self) -> Result<()> {
        let Some(decoder) = self.decoder.as_mut() else {
            return Ok(());
        };
        let mut input = InBuffer::around(&self.compressed[..]);
        let mut chunk = vec![0u8; READ_CHUNK];
        let result = loop {
            let mut output = OutBuffer::around(&mut chunk[..]);
            if let Err(e) = decoder.run(&mut input, &mut output) {
                break Err(e);
            }
            let written = output.pos();
            self.plain.extend_from_slice(&chunk[..written]);
            // The decoder stops when the output is full or the input is used up.
            if written < chunk.len() {
                break Ok(());
            }
        };
        let consumed = input.pos();
        self.compressed.drain(..consumed);
        result.map_err(|e| self.io_error("decompress", e))
    }

    fn io_error(&self, action: &str, error: io::Error) -> Error {
        transport_error(&self.url, action, error)
    }
}

/// The writing half of a [`JsonStream`].
pub(crate) struct JsonWriter {
    io: WriteHalf<BoxedIo>,
    url: String,
    timeout: Option<Duration>,
    encoder: Option<Encoder<'static>>,
}

impl JsonWriter {
    /// Writes one JSON value and flushes it (C# writes the blittable object, then calls
    /// `FlushAsync`).
    pub(crate) async fn write<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        let json =
            serde_json::to_vec(value).map_err(|e| Error::serialization("a TCP message", e))?;
        let bytes = match self.encoder.as_mut() {
            Some(encoder) => compress(encoder, &json).map_err(|e| self.io_error("compress", e))?,
            None => json,
        };
        let write = async {
            self.io.write_all(&bytes).await?;
            self.io.flush().await
        };
        let result = match self.timeout {
            Some(timeout) => {
                tokio::time::timeout(timeout, write)
                    .await
                    .map_err(|_| Error::Timeout {
                        message: format!("Writing to {} timed out after {timeout:?}", self.url),
                    })?
            }
            None => write.await,
        };
        result.map_err(|e| self.io_error("write", e))
    }

    /// Closes the writing side of the connection.
    pub(crate) async fn shutdown(&mut self) {
        let _ = self.io.shutdown().await;
    }

    fn enable_compression(&mut self) -> Result<()> {
        // C# compresses with CompressionLevel.Optimal, zstd's default level.
        self.encoder =
            Some(Encoder::new(0).map_err(|e| self.io_error("start zstd compression", e))?);
        Ok(())
    }

    fn io_error(&self, action: &str, error: io::Error) -> Error {
        transport_error(&self.url, action, error)
    }
}

/// Compresses `data` and flushes the encoder, so the other side can decompress everything
/// written so far (`ZSTD_e_continue`, then `ZSTD_e_flush`).
fn compress(encoder: &mut Encoder<'static>, data: &[u8]) -> io::Result<Vec<u8>> {
    let mut compressed = Vec::with_capacity(data.len() / 2 + 64);
    let mut chunk = vec![0u8; READ_CHUNK];
    let mut input = InBuffer::around(data);
    while input.pos() < data.len() {
        let mut output = OutBuffer::around(&mut chunk[..]);
        encoder.run(&mut input, &mut output)?;
        let written = output.pos();
        compressed.extend_from_slice(&chunk[..written]);
    }
    loop {
        let mut output = OutBuffer::around(&mut chunk[..]);
        let remaining = encoder.flush(&mut output)?;
        let written = output.pos();
        compressed.extend_from_slice(&chunk[..written]);
        if remaining == 0 {
            break;
        }
    }
    Ok(compressed)
}

fn transport_error(url: &str, action: &str, error: io::Error) -> Error {
    Error::Transport {
        url: url.to_owned(),
        message: format!("Failed to {action} on the TCP connection to {url}: {error}"),
        source: Box::new(error) as BoxError,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

    fn pair(timeout: Option<Duration>) -> (JsonStream, JsonStream) {
        let (a, b) = duplex(64);
        (
            JsonStream::new(Box::new(a), "tcp://a", timeout),
            JsonStream::new(Box::new(b), "tcp://b", timeout),
        )
    }

    #[tokio::test]
    async fn frames_objects_across_reads_and_skips_heartbeats() {
        let (client, mut server) = duplex(16);
        let mut stream = JsonStream::new(Box::new(client), "tcp://x", None);
        let writer = tokio::spawn(async move {
            server
                .write_all(
                    b"\r\n  {\"A\":\"}{\\\"\",\"B\":[1,{\"C\":2}]}\r\n\r\n{\"D\":null}  {\"E\":",
                )
                .await
                .unwrap();
            server.write_all(b"true}").await.unwrap();
            server
        });
        let first: Value = stream.read().await.unwrap();
        assert_eq!(first, json!({"A": "}{\"", "B": [1, {"C": 2}]}));
        let second: Value = stream.read().await.unwrap();
        assert_eq!(second, json!({"D": null}));
        let third: Value = stream.read().await.unwrap();
        assert_eq!(third, json!({"E": true}));
        drop(writer.await.unwrap());
        let eof = stream.read::<Value>().await.unwrap_err();
        assert!(matches!(eof, Error::Transport { .. }), "{eof:?}");
    }

    #[tokio::test]
    async fn rejects_what_is_not_an_object() {
        let (client, mut server) = duplex(16);
        let mut stream = JsonStream::new(Box::new(client), "tcp://x", None);
        server.write_all(b" [1]").await.unwrap();
        assert!(matches!(
            stream.read::<Value>().await,
            Err(Error::InvalidData { .. })
        ));
    }

    #[tokio::test]
    async fn round_trips_compressed_messages_in_both_directions() {
        let (mut a, mut b) = pair(Some(Duration::from_secs(5)));
        // The negotiation is plain; compression starts afterwards on both sides.
        a.write(&json!({"Hello": 1})).await.unwrap();
        assert_eq!(b.read::<Value>().await.unwrap(), json!({"Hello": 1}));
        a.enable_compression().unwrap();
        b.enable_compression().unwrap();
        let big = "x".repeat(200_000);
        let reader = tokio::spawn(async move {
            let first: Value = b.read().await.unwrap();
            let second: Value = b.read().await.unwrap();
            b.write(&json!({"Ack": true})).await.unwrap();
            (first, second, b)
        });
        a.write(&json!({"Big": big})).await.unwrap();
        a.write(&json!({"Small": 2})).await.unwrap();
        let (first, second, _b) = reader.await.unwrap();
        assert_eq!(first["Big"].as_str().map(str::len), Some(200_000));
        assert_eq!(second, json!({"Small": 2}));
        assert_eq!(a.read::<Value>().await.unwrap(), json!({"Ack": true}));
    }

    #[tokio::test]
    async fn compressed_bytes_are_zstd_frames() {
        let (client, mut server) = duplex(1 << 16);
        let mut stream = JsonStream::new(Box::new(client), "tcp://x", None);
        stream.enable_compression().unwrap();
        stream.write(&json!({"Type": "Acknowledge"})).await.unwrap();
        drop(stream);
        let mut bytes = Vec::new();
        server.read_to_end(&mut bytes).await.unwrap();
        // A zstd frame starts with the magic number 0xFD2FB528 (little endian).
        assert_eq!(&bytes[..4], &[0x28, 0xB5, 0x2F, 0xFD]);
        let mut decoder = Decoder::new().unwrap();
        let mut out = vec![0u8; 1024];
        let status = decoder.run_on_buffers(&bytes, &mut out).unwrap();
        assert_eq!(&out[..status.bytes_written], br#"{"Type":"Acknowledge"}"#);
    }

    #[tokio::test(start_paused = true)]
    async fn reads_time_out_without_data() {
        let (_server, client) = pair(Some(Duration::from_secs(30)));
        let mut client = client;
        let error = client.read::<Value>().await.unwrap_err();
        assert!(matches!(error, Error::Timeout { .. }), "{error:?}");
    }
}
