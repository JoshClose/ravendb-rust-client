//! Port of `Raven.Client/Documents/BulkInsert/BulkInsertWriterBase.cs`,
//! `BulkInsertWriter.cs` and the stream-exposing request content
//! (`Raven.Client/Util/StreamExposerContent.cs`, `BulkInsertStreamExposerContent`).
//!
//! C# writes commands into one of two memory streams and copies a full one to the request
//! stream in the background while the other fills. Here the request body is a bounded
//! channel of chunks ([`BodyStream`], read by the HTTP client as a
//! [`StreamBody`](crate::http::StreamBody)) and [`BodySink`] is its writing end: handing a
//! buffer to the channel is C#'s background write, and waiting for room in the channel is
//! C#'s `await _asyncWrite` (back-pressure). Compression happens on the way in, as C# wraps
//! the request stream in a `GZipStream` or `ZstdStream`.

use super::options::CompressionLevel;
use crate::http::HttpCompressionAlgorithm;
use bytes::Bytes;
use futures_util::Stream;
use std::io::{self, Write};
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::sync::{mpsc, oneshot};

/// Port of `MaxSizeInBuffer`: a buffer bigger than this is sent even while the previous one
/// is still on its way.
pub(crate) const MAX_SIZE_IN_BUFFER: usize = 1024 * 1024;

/// How many buffers may wait in the channel for the HTTP client. One, like C#'s single
/// background write.
const CHANNEL_CAPACITY: usize = 1;

/// The request body: the chunks [`BodySink`] sends, in order. The first poll means the
/// request started sending its body (C#'s `StreamExposerContent.OutputStream` completing).
#[derive(Debug)]
pub(crate) struct BodyStream {
    receiver: mpsc::Receiver<io::Result<Bytes>>,
    started: Option<oneshot::Sender<()>>,
}

impl Stream for BodyStream {
    type Item = io::Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if let Some(started) = this.started.take() {
            let _ = started.send(());
        }
        this.receiver.poll_recv(cx)
    }
}

/// The request body went away: the request ended (it failed, or the server answered early).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BodyClosed;

/// Port of the writing side of `BulkInsertWriterBase`: compresses buffers as the options say
/// and sends them to the request body.
#[derive(Debug)]
pub(crate) struct BodySink {
    sender: mpsc::Sender<io::Result<Bytes>>,
    compressor: Option<Compressor>,
    /// Port of `_isInitialWrite`: the first buffer is flushed through the compressor so the
    /// server sees data at once.
    initial_write: bool,
}

/// Room for one buffer in the request body, from [`BodySink::reserve`].
#[derive(Debug)]
pub(crate) struct Permit(mpsc::OwnedPermit<io::Result<Bytes>>);

/// Creates the request body and its writing end. The receiver completes when the request
/// starts reading the body.
pub(crate) fn body_channel(
    compression: Option<(HttpCompressionAlgorithm, CompressionLevel)>,
) -> io::Result<(BodySink, BodyStream, oneshot::Receiver<()>)> {
    let (sender, receiver) = mpsc::channel(CHANNEL_CAPACITY);
    let (started_sender, started) = oneshot::channel();
    let compressor = compression
        .map(|(algorithm, level)| Compressor::new(algorithm, level))
        .transpose()?
        .flatten();
    Ok((
        BodySink {
            sender,
            compressor,
            initial_write: true,
        },
        BodyStream {
            receiver,
            started: Some(started_sender),
        },
        started,
    ))
}

impl BodySink {
    /// Port of `_asyncWrite.IsCompleted`: the previous buffer was taken by the HTTP client.
    pub(crate) fn is_idle(&self) -> bool {
        self.sender.capacity() == self.sender.max_capacity()
    }

    /// Whether the next write is the first one (`_isInitialWrite`).
    pub(crate) fn is_initial_write(&self) -> bool {
        self.initial_write
    }

    /// Port of `WriteToStreamAsync`: sends `chunk`, compressed if the body is compressed,
    /// waiting while the previous buffer is still queued. With `flush` (the first write and
    /// forced flushes) the compressor emits everything it holds.
    pub(crate) async fn write(&mut self, chunk: Vec<u8>, flush: bool) -> Result<(), BodyClosed> {
        let permit = self.reserve().await?;
        self.send(permit, chunk, flush)
    }

    /// Waits for room in the channel. Canceling the wait loses nothing; pair it with
    /// [`send`](Self::send).
    pub(crate) async fn reserve(&self) -> Result<Permit, BodyClosed> {
        self.sender
            .clone()
            .reserve_owned()
            .await
            .map(Permit)
            .map_err(|_| BodyClosed)
    }

