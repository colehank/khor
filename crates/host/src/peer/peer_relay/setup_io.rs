//! A-only setup overlap. No business exists before Ready plus the inner handshake.
//! Before Ready, at most two native Initial frames and 4 KiB can queue.
//! Only the existing carrier length prefix is inspected, never QUIC payloads.
use super::*;
use std::{
    future::Future,
    io,
    pin::Pin,
    sync::Mutex,
    task::{Context, Poll, Waker},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::oneshot;
use tokio::time::{Instant as Deadline, Sleep};

const FRAME: usize = 16 * 1024;
const PREFETCH_FRAMES: usize = 2;
const PREFETCH_BYTES: usize = 4096;
#[derive(Clone, Copy)]
enum State {
    Pending,
    Ready(Deadline),
    Failed,
}
struct Shared {
    state: State,
    writer: Option<Waker>,
}
#[derive(Clone)]
struct Gate(Arc<Mutex<Shared>>);
impl Gate {
    fn set(&self, state: State) {
        let wake = {
            let mut shared = self.0.lock().unwrap_or_else(|e| e.into_inner());
            shared.state = state;
            shared.writer.take()
        };
        if let Some(wake) = wake {
            wake.wake();
        }
    }
    fn state(&self, cx: &Context<'_>) -> State {
        let mut shared = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(shared.state, State::Pending) {
            shared.writer = Some(cx.waker().clone());
        }
        shared.state
    }
}

fn failed() -> io::Error {
    io::Error::other("carrier setup not admitted")
}
fn clock(
    deadline: Deadline,
    timer: &mut Option<Pin<Box<Sleep>>>,
    cx: &mut Context<'_>,
) -> io::Result<()> {
    let sleep = timer.get_or_insert_with(|| Box::pin(tokio::time::sleep_until(deadline)));
    if Deadline::now() >= deadline || sleep.as_mut().poll(cx).is_ready() {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "carrier grant expired",
        ));
    }
    Ok(())
}

pub(super) struct ReadyRead<R, F> {
    pending: Option<Pin<Box<F>>>,
    reader: Option<R>,
    gate: Gate,
    admitted: Option<oneshot::Sender<Result<()>>>,
    timer: Option<Pin<Box<Sleep>>>,
}
impl<R, F> Drop for ReadyRead<R, F> {
    fn drop(&mut self) {
        self.gate.set(State::Failed);
    }
}
impl<R, F> AsyncRead for ReadyRead<R, F>
where
    R: AsyncRead + Unpin,
    F: Future<Output = Result<(R, Deadline)>>,
{
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if let Some(pending) = &mut this.pending {
            let result = std::task::ready!(pending.as_mut().poll(cx));
            this.pending = None;
            match result {
                Ok((reader, deadline)) if Deadline::now() < deadline => {
                    this.reader = Some(reader);
                    this.gate.set(State::Ready(deadline));
                    if let Some(admitted) = this.admitted.take() {
                        let _ = admitted.send(Ok(()));
                    }
                }
                result => {
                    this.gate.set(State::Failed);
                    if let Some(admitted) = this.admitted.take() {
                        let error = result
                            .err()
                            .unwrap_or_else(|| "forwarding expired before admission".into());
                        let _ = admitted.send(Err(error));
                    }
                    return Poll::Ready(Err(failed()));
                }
            }
        }
        match this.gate.state(cx) {
            State::Ready(deadline) => {
                clock(deadline, &mut this.timer, cx)?;
                Pin::new(this.reader.as_mut().ok_or_else(failed)?).poll_read(cx, buf)
            }
            _ => Poll::Ready(Err(failed())),
        }
    }
}

