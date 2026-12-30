//! Per-original-flow application fence. No filesystem work on the data path.
use super::*;
use std::sync::{
    Mutex, Weak,
    atomic::{AtomicBool, Ordering},
};
use std::task::Waker;

pub(in crate::peer) struct Registry {
    entries: Mutex<Vec<Weak<Flow>>>,
    live: Arc<AtomicBool>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            entries: Mutex::default(),
            live: Arc::new(AtomicBool::new(true)),
        }
    }
}

pub(super) struct Flow {
    selected: ExitInfo,
    executor: DeviceId,
    actor: DeviceId,
    ticket: String,
    control: Arc<AtomicBool>,
    state: Mutex<State>,
}
#[derive(Default)]
struct State {
    retired: bool,
    io: Option<QuicIo>,
    prefix: Bytes,
    waker: Option<Waker>,
}
// Declare this before any administration guard: its wake callbacks run after
// those guards are released, including a failed durable save or partial retire.
#[derive(Default)]
pub(super) struct Wakes(Vec<Waker>);
impl Drop for Wakes {
    fn drop(&mut self) {
        for wake in self.0.drain(..) {
            wake.wake();
        }
    }
}

fn denied() -> std::io::Error {
    std::io::ErrorKind::PermissionDenied.into()
}
impl Registry {
    // Caller holds routing-admin.lock across current authorization and registration.
    pub(super) fn register(
        &self,
        selected: ExitInfo,
        executor: DeviceId,
        actor: DeviceId,
        ticket: &str,
    ) -> Result<Arc<Flow>> {
        let mut entries = self.entries.lock().map_err(|_| "exit registry poisoned")?;
        entries.retain(|entry| entry.strong_count() != 0);
        if !self.live.load(Ordering::Acquire) {
            return error("exit administration unavailable");
        }
        if entries.len() >= 4 {
            return error("exit flow capacity");
        }
        let flow = Arc::new(Flow {
            selected,
            executor,
            actor,
            ticket: khor_protocol::digest(ticket.as_bytes()),
            control: self.live.clone(),
            state: Mutex::new(State::default()),
        });
        entries.push(Arc::downgrade(&flow));
        Ok(flow)
    }
    pub(super) fn stop(&self, wakes: &mut Wakes) -> Result<()> {
        self.live.store(false, Ordering::Release);
        let entries = self.entries.lock().map_err(|_| "exit registry poisoned")?;
        for flow in entries.iter().filter_map(Weak::upgrade) {
            flow.retire(wakes)?;
        }
        Ok(())
    }