    /// Sends `chunk` into the room `permit` holds, as [`write`](Self::write) does.
    pub(crate) fn send(
        &mut self,
        permit: Permit,
        chunk: Vec<u8>,
        flush: bool,
    ) -> Result<(), BodyClosed> {
        self.initial_write = false;
        let data = match &mut self.compressor {
            None => chunk,
            Some(compressor) => {
                compressor.write(&chunk).map_err(|_| BodyClosed)?;
                if flush {
                    compressor.flush().map_err(|_| BodyClosed)?;
                }
                compressor.take_output()
            }
        };
        if data.is_empty() {
            // Nothing to send (the compressor holds it), but report a request that is gone.
            return if self.sender.is_closed() {
                Err(BodyClosed)
            } else {
                Ok(())
            };
        }
        permit.0.send(Ok(Bytes::from(data)));
        Ok(())
    }

    /// Port of the end of `BulkInsertWriterBase`'s dispose: writes the compression footer
    /// and ends the body (`StreamExposer.Done()`).
    pub(crate) async fn finish(mut self) -> Result<(), BodyClosed> {
        if let Some(compressor) = self.compressor.take() {
            let tail = compressor.finish().map_err(|_| BodyClosed)?;
            if !tail.is_empty() {
                let permit = self.reserve().await?;
                permit.0.send(Ok(Bytes::from(tail)));
            }
        }
        Ok(())
    }

    /// Port of `ErrorOnProcessingRequest`: fails the request body, which aborts the request.
    pub(crate) async fn fail(&self, message: String) {
        let _ = self.sender.send(Err(io::Error::other(message))).await;
    }
}

/// The compressing stream C# wraps the request stream in (`GZipStream`, `ZstdStream`).
enum Compressor {
    Gzip(flate2::write::GzEncoder<Vec<u8>>),
    Zstd(zstd::stream::write::Encoder<'static, Vec<u8>>),
}

impl std::fmt::Debug for Compressor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Compressor::Gzip(_) => "Compressor::Gzip",
            Compressor::Zstd(_) => "Compressor::Zstd",
        })
    }
}

