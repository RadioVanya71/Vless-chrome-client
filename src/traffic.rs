use std::{
    io::{self, IoSlice},
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc,
    },
    task::{ready, Context, Poll},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Clone, Default)]
pub struct Traffic {
    pub(crate) vpn: Arc<Counters>,
    pub(crate) direct: Arc<Counters>,
}

#[derive(Default)]
pub(crate) struct Counters {
    uploaded: AtomicU64,
    downloaded: AtomicU64,
}

#[derive(Clone, Copy, Default)]
pub struct Rate {
    pub upload: f64,
    pub download: f64,
}

#[derive(Default)]
pub struct Rates {
    pub vpn: Rate,
    pub direct: Rate,
}

impl Traffic {
    pub fn sample(&self, elapsed: Duration) -> Rates {
        let seconds = elapsed.as_secs_f64();
        Rates {
            vpn: self.vpn.sample(seconds),
            direct: self.direct.sample(seconds),
        }
    }
}

impl Counters {
    fn sample(&self, seconds: f64) -> Rate {
        Rate {
            upload: self.uploaded.swap(0, Relaxed) as f64 / seconds,
            download: self.downloaded.swap(0, Relaxed) as f64 / seconds,
        }
    }
}

/// Count bytes at the upstream socket, after SOCKS negotiation and route selection.
pub(crate) struct Metered<T> {
    stream: T,
    counters: Arc<Counters>,
}

impl<T> Metered<T> {
    pub(crate) fn new(stream: T, counters: Arc<Counters>) -> Self {
        Self { stream, counters }
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for Metered<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        ready!(Pin::new(&mut self.stream).poll_read(cx, buf))?;
        self.counters
            .downloaded
            .fetch_add((buf.filled().len() - before) as u64, Relaxed);
        Poll::Ready(Ok(()))
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Metered<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let sent = ready!(Pin::new(&mut self.stream).poll_write(cx, bytes))?;
        self.counters.uploaded.fetch_add(sent as u64, Relaxed);
        Poll::Ready(Ok(sent))
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let sent = ready!(Pin::new(&mut self.stream).poll_write_vectored(cx, bytes))?;
        self.counters.uploaded.fetch_add(sent as u64, Relaxed);
        Poll::Ready(Ok(sent))
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