    // No disk access, network wait or ACK wait under the registry or flow lock.
    pub(super) fn reconcile(
        &self,
        resource: &str,
        executor: DeviceId,
        actor: DeviceId,
        keep: Option<(&ExitInfo, &str)>,
        wakes: &mut Wakes,
    ) -> Result<()> {
        let keep =
            keep.map(|(selected, ticket)| (selected, khor_protocol::digest(ticket.as_bytes())));
        let mut entries = self.entries.lock().map_err(|_| "exit registry poisoned")?;
        entries.retain(|entry| entry.strong_count() != 0);
        for flow in entries.iter().filter_map(Weak::upgrade) {
            if flow.selected.resource == resource
                && flow.executor == executor
                && flow.actor == actor
                && !keep.as_ref().is_some_and(|(selected, ticket)| {
                    flow.selected == **selected && flow.ticket == *ticket
                })
            {
                flow.retire(wakes)?;
            }
        }
        Ok(())
    }
}
impl Flow {
    fn lock(&self) -> std::io::Result<std::sync::MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| denied())
    }
    pub(super) fn check(&self) -> Result<()> {
        if self.lock()?.retired || !self.control.load(Ordering::Acquire) {
            return Err(denied().into());
        }
        Ok(())
    }
    fn retire(&self, wakes: &mut Wakes) -> Result<()> {
        let wake = {
            let mut state = self.lock()?;
            if state.retired {
                return Ok(());
            }
            state.retired = true;
            state.prefix = Bytes::new();
            if let Some(io) = &mut state.io {
                // Only this original HTTP stream, never the shared QUIC connection.
                let _ = io.send.reset(403u32.into());
                let _ = io.recv.stop(403u32.into());
            }
            state.waker.take()
        };
        if let Some(wake) = wake {
            wakes.0.push(wake);
        }
        Ok(())
    }
    pub(super) fn attach(self: &Arc<Self>, mut io: QuicIo, prefix: Bytes) -> Result<Native> {
        let mut state = self.lock()?;
        if state.retired || !self.control.load(Ordering::Acquire) {
            let _ = io.send.reset(403u32.into());
            let _ = io.recv.stop(403u32.into());
            return Err(denied().into());
        }
        if state.io.is_some() {
            return error("duplicate exit IO");
        }
        state.io = Some(io);
        state.prefix = prefix;
        Ok(Native(self.clone()))
    }
    pub(super) fn fence<T>(self: &Arc<Self>, inner: T) -> Fenced<T> {
        Fenced {
            flow: self.clone(),
            inner,
        }
    }
    fn poll<T>(
        &self,
        cx: &mut Context<'_>,
        work: impl FnOnce(&mut State, &mut Context<'_>) -> Poll<std::io::Result<T>>,
    ) -> Poll<std::io::Result<T>> {
        let mut state = match self.lock() {
            Ok(state) => state,
            Err(error) => return Poll::Ready(Err(error)),
        };
        if state.retired || !self.control.load(Ordering::Acquire) {
            return Poll::Ready(Err(denied()));
        }
        if state
            .waker
            .as_ref()
            .is_none_or(|waker| !waker.will_wake(cx.waker()))
        {
            state.waker = Some(cx.waker().clone());
        }
        // The commit barrier cannot pass an application IO poll in progress.
        work(&mut state, cx)
    }
}

pub(super) struct Native(Arc<Flow>);
impl AsyncRead for Native {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        self.0.poll(cx, |state, cx| {
            if !state.prefix.is_empty() && buf.remaining() != 0 {
                let count = state.prefix.len().min(buf.remaining());
                buf.put_slice(&state.prefix.split_to(count));
                return Poll::Ready(Ok(()));
            }
            let Some(io) = &mut state.io else {
                return Poll::Ready(Err(denied()));
            };
            Pin::new(&mut io.recv).poll_read(cx, buf)
        })
    }
}
impl AsyncWrite for Native {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        self.0.poll(cx, |state, cx| {
            let Some(io) = &mut state.io else {
                return Poll::Ready(Err(denied()));
            };
            AsyncWrite::poll_write(Pin::new(&mut io.send), cx, buf)
        })
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        self.0.poll(cx, |state, cx| {
            let Some(io) = &mut state.io else {
                return Poll::Ready(Err(denied()));
            };
            Pin::new(io).poll_flush(cx)
        })
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        self.0.poll(cx, |state, cx| {
            let Some(io) = &mut state.io else {
                return Poll::Ready(Err(denied()));
            };
            Pin::new(io).poll_shutdown(cx)
        })
    }
}

pub(super) struct Fenced<T> {
    flow: Arc<Flow>,
    inner: T,
}
impl<T: AsyncRead + Unpin> AsyncRead for Fenced<T> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        this.flow
            .poll(cx, |_, cx| Pin::new(&mut this.inner).poll_read(cx, buf))
    }
}
impl<T: AsyncWrite + Unpin> AsyncWrite for Fenced<T> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        this.flow
            .poll(cx, |_, cx| Pin::new(&mut this.inner).poll_write(cx, buf))
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        this.flow
            .poll(cx, |_, cx| Pin::new(&mut this.inner).poll_flush(cx))
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        this.flow
            .poll(cx, |_, cx| Pin::new(&mut this.inner).poll_shutdown(cx))
    }
}