impl Compressor {
    /// `None` for [`CompressionLevel::NoCompression`]. The levels are .NET's: zlib 6, 1 and 9
    /// for gzip; `ZstdStream.ToZstdLevel` (0 = zstd's default, 1 and 22) for zstd.
    fn new(
        algorithm: HttpCompressionAlgorithm,
        level: CompressionLevel,
    ) -> io::Result<Option<Self>> {
        let (gzip_level, zstd_level) = match level {
            CompressionLevel::NoCompression => return Ok(None),
            CompressionLevel::Optimal => (6, 0),
            CompressionLevel::Fastest => (1, 1),
            CompressionLevel::SmallestSize => (9, 22),
        };
        Ok(Some(match algorithm {
            HttpCompressionAlgorithm::Zstd => {
                Compressor::Zstd(zstd::stream::write::Encoder::new(Vec::new(), zstd_level)?)
            }
            _ => Compressor::Gzip(flate2::write::GzEncoder::new(
                Vec::new(),
                flate2::Compression::new(gzip_level),
            )),
        }))
    }

    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        match self {
            Compressor::Gzip(encoder) => encoder.write_all(data),
            Compressor::Zstd(encoder) => encoder.write_all(data),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Compressor::Gzip(encoder) => encoder.flush(),
            Compressor::Zstd(encoder) => encoder.flush(),
        }
    }

    /// The compressed bytes produced so far.
    fn take_output(&mut self) -> Vec<u8> {
        match self {
            Compressor::Gzip(encoder) => std::mem::take(encoder.get_mut()),
            Compressor::Zstd(encoder) => std::mem::take(encoder.get_mut()),
        }
    }

    /// The rest of the compressed bytes, with the footer.
    fn finish(self) -> io::Result<Vec<u8>> {
        match self {
            Compressor::Gzip(encoder) => encoder.finish(),
            Compressor::Zstd(encoder) => encoder.finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;
    use std::io::Read;

    async fn collect(mut stream: BodyStream) -> Vec<u8> {
        let mut all = Vec::new();
        while let Some(chunk) = stream.next().await {
            all.extend_from_slice(&chunk.unwrap());
        }
        all
    }

    #[tokio::test]
    async fn uncompressed_buffers_pass_through_in_order() {
        let (mut sink, stream, started) = body_channel(None).unwrap();
        let reader = tokio::spawn(collect(stream));
        assert!(sink.is_initial_write());
        sink.write(b"[{\"Id\":\"a\"}".to_vec(), true).await.unwrap();
        assert!(!sink.is_initial_write());
        sink.write(b",{\"Id\":\"b\"}".to_vec(), false)
            .await
            .unwrap();
        sink.write(b"]".to_vec(), true).await.unwrap();
        sink.finish().await.unwrap();
        assert_eq!(reader.await.unwrap(), b"[{\"Id\":\"a\"},{\"Id\":\"b\"}]");
        started.await.unwrap();
    }

    #[tokio::test]
    async fn gzip_output_decompresses_to_the_input() {
        let compression = Some((HttpCompressionAlgorithm::Gzip, CompressionLevel::Optimal));
        let (mut sink, stream, _) = body_channel(compression).unwrap();
        let reader = tokio::spawn(collect(stream));
        let mut expected = Vec::new();
        for i in 0..500 {
            let part = format!(",{{\"Id\":\"users/{i}\",\"Name\":\"the same name\"}}");
            expected.extend_from_slice(part.as_bytes());
            sink.write(part.clone().into_bytes(), i % 100 == 0)
                .await
                .unwrap();
        }
        sink.finish().await.unwrap();
        let compressed = reader.await.unwrap();
        assert!(compressed.len() < expected.len());
        let mut decompressed = Vec::new();
        flate2::read::GzDecoder::new(&compressed[..])
            .read_to_end(&mut decompressed)
            .unwrap();
        assert_eq!(decompressed, expected);
    }

    #[tokio::test]
    async fn zstd_output_decompresses_to_the_input() {
        let compression = Some((HttpCompressionAlgorithm::Zstd, CompressionLevel::Fastest));
        let (mut sink, stream, _) = body_channel(compression).unwrap();
        let reader = tokio::spawn(collect(stream));
        let data = b"[{\"Id\":\"a\"},{\"Id\":\"b\"}]".repeat(50);
        sink.write(data[..100].to_vec(), true).await.unwrap();
        sink.write(data[100..].to_vec(), false).await.unwrap();
        sink.finish().await.unwrap();
        let compressed = reader.await.unwrap();
        assert_eq!(zstd::stream::decode_all(&compressed[..]).unwrap(), data);
    }

    #[tokio::test]
    async fn a_flushed_first_buffer_reaches_the_request_at_once() {
        let compression = Some((HttpCompressionAlgorithm::Gzip, CompressionLevel::Fastest));
        let (mut sink, mut stream, _) = body_channel(compression).unwrap();
        sink.write(b"[{\"Type\":\"HeartBeat\"}".to_vec(), true)
            .await
            .unwrap();
        let first = stream.next().await.unwrap().unwrap();
        // A sync flush makes the bytes so far decodable without the footer.
        let mut decoder = flate2::write::GzDecoder::new(Vec::new());
        decoder.write_all(&first).unwrap();
        decoder.flush().unwrap();
        assert_eq!(decoder.get_ref().as_slice(), b"[{\"Type\":\"HeartBeat\"}");
    }

    #[tokio::test]
    async fn the_channel_applies_back_pressure() {
        let (mut sink, mut stream, mut started) = body_channel(None).unwrap();
        assert!(sink.is_idle());
        sink.write(b"one".to_vec(), false).await.unwrap();
        assert!(!sink.is_idle());
        // The channel is full: the next write waits until the request takes a buffer.
        let blocked = tokio::time::timeout(
            std::time::Duration::from_millis(50),
            sink.write(b"two".to_vec(), false),
        )
        .await;
        assert!(blocked.is_err());
        assert!(started.try_recv().is_err());
        assert_eq!(&stream.next().await.unwrap().unwrap()[..], b"one");
        started.try_recv().unwrap();
        assert!(sink.is_idle());
    }

    #[tokio::test]
    async fn a_request_that_ended_closes_the_sink() {
        let (mut sink, stream, _) = body_channel(None).unwrap();
        drop(stream);
        assert_eq!(sink.write(b"x".to_vec(), false).await, Err(BodyClosed));
        assert_eq!(sink.finish().await, Ok(()));
    }

    #[tokio::test]
    async fn failing_the_sink_fails_the_body() {
        let (sink, mut stream, _) = body_channel(None).unwrap();
        sink.fail("Write to stream failed at document with id users/1.".to_owned())
            .await;
        let error = stream.next().await.unwrap().unwrap_err();
        assert!(error.to_string().contains("users/1"));
    }
}
