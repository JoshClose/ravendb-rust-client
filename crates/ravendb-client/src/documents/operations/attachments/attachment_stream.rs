//! Port of `Raven.Client/Documents/Operations/Attachments/AttachmentStream.cs` and
//! `AttachmentResult.cs`.

use super::AttachmentDetails;
use crate::exceptions::Result;
use bytes::{Bytes, BytesMut};
use futures_util::stream::BoxStream;
use futures_util::{Stream, StreamExt};
use std::fmt;
use std::io;
use std::pin::Pin;
use std::sync::{Mutex, PoisonError};
use std::task::{Context, Poll, ready};
use tokio::io::{AsyncRead, ReadBuf};

/// Port of `AttachmentResult`: an attachment read with
/// [`GetAttachmentOperation`](super::GetAttachmentOperation), its details and its content.
///
/// The content is streamed from the HTTP response, which holds a connection until the
/// stream is read to the end or dropped. Read it (or drop it) promptly.
#[derive(Debug)]
#[non_exhaustive]
pub struct AttachmentResult {
    /// The attachment's details, read from the response headers.
    pub details: AttachmentDetails,
    /// The content.
    pub stream: AttachmentStream,
}

/// Port of `AttachmentStream`: the content of an attachment, read from the HTTP response while
/// it arrives.
///
/// Read it as a [`Stream`] of chunks, as an [`AsyncRead`], or whole with
/// [`bytes`](Self::bytes). The response holds an HTTP connection until the stream is read to
/// the end or dropped.
///
/// C# wraps the response stream in a `StreamWithTimeout`, which fails a read that waits too
/// long for data. That is not ported: the request timeout covers the response headers, and a
/// caller who wants a deadline for the content wraps the read in `tokio::time::timeout`.
pub struct AttachmentStream {
    // A mutex only to make the stream `Sync`; it is only reached through `&mut self`
    // (`get_mut`), so it is never locked.
    inner: Mutex<BoxStream<'static, Result<Bytes>>>,
    pending: Bytes,
}

impl AttachmentStream {
    pub(crate) fn new(stream: impl Stream<Item = Result<Bytes>> + Send + 'static) -> Self {
        Self {
            inner: Mutex::new(stream.boxed()),
            pending: Bytes::new(),
        }
    }

    /// Reads the rest of the content into memory.
    pub async fn bytes(mut self) -> Result<Bytes> {
        let mut content = BytesMut::new();
        while let Some(chunk) = self.next().await {
            content.extend_from_slice(&chunk?);
        }
        Ok(content.freeze())
    }

    fn poll_inner(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Bytes>>> {
        self.inner
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .poll_next_unpin(cx)
    }
}

impl Stream for AttachmentStream {
    type Item = Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if !this.pending.is_empty() {
            return Poll::Ready(Some(Ok(std::mem::take(&mut this.pending))));
        }
        this.poll_inner(cx)
    }
}

impl AsyncRead for AttachmentStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        loop {
            if !this.pending.is_empty() {
                let count = this.pending.len().min(buf.remaining());
                buf.put_slice(&this.pending.split_to(count));
                return Poll::Ready(Ok(()));
            }
            match ready!(this.poll_inner(cx)) {
                Some(Ok(chunk)) => this.pending = chunk,
                Some(Err(error)) => return Poll::Ready(Err(io::Error::other(error))),
                None => return Poll::Ready(Ok(())),
            }
        }
    }
}

impl fmt::Debug for AttachmentStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttachmentStream").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exceptions::Error;
    use futures_util::stream;

    fn chunks(parts: &[&'static [u8]]) -> AttachmentStream {
        let parts: Vec<Result<Bytes>> = parts.iter().map(|p| Ok(Bytes::from_static(p))).collect();
        AttachmentStream::new(stream::iter(parts))
    }

    fn read_all(mut stream: AttachmentStream, size: usize) -> Vec<u8> {
        let waker = futures_util::task::noop_waker();
        let mut cx = Context::from_waker(&waker);
        let mut content = Vec::new();
        loop {
            let mut buffer = vec![0; size];
            let mut buf = ReadBuf::new(&mut buffer);
            match Pin::new(&mut stream).poll_read(&mut cx, &mut buf) {
                Poll::Ready(Ok(())) if buf.filled().is_empty() => return content,
                Poll::Ready(Ok(())) => content.extend_from_slice(buf.filled()),
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn reads_whole() {
        let stream = chunks(&[b"he", b"", b"llo"]);
        assert_eq!(&stream.bytes().await.unwrap()[..], b"hello");
    }

    #[test]
    fn reads_through_small_buffers() {
        assert_eq!(
            read_all(chunks(&[b"hello", b"", b" world"]), 2),
            b"hello world"
        );
        assert_eq!(read_all(chunks(&[]), 2), b"");
    }

    #[tokio::test]
    async fn passes_errors_on() {
        let parts: Vec<Result<Bytes>> = vec![
            Ok(Bytes::from_static(b"a")),
            Err(Error::invalid_operation("broken")),
        ];
        let stream = AttachmentStream::new(stream::iter(parts));
        assert!(stream.bytes().await.is_err());
    }

    #[test]
    fn is_send_and_sync() {
        fn check<T: Send + Sync>() {}
        check::<AttachmentStream>();
        check::<AttachmentResult>();
    }
}