pub(super) struct InitialWrite<W> {
    writer: W,
    gate: Gate,
    prefix: [u8; 2],
    prefix_written: usize,
    body_written: usize,
    prefetched_frames: usize,
    prefetched_bytes: usize,
    timer: Option<Pin<Box<Sleep>>>,
}
impl<W: AsyncWrite + Unpin> AsyncWrite for InitialWrite<W> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match this.gate.state(cx) {
            State::Failed => Poll::Ready(Err(failed())),
            State::Ready(deadline) => {
                clock(deadline, &mut this.timer, cx)?;
                Pin::new(&mut this.writer).poll_write(cx, bytes)
            }
            State::Pending => {
                if bytes.is_empty() {
                    return Poll::Ready(Ok(0));
                }
                if this.prefetched_frames == PREFETCH_FRAMES
                    || this.prefetched_bytes == PREFETCH_BYTES
                {
                    return Poll::Pending;
                }
                let available = (PREFETCH_BYTES - this.prefetched_bytes).min(bytes.len());
                if this.prefix_written < 2 {
                    let count = available.min(2 - this.prefix_written);
                    let written = std::task::ready!(
                        Pin::new(&mut this.writer).poll_write(cx, &bytes[..count])
                    )?;
                    this.prefix[this.prefix_written..this.prefix_written + written]
                        .copy_from_slice(&bytes[..written]);
                    this.prefix_written += written;
                    this.prefetched_bytes += written;
                    return Poll::Ready(Ok(written));
                }
                let length = u16::from_be_bytes(this.prefix) as usize;
                if length == 0 || length > FRAME {
                    return Poll::Ready(Err(io::Error::other("Initial frame limit")));
                }
                let count = available.min(length - this.body_written);
                let written =
                    std::task::ready!(Pin::new(&mut this.writer).poll_write(cx, &bytes[..count]))?;
                this.body_written += written;
                this.prefetched_bytes += written;
                if this.body_written == length {
                    this.prefetched_frames += 1;
                    this.prefix_written = 0;
                    this.body_written = 0;
                }
                Poll::Ready(Ok(written))
            }
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        match this.gate.state(cx) {
            State::Failed => return Poll::Ready(Err(failed())),
            State::Ready(deadline) => clock(deadline, &mut this.timer, cx)?,
            State::Pending => {}
        }
        Pin::new(&mut this.writer).poll_flush(cx)
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        match this.gate.state(cx) {
            State::Failed => return Poll::Ready(Err(failed())),
            State::Ready(deadline) => clock(deadline, &mut this.timer, cx)?,
            State::Pending => {}
        }
        Pin::new(&mut this.writer).poll_shutdown(cx)
    }
}
pub(super) fn prepare<R, W, F>(
    pending: F,
    writer: W,
) -> (
    ReadyRead<R, F>,
    InitialWrite<W>,
    oneshot::Receiver<Result<()>>,
)
where
    F: Future<Output = Result<(R, Deadline)>>,
{
    let gate = Gate(Arc::new(Mutex::new(Shared {
        state: State::Pending,
        writer: None,
    })));
    let (admitted, ready) = oneshot::channel();
    (
        ReadyRead {
            pending: Some(Box::pin(pending)),
            reader: None,
            gate: gate.clone(),
            admitted: Some(admitted),
            timer: None,
        },
        InitialWrite {
            writer,
            gate,
            prefix: [0; 2],
            prefix_written: 0,
            body_written: 0,
            prefetched_frames: 0,
            prefetched_bytes: 0,
            timer: None,
        },
        ready,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[cfg(unix)] // Creates a local Unix forwarding service identity.
    #[tokio::test]
    async fn cancelling_the_admission_owner_releases_its_io_permit_and_adapter_slot() {
        let directory = tempfile::tempdir().unwrap();
        let host = PeerHost::initialize(&directory.path().join("source")).unwrap();
        let target = PeerHost::initialize(&directory.path().join("target"))
            .unwrap()
            .id();
        let endpoint =
            khor_network::p2p::carrier::CarrierEndpoint::bind(&host.identity().await.unwrap())
                .await
                .unwrap();
        let io = Arc::new(tokio::sync::Semaphore::new(1));
        let pending_io = io.clone();
        let (started, waiting) = oneshot::channel();
        let (writer, _remote) = tokio::io::duplex(16);
        let (reader, writer, admitted) = prepare(
            async move {
                let _permit = pending_io.acquire_owned().await?;
                let _ = started.send(());
                std::future::pending::<Result<(tokio::io::DuplexStream, Deadline)>>().await
            },
            writer,
        );
        let owner = endpoint
            .links()
            .attach(target, None, reader, writer, Duration::from_millis(MAX_TTL))
            .unwrap();
        waiting.await.unwrap();
        assert_eq!(io.available_permits(), 0);
        drop(admitted);
        owner.close().await.unwrap();
        let permit = tokio::time::timeout(Duration::from_millis(200), io.acquire_owned())
            .await
            .unwrap()
            .unwrap();
        drop(permit);
        let (reader, _reader_peer) = tokio::io::duplex(16);
        let (writer, _writer_peer) = tokio::io::duplex(16);
        let replacement = endpoint
            .links()
            .attach(target, None, reader, writer, Duration::from_secs(1))
            .unwrap();
        replacement.close().await.unwrap();
        endpoint.close().await.unwrap();
    }

    #[tokio::test]
    async fn dropping_ready_read_wakes_the_writer_blocked_after_initial() {
        let (writer, _remote) = tokio::io::duplex(4096);
        let (reader, mut writer, admitted) = prepare(
            std::future::pending::<Result<(tokio::io::DuplexStream, Deadline)>>(),
            writer,
        );
        writer.write_all(&[0, 1, 6, 0, 1, 6]).await.unwrap();
        let pending = tokio::spawn(async move { writer.write_all(&[0, 1, 7]).await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!pending.is_finished());
        drop(reader);
        assert!(admitted.await.is_err());
        assert!(
            tokio::time::timeout(Duration::from_millis(200), pending)
                .await
                .unwrap()
                .unwrap()
                .is_err()
        );
    }

    #[tokio::test]
    async fn byte_budget_also_bounds_an_oversized_native_initial_before_ready() {
        let (writer, mut remote) = tokio::io::duplex(8192);
        let (reader, mut writer, admitted) = prepare(
            std::future::pending::<Result<(tokio::io::DuplexStream, Deadline)>>(),
            writer,
        );
        let mut bytes = vec![0x55; 5002];
        bytes[..2].copy_from_slice(&5000u16.to_be_bytes());
        let pending = tokio::spawn(async move { writer.write_all(&bytes).await });
        let mut observed = vec![0; PREFETCH_BYTES];
        remote.read_exact(&mut observed).await.unwrap();
        assert_eq!(&observed[..2], &5000u16.to_be_bytes());
        assert!(
            tokio::time::timeout(Duration::from_millis(20), remote.read_u8())
                .await
                .is_err()
        );
        assert!(!pending.is_finished());
        drop(reader);
        assert!(admitted.await.is_err());
        assert!(
            tokio::time::timeout(Duration::from_millis(200), pending)
                .await
                .unwrap()
                .unwrap()
                .is_err()
        );
    }

    #[cfg(unix)] // Creates a local Unix forwarding service identity.
    #[tokio::test]
    async fn short_ready_expiry_reclaims_all_silent_adapter_slots_despite_maximum_outer_lease() {
        let directory = tempfile::tempdir().unwrap();
        let host = PeerHost::initialize(&directory.path().join("source")).unwrap();
        let identity = host.identity().await.unwrap();
        let endpoint = khor_network::p2p::carrier::CarrierEndpoint::bind(&identity)
            .await
            .unwrap();
        let mut targets = Vec::new();
        let mut old = Vec::new();
        let mut peers = Vec::new();
        for i in 0..8 {
            let target = PeerHost::initialize(&directory.path().join(format!("target-{i}")))
                .unwrap()
                .id();
            targets.push(target);
            let (incoming, source) = tokio::io::duplex(16);
            let (writer, remote) = tokio::io::duplex(16);
            peers.push((source, remote));
            let (reader, writer, admitted) = prepare(
                async move { Ok((incoming, Deadline::now() + Duration::from_millis(50))) },
                writer,
            );
            old.push(
                endpoint
                    .links()
                    .attach(target, None, reader, writer, Duration::from_millis(MAX_TTL))
                    .unwrap(),
            );
            admitted.await.unwrap().unwrap();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        let mut fresh = Vec::new();
        for target in targets {
            let (reader, hold_read) = tokio::io::duplex(16);
            let (writer, hold_write) = tokio::io::duplex(16);
            peers.push((hold_read, hold_write));
            fresh.push(
                endpoint
                    .links()
                    .attach(target, None, reader, writer, Duration::from_secs(1))
                    .unwrap(),
            );
        }
        // Keep all expired owners alive: neither Drop nor explicit close is
        // allowed to hide failure of the short Ready deadline to free slots.
        for attachment in fresh {
            attachment.close().await.unwrap();
        }
        for attachment in old {
            attachment.close().await.unwrap();
        }
        endpoint.close().await.unwrap();
    }

    #[tokio::test]
    async fn only_bounded_initial_frames_precede_real_ready_and_original_error_survives() {
        let (wire, mut remote) = tokio::io::duplex(4096);
        let (incoming, _source) = tokio::io::duplex(16);
        let (allow, allowed) = oneshot::channel::<()>();
        let (mut reader, mut writer, admitted) = prepare(
            async move {
                allowed.await?;
                error::<(tokio::io::DuplexStream, Deadline)>("original upstream refusal")
            },
            wire,
        );
        // Keep the concrete reader type, but no payload is delivered on failure.
        drop(incoming);
        let read = tokio::spawn(async move { reader.read_u8().await });
        writer.write_all(&[0, 3, 1, 2, 3, 0, 1, 5]).await.unwrap();
        writer.flush().await.unwrap();
        let mut first = [0; 8];
        remote.read_exact(&mut first).await.unwrap();
        assert_eq!(first, [0, 3, 1, 2, 3, 0, 1, 5]);
        assert!(
            tokio::time::timeout(Duration::from_millis(20), writer.write_all(&[0, 1, 4]))
                .await
                .is_err()
        );
        allow.send(()).unwrap();
        assert_eq!(
            admitted.await.unwrap().unwrap_err().to_string(),
            "original upstream refusal"
        );
        assert!(read.await.unwrap().is_err());
        assert!(writer.write_all(&[0, 1, 4]).await.is_err());
    }

    #[tokio::test]
    async fn ready_releases_second_frame_but_fixed_expiry_stops_blocked_io_and_flush() {
        let (wire, mut remote) = tokio::io::duplex(4096);
        let (incoming, mut source) = tokio::io::duplex(16);
        let (allow, allowed) = oneshot::channel::<()>();
        let (mut reader, mut writer, admitted) = prepare(
            async move {
                allowed.await?;
                Ok((incoming, Deadline::now() + Duration::from_millis(80)))
            },
            wire,
        );
        let read = tokio::spawn(async move { reader.read_u8().await });
        writer.write_all(&[0, 1, 1]).await.unwrap();
        allow.send(()).unwrap();
        admitted.await.unwrap().unwrap();
        writer.write_all(&[0, 1, 2]).await.unwrap();
        writer.flush().await.unwrap();
        let mut frames = [0; 6];
        remote.read_exact(&mut frames).await.unwrap();
        assert_eq!(frames, [0, 1, 1, 0, 1, 2]);
        let error = tokio::time::timeout(Duration::from_secs(1), read)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(writer.write_all(&[0, 1, 3]).await.is_err());
        assert!(writer.flush().await.is_err());
        assert!(writer.shutdown().await.is_err());
        source.write_all(&[9]).await.unwrap_err();
    }
}
