//! Bounded datagrams over an already authorized byte stream.
//!
//! Adapted from Khor 609cf5c1c `crates/net/src/carry.rs`. iroh still implements
//! the inner QUIC connection and authenticates its final endpoint identity.
//! This adapter does not grant forwarding or session access. Host must authorize
//! both outer legs before attaching and drop the attachment on revocation.
use iroh::endpoint::transports::{
    CustomEndpoint, CustomSender, CustomTransport, RecvInfo, Transmit,
};
use iroh::{EndpointId, TransportAddr};
use iroh_base::CustomAddr;
use std::{
    collections::HashMap,
    io,
    sync::{Arc, Mutex, Weak},
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{Semaphore, mpsc, oneshot},
};

const TRANSPORT: u64 = 0x6b68_6f72;
const MAX_LINKS: usize = 8;
const QUEUE: usize = 32;
const MAX_FRAME: usize = 16 * 1024;
const MAX_LEASE: Duration = Duration::from_secs(300);

#[cfg(feature = "ssh-carrier")]
const SSH_TRANSPORT: u64 = 0x6b68_7373;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    PeerRelay,
    #[cfg(feature = "ssh-carrier")]
    Ssh,
}
impl Kind {
    fn id(self) -> u64 {
        match self {
            Self::PeerRelay => TRANSPORT,
            #[cfg(feature = "ssh-carrier")]
            Self::Ssh => SSH_TRANSPORT,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::PeerRelay => "peer_relay",
            #[cfg(feature = "ssh-carrier")]
            Self::Ssh => "ssh",
        }
    }
    fn address(self, id: EndpointId) -> CustomAddr {
        CustomAddr::from((self.id(), &id.as_bytes()[..]))
    }
}
pub fn address(id: EndpointId) -> TransportAddr {
    TransportAddr::Custom(Kind::PeerRelay.address(id))
}
#[cfg(feature = "ssh-carrier")]
pub fn ssh_address(id: EndpointId) -> TransportAddr {
    TransportAddr::Custom(Kind::Ssh.address(id))
}
fn address_kind(address: &CustomAddr) -> Option<Kind> {
    match address.id() {
        TRANSPORT => Some(Kind::PeerRelay),
        #[cfg(feature = "ssh-carrier")]
        SSH_TRANSPORT => Some(Kind::Ssh),
        _ => None,
    }
}
pub(super) fn is_address(address: &CustomAddr) -> bool {
    peer(address).is_some()
}
pub(super) fn kind(address: &CustomAddr) -> Option<&'static str> {
    peer(address)?;
    Some(address_kind(address)?.name())
}
fn peer(address: &CustomAddr) -> Option<EndpointId> {
    address_kind(address)?;
    EndpointId::from_bytes(address.data().try_into().ok()?).ok()
}

/// An explicit carrier-only business endpoint. It has no IP socket, Relay or
/// address lookup, and accepts only the existing terminal ALPN. Its identity
/// remains the owner's normal device identity. Host owns forwarding admission.
pub struct CarrierEndpoint {
    endpoint: iroh::Endpoint,
    links: Links,
    closing: tokio::sync::Mutex<()>,
}
impl CarrierEndpoint {
    #[cfg(feature = "ssh-carrier")]
    pub async fn bind_ssh(identity: &super::Identity) -> super::Result<Self> {
        Self::bind_kind(identity, Kind::Ssh).await
    }
    pub async fn bind(identity: &super::Identity) -> super::Result<Self> {
        Self::bind_kind(identity, Kind::PeerRelay).await
    }
    async fn bind_kind(identity: &super::Identity, kind: Kind) -> super::Result<Self> {
        let links = Links::with_kind(identity.id(), kind);
        let endpoint = tokio::time::timeout(
            super::WITHIN,
            iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
                .secret_key(identity.key())
                .keylog(false)
                .clear_address_lookup()
                .clear_ip_transports()
                .relay_mode(iroh::RelayMode::Disabled)
                .add_custom_transport(links.transport())
                .transport_config(super::stream_config(false))
                .alpns(vec![super::TERMINAL_ALPN.to_vec()])
                .bind(),
        )
        .await??;
        if !endpoint.bound_sockets().is_empty() || endpoint.addr().relay_urls().next().is_some() {
            super::close_failed(endpoint);
            return super::error("carrier-only endpoint enabled an unexpected transport");
        }
        Ok(Self {
            endpoint,
            links,
            closing: tokio::sync::Mutex::new(()),
        })
    }
    pub fn id(&self) -> EndpointId {
        self.endpoint.id()
    }
    pub fn links(&self) -> &Links {
        &self.links
    }
    pub async fn incoming(&self) -> Option<super::Incoming> {
        self.endpoint.accept().await
    }
    pub async fn close(&self) -> super::Result<()> {
        self.finish_close().await
    }
    /// An owned retirement task must drive this to completion and retain the
    /// node slot. Bounded QUIC drain never certifies an outstanding reply.
    pub async fn finish_close(&self) -> super::Result<()> {
        let _closing = self.closing.lock().await;
        self.endpoint
            .close_with_drain_timeout(Duration::from_secs(1))
            .await;
        self.links.shutdown().await?;
        Ok(())
    }
    pub async fn connect_terminal(
        &self,
        target: EndpointId,
    ) -> super::Result<super::OpenedConnection> {
        let serial = self
            .links
            .lock()
            .links
            .get(&target)
            .filter(|link| tokio::time::Instant::now() < link.deadline)
            .map(|link| link.serial);
        let Some(serial) = serial else {
            return super::error("target has no current carrier");
        };
        let hint = iroh::EndpointAddr::new(target)
            .with_addrs([TransportAddr::Custom(self.links.0.kind.address(target))]);
        let connection = tokio::time::timeout(
            super::WITHIN,
            self.endpoint.connect(hint, super::TERMINAL_ALPN),
        )
        .await??;
        if !self.links.current(target, serial) || self.endpoint.is_closed()
            || connection.remote_id() != target || connection.paths().is_empty()
            || connection.paths().iter().any(|path|
                !matches!(path.remote_addr(), TransportAddr::Custom(custom) if address_kind(custom)==Some(self.links.0.kind) && peer(custom)==Some(target))) {
            connection.close(1u32.into(), b"carrier identity or path mismatch");
            return super::error("carrier identity or path mismatch");
        }
        Ok(super::OpenedConnection {
            connection,
            _owner: None,
            recovery: None,
            delivery_progress: std::sync::atomic::AtomicU64::new(0),
            transport: super::TransportInfo {
                business_reply: None,
                isolated: false,
                local_addresses: Vec::new(),
                mode: self.links.0.kind.name(),
                paths: Vec::new(),
                address_discovery: None,
                recoveries: 0,
                probe_attempts: 0,
            },
            config: super::NetworkConfig::default(),
        })
    }
}
impl Drop for CarrierEndpoint {
    fn drop(&mut self) {
        self.links.stop();
    }
}

#[derive(Debug)]
struct Frame {
    peer: EndpointId,
    serial: u64,
    bytes: Vec<u8>,
}
#[derive(Debug)]
struct Link {
    serial: u64,
    deadline: tokio::time::Instant,
    out: mpsc::Sender<Vec<u8>>,
    _stop: oneshot::Sender<()>,
}
#[derive(Debug, Default)]
struct State {
    links: HashMap<EndpointId, Link>,
    inbox: Option<mpsc::Sender<Frame>>,
    serial: u64,
    dropped: u64,
    closed: bool,
}
#[derive(Debug)]
struct Inner {
    me: EndpointId,
    kind: Kind,
    state: Mutex<State>,
    addresses: n0_watcher::Watchable<Vec<CustomAddr>>,
    slots: Arc<Semaphore>,
    #[cfg(test)]
    after_ack: Mutex<Option<Arc<tokio::sync::Notify>>>,
}
/// Register once on the inner iroh Endpoint. No sockets, discovery or public
/// facilities are created by this factory.
#[derive(Debug, Clone)]
pub struct Links(Arc<Inner>);

/// Owns exactly one generation. Drop cancels even a blocked stream writer.
/// Await `close` before reporting that manual forwarding has stopped.
#[derive(Debug)]
pub struct Attachment {
    links: Weak<Inner>,
    peer: EndpointId,
    serial: u64,
    ended: oneshot::Receiver<()>,
    ended_ack: Option<bool>,
}
impl Attachment {
    pub fn serial(&self) -> u64 {
        self.serial
    }
    /// Observe this exact generation's real IO retirement without detaching it.
    /// Cancellation leaves the observation/owner intact; close can reuse its ack.
    pub async fn closed(&mut self) -> io::Result<()> {
        let acknowledged = match self.ended_ack {
            Some(value) => value,
            None => {
                let value = (&mut self.ended).await.is_ok();
                self.ended_ack = Some(value);
                value
            }
        };
        if acknowledged {
            Ok(())
        } else {
            Err(io::Error::other(
                "carrier task ended without acknowledgement",
            ))
        }
    }
    pub async fn close(mut self) -> io::Result<()> {
        self.detach();
        tokio::time::timeout(Duration::from_millis(500), self.closed())
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "carrier close deadline"))??;
        Ok(())
    }
    fn detach(&self) {
        if let Some(inner) = self.links.upgrade() {
            let mut state = inner.state.lock().unwrap_or_else(|p| p.into_inner());
            if state
                .links
                .get(&self.peer)
                .is_some_and(|link| link.serial == self.serial)
            {
                state.links.remove(&self.peer);
            }
        }
    }
}
impl Drop for Attachment {
    fn drop(&mut self) {
        self.detach();
    }
}

impl Links {
    pub fn new(me: EndpointId) -> Self {
        Self::with_kind(me, Kind::PeerRelay)
    }
    #[cfg(feature = "ssh-carrier")]
    pub fn new_ssh(me: EndpointId) -> Self {
        Self::with_kind(me, Kind::Ssh)
    }
    fn with_kind(me: EndpointId, kind: Kind) -> Self {
        Self(Arc::new(Inner {
            me,
            kind,
            state: Mutex::default(),
            addresses: n0_watcher::Watchable::new(vec![kind.address(me)]),
            slots: Arc::new(Semaphore::new(MAX_LINKS)),
            #[cfg(test)]
            after_ack: Mutex::default(),
        }))
    }
    pub fn transport(&self) -> Arc<dyn CustomTransport> {
        Arc::new(self.clone())
    }
    pub fn active(&self) -> usize {
        self.lock().links.len()
    }
    pub fn dropped(&self) -> u64 {
        self.lock().dropped
    }
    fn stop(&self) {
        let mut state = self.lock();
        state.closed = true;
        state.links.clear();
    }
    /// Permanent manual shutdown. Confirmation means no carrier IO task keeps
    /// a slot; a stopped factory cannot silently bind again or admit new links.
    pub async fn shutdown(&self) -> io::Result<()> {
        self.stop();
        let permits = tokio::time::timeout(
            Duration::from_millis(500),
            self.0.slots.clone().acquire_many_owned(MAX_LINKS as u32),
        )
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "carrier shutdown deadline"))?
        .map_err(|_| io::Error::other("carrier capacity closed"))?;
        drop(permits);
        Ok(())
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn current(&self, target: EndpointId, serial: u64) -> bool {
        self.lock().links.get(&target).is_some_and(|link| {
            link.serial == serial && tokio::time::Instant::now() < link.deadline
        })
    }
    /// Replace only the exact owner observed by the authorized caller. `None`
    /// requires no existing carrier. A failed admission leaves it untouched.
    /// The deadline is fixed at admission; traffic cannot extend authorization.
    pub fn attach<R, W>(
        &self,
        target: EndpointId,
        expected: Option<u64>,
        reader: R,
        writer: W,
        lifetime: Duration,
    ) -> io::Result<Attachment>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        if target == self.0.me || lifetime.is_zero() || lifetime > MAX_LEASE {
            return Err(io::Error::other("invalid carrier admission"));
        }
        let deadline = tokio::time::Instant::now() + lifetime;
        // Retiring tasks retain their slot until their reader and writer drop.
        let permit = self
            .0
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| io::Error::other("carrier capacity exhausted"))?;
        let (out, rx) = mpsc::channel(QUEUE);
        let (stop, stopped) = oneshot::channel();
        let serial = {
            let mut state = self.lock();
            if state.closed || state.inbox.is_none() {
                return Err(io::Error::other("carrier endpoint not bound"));
            }
            if state.links.get(&target).map(|l| l.serial) != expected {
                return Err(io::Error::other("carrier owner changed"));
            }
            if expected.is_none() && state.links.len() >= MAX_LINKS {
                return Err(io::Error::other("carrier capacity exhausted"));
            }
            state.serial = state
                .serial
                .checked_add(1)
                .ok_or_else(|| io::Error::other("carrier generation exhausted"))?;
            let serial = state.serial;
            state.links.insert(
                target,
                Link {
                    serial,
                    deadline,
                    out,
                    _stop: stop,
                },
            );
            serial
        };
        let (done, ended) = oneshot::channel();
        let links = self.clone();
        tokio::spawn(async move {
            tokio::select! {
                biased;
                _ = stopped => {},
                _ = tokio::time::sleep_until(deadline) => {},
                _ = links.read_frames(target, serial, reader) => {},
                _ = write_frames(rx, writer, &links, target, serial) => {},
            }
            {
                let mut state = links.lock();
                if state
                    .links
                    .get(&target)
                    .is_some_and(|link| link.serial == serial)
                {
                    state.links.remove(&target);
                }
            }
            // Both IO futures have dropped before the slot is returned. An
            // acknowledged close must already allow immediate replacement.
            drop(permit);
            let _ = done.send(());
            #[cfg(test)]
            {
                let pause = links.0.after_ack.lock().unwrap().take();
                if let Some(pause) = pause {
                    pause.notified().await;
                }
            }
        });
        Ok(Attachment {
            links: Arc::downgrade(&self.0),
            peer: target,
            serial,
            ended,
            ended_ack: None,
        })
    }
    async fn read_frames<R: AsyncRead + Unpin>(
        &self,
        target: EndpointId,
        serial: u64,
        mut reader: R,
    ) {
        let mut batch = 0;
        loop {
            let Ok(length) = reader.read_u16().await else {
                return;
            };
            if length == 0 || usize::from(length) > MAX_FRAME {
                return;
            }
            let mut bytes = vec![0; usize::from(length)];
            if reader.read_exact(&mut bytes).await.is_err() {
                return;
            }
            {
                let mut state = self.lock();
                if !state.links.get(&target).is_some_and(|link| {
                    link.serial == serial && tokio::time::Instant::now() < link.deadline
                }) {
                    return;
                }
                if let Some(inbox) = &state.inbox
                    && inbox
                        .try_send(Frame {
                            peer: target,
                            serial,
                            bytes,
                        })
                        .is_err()
                {
                    state.dropped = state.dropped.saturating_add(1);
                }
            }
            batch += 1;
            if batch == QUEUE {
                // AsyncRead may remain Ready forever, even with a full inbox.
                // Let reverse traffic, cancellation and timers run.
                batch = 0;
                tokio::task::yield_now().await;
            }
        }
    }
}
async fn write_frames<W: AsyncWrite + Unpin>(
    mut rx: mpsc::Receiver<Vec<u8>>,
    writer: W,
    links: &Links,
    target: EndpointId,
    serial: u64,
) {
    let mut writer = tokio::io::BufWriter::with_capacity(32 * 1024, writer);
    while let Some(frame) = rx.recv().await {
        if !links.current(target, serial) {
            return;
        }
        if writer.write_all(&frame).await.is_err() {
            return;
        }
        for _ in 0..QUEUE {
            let Ok(frame) = rx.try_recv() else {
                break;
            };
            if !links.current(target, serial) {
                return;
            }
            if writer.write_all(&frame).await.is_err() {
                return;
            }
        }
        if !links.current(target, serial) || writer.flush().await.is_err() {
            return;
        }
        // A continuously ready stream cannot starve cancellation and timers.
        tokio::task::yield_now().await;
    }
}
impl CustomTransport for Links {
    fn bind(&self) -> io::Result<Box<dyn CustomEndpoint>> {
        let mut state = self.lock();
        if state.closed || state.inbox.is_some() {
            return Err(io::Error::other("carrier endpoint already bound"));
        }
        let (tx, inbox) = mpsc::channel(QUEUE);
        state.inbox = Some(tx);
        Ok(Box::new(Bound {
            links: self.clone(),
            inbox,
        }))
    }
}
#[derive(Debug)]
struct Bound {
    links: Links,
    inbox: mpsc::Receiver<Frame>,
}
impl Drop for Bound {
    fn drop(&mut self) {
        let mut state = self.links.lock();
        state.inbox = None;
        state.links.clear();
    }
}
impl CustomEndpoint for Bound {
    fn watch_local_addrs(&self) -> n0_watcher::Direct<Vec<CustomAddr>> {
        self.links.0.addresses.watch()
    }
    fn create_sender(&self) -> Arc<dyn CustomSender> {
        Arc::new(self.links.clone())
    }
    fn poll_recv(
        &mut self,
        cx: &mut Context,
        bufs: &mut [io::IoSliceMut<'_>],
        metas: &mut [noq_udp::RecvMeta],
        infos: &mut [RecvInfo],
    ) -> Poll<io::Result<usize>> {
        let mut count = 0;
        // Invalid or superseded frames cannot monopolize an iroh driver poll.
        for _ in 0..QUEUE {
            if count == bufs.len() {
                return Poll::Ready(Ok(count));
            }
            let frame = match self.inbox.poll_recv(cx) {
                Poll::Ready(Some(frame)) => frame,
                _ if count > 0 => return Poll::Ready(Ok(count)),
                Poll::Ready(None) => {
                    return Poll::Ready(Err(io::Error::other("carrier endpoint closed")));
                }
                Poll::Pending => return Poll::Pending,
            };
            let mut state = self.links.lock();
            if !state.links.get(&frame.peer).is_some_and(|link| {
                link.serial == frame.serial && tokio::time::Instant::now() < link.deadline
            }) || frame.bytes.len() > bufs[count].len()
            {
                state.dropped = state.dropped.saturating_add(1);
                continue;
            }
            bufs[count][..frame.bytes.len()].copy_from_slice(&frame.bytes);
            metas[count] = noq_udp::RecvMeta::default();
            metas[count].len = frame.bytes.len();
            metas[count].stride = frame.bytes.len();
            infos[count] = RecvInfo::new(
                self.links.0.kind.address(frame.peer),
                Some(self.links.0.kind.address(self.links.0.me)),
            );
            count += 1;
        }
        if count > 0 {
            Poll::Ready(Ok(count))
        } else {
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}
impl CustomSender for Links {
    fn is_valid_send_addr(&self, address: &CustomAddr) -> bool {
        address_kind(address) == Some(self.0.kind) && peer(address).is_some()
    }
    fn poll_send(
        &self,
        _cx: &mut Context,
        destination: &CustomAddr,
        _src: Option<&CustomAddr>,
        transmit: &Transmit<'_>,
    ) -> Poll<io::Result<()>> {
        let Some(target) =
            peer(destination).filter(|_| address_kind(destination) == Some(self.0.kind))
        else {
            return Poll::Ready(Err(io::Error::other("invalid carrier address")));
        };
        self.send_packets(target, transmit.contents, transmit.segment_size);
        Poll::Ready(Ok(()))
    }
}
impl Links {
    fn send_packets(&self, target: EndpointId, contents: &[u8], segment_size: Option<usize>) {
        let mut state = self.lock();
        let Some(out) = state
            .links
            .get(&target)
            .filter(|link| tokio::time::Instant::now() < link.deadline)
            .map(|link| link.out.clone())
        else {
            return;
        };
        let segment = segment_size.unwrap_or(contents.len()).max(1);
        for chunk in contents.chunks(segment) {
            if chunk.len() > MAX_FRAME {
                state.dropped = state.dropped.saturating_add(1);
                continue;
            }
            let mut frame = Vec::with_capacity(chunk.len() + 2);
            frame.extend_from_slice(&(chunk.len() as u16).to_be_bytes());
            frame.extend_from_slice(chunk);
            if out.try_send(frame).is_err() {
                state.dropped = state.dropped.saturating_add(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;
    #[cfg(unix)]
    use iroh::{Endpoint, EndpointAddr, RelayMode, endpoint::presets};
    use std::future::poll_fn;
    use tokio::io::{duplex, split};
    const TTL: Duration = Duration::from_secs(30);

    #[cfg(unix)] // Requires a Unix private-directory fixture.
    #[tokio::test]
    async fn carrier_endpoint_close_stops_live_links_and_refuses_reuse() {
        let directory = tempfile::tempdir().unwrap();
        let identity = super::super::PrivateStore::initialize(&directory.path().join("identity"))
            .unwrap()
            .identity()
            .unwrap();
        let endpoint = CarrierEndpoint::bind(&identity).await.unwrap();
        let (attached, _stream) = attachment(endpoint.links(), id(2), None, TTL);
        let attached = attached.unwrap();
        endpoint.close().await.unwrap();
        assert_eq!(endpoint.links().active(), 0);
        assert!(attachment(endpoint.links(), id(2), None, TTL).0.is_err());
        assert!(endpoint.links().transport().bind().is_err());
        attached.close().await.unwrap();
    }
    fn id(seed: u8) -> EndpointId {
        SecretKey::from_bytes(&[seed; 32]).public()
    }
    fn attachment(
        links: &Links,
        target: EndpointId,
        expected: Option<u64>,
        ttl: Duration,
    ) -> (io::Result<Attachment>, tokio::io::DuplexStream) {
        let (stream, other) = duplex(1);
        let (reader, writer) = split(stream);
        (links.attach(target, expected, reader, writer, ttl), other)
    }
    async fn receive(bound: &mut dyn CustomEndpoint) -> Vec<u8> {
        let mut bytes = [0; MAX_FRAME];
        let mut metas = [noq_udp::RecvMeta::default()];
        let mut infos = [RecvInfo::default()];
        let count = poll_fn(|cx| {
            bound.poll_recv(
                cx,
                &mut [io::IoSliceMut::new(&mut bytes)],
                &mut metas,
                &mut infos,
            )
        })
        .await
        .unwrap();
        assert_eq!(count, 1);
        bytes[..metas[0].len].to_vec()
    }

    struct FloodReader {
        start: Option<Arc<std::sync::Barrier>>,
        stop: Arc<std::sync::atomic::AtomicBool>,
        until: std::time::Instant,
        position: usize,
    }
    impl AsyncRead for FloodReader {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buffer: &mut tokio::io::ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            if let Some(start) = self.start.take() {
                start.wait();
            }
            if self.stop.load(std::sync::atomic::Ordering::Acquire)
                || std::time::Instant::now() >= self.until
            {
                return Poll::Ready(Ok(()));
            }
            while buffer.remaining() > 0 {
                buffer.put_slice(&[[0, 1, b'x'][self.position % 3]]);
                self.position += 1;
            }
            Poll::Ready(Ok(()))
        }
    }

    async fn flood_fairness(start: Option<Arc<std::sync::Barrier>>) {
        let links = Links::new(id(1));
        let _bound = links.transport().bind().unwrap();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flood = FloodReader {
            start: start.clone(),
            stop: stop.clone(),
            until: std::time::Instant::now() + Duration::from_secs(2),
            position: 0,
        };
        let (writer, mut reverse) = duplex(64);
        let attached = links
            .attach(id(2), None, flood, writer, Duration::from_millis(600))
            .unwrap();
        {
            let state = links.lock();
            for _ in 0..QUEUE {
                state
                    .inbox
                    .as_ref()
                    .unwrap()
                    .try_send(Frame {
                        peer: id(2),
                        serial: attached.serial(),
                        bytes: b"full".to_vec(),
                    })
                    .unwrap();
            }
        }
        links.send_packets(id(2), b"reverse", None);
        if let Some(start) = start {
            start.wait();
        }
        let mut bytes = [0; 9];
        let progressed =
            tokio::time::timeout(Duration::from_millis(200), reverse.read_exact(&mut bytes)).await;
        let closed = tokio::time::timeout(Duration::from_millis(200), attached.close()).await;
        stop.store(true, std::sync::atomic::Ordering::Release);
        assert!(
            progressed.is_ok_and(|result| result.is_ok()),
            "full readable inbox starved reverse forwarding"
        );
        assert_eq!(&bytes, b"\0\x07reverse");
        assert!(
            closed.is_ok_and(|result| result.is_ok()),
            "readable flood delayed revocation"
        );
        assert!(
            links.dropped() > 0,
            "the receive queue was not actually full"
        );
        assert_eq!(links.active(), 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn continuously_readable_full_inbox_does_not_starve_reverse_or_revocation() {
        flood_fairness(Some(Arc::new(std::sync::Barrier::new(2)))).await;
    }

    #[tokio::test]
    async fn current_thread_readable_flood_keeps_reverse_and_revocation_live() {
        flood_fairness(None).await;
    }

    #[tokio::test]
    async fn observing_real_carrier_end_is_cancel_safe_cached_and_owner_bound() {
        let links = Links::new(id(1));
        let _bound = links.transport().bind().unwrap();
        let (handle, stream) = attachment(&links, id(2), None, TTL);
        let mut handle = handle.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(10), handle.closed())
                .await
                .is_err()
        );
        assert_eq!(
            links.active(),
            1,
            "cancelled observation detached a healthy carrier"
        );
        drop(stream);
        tokio::time::timeout(Duration::from_millis(200), handle.closed())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(links.active(), 0);
        handle.closed().await.unwrap(); // cached ack must not poll oneshot twice
        let (next, _stream) = attachment(&links, id(2), None, TTL);
        let next = next.unwrap();
        handle.close().await.unwrap();
        assert_eq!(
            links.active(),
            1,
            "old observer/close detached the replacement owner"
        );
        next.close().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn close_acknowledges_capacity_release_before_the_task_tail_finishes() {
        let links = Links::new(id(1));
        let _bound = links.transport().bind().unwrap();
        let mut handles = Vec::new();
        let mut streams = Vec::new();
        for seed in 2..2 + MAX_LINKS as u8 {
            let (handle, stream) = attachment(&links, id(seed), None, TTL);
            handles.push(handle.unwrap());
            streams.push(stream);
        }
        let tail = Arc::new(tokio::sync::Notify::new());
        *links.0.after_ack.lock().unwrap() = Some(tail.clone());
        handles.pop().unwrap().close().await.unwrap();
        // Hold the old task *after* its acknowledgement so scheduling cannot
        // accidentally hide whether the permit was returned before that ack.
        let (replacement, _stream) = attachment(&links, id(30), None, TTL);
        tail.notify_one();
        let replacement = replacement.expect("close acknowledged before returning its capacity");
        replacement.close().await.unwrap();
        for handle in handles {
            handle.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn expired_queued_frames_are_denied_before_background_cleanup_runs() {
        let links = Links::new(id(1));
        let mut bound = links.transport().bind().unwrap();
        let (attached, _stream) = attachment(&links, id(2), None, Duration::from_millis(1));
        let attached = attached.unwrap();
        links
            .lock()
            .inbox
            .as_ref()
            .unwrap()
            .try_send(Frame {
                peer: id(2),
                serial: attached.serial(),
                bytes: b"queued".to_vec(),
            })
            .unwrap();
        // Current-thread runtime: no await has let the spawned cleanup run.
        std::thread::sleep(Duration::from_millis(10));
        assert_eq!(links.active(), 1);
        let mut bytes = [0; 32];
        let result = bound.poll_recv(
            &mut Context::from_waker(std::task::Waker::noop()),
            &mut [io::IoSliceMut::new(&mut bytes)],
            &mut [noq_udp::RecvMeta::default()],
            &mut [RecvInfo::default()],
        );
        assert!(
            result.is_pending(),
            "expired queued data escaped before cleanup was scheduled"
        );
        attached.close().await.unwrap();
    }

    #[tokio::test]
    async fn expired_sender_does_not_enqueue_even_before_its_timer_runs() {
        let links = Links::new(id(1));
        let _bound = links.transport().bind().unwrap();
        let (attached, _stream) = attachment(&links, id(2), None, TTL);
        let attached = attached.unwrap();
        let out = links.lock().links[&id(2)].out.clone();
        links.send_packets(id(2), b"before", None);
        assert_eq!(out.capacity(), QUEUE - 1);
        // Keep the original background timer unpolled, but make the recorded
        // lease already due. Admission must consult this exact current record.
        links.lock().links.get_mut(&id(2)).unwrap().deadline = tokio::time::Instant::now();
        assert_eq!(links.active(), 1);
        links.send_packets(id(2), b"after", None);
        assert_eq!(
            out.capacity(),
            QUEUE - 1,
            "expired sender queued another datagram"
        );
        attached.close().await.unwrap();
    }

    #[tokio::test]
    async fn expired_writer_drops_already_queued_frames_before_the_first_write() {
        let links = Links::new(id(1));
        let _bound = links.transport().bind().unwrap();
        let (attached, _stream) = attachment(&links, id(2), None, Duration::from_millis(1));
        let attached = attached.unwrap();
        let (send, queue) = mpsc::channel(1);
        send.try_send(b"queued".to_vec()).unwrap();
        drop(send);
        std::thread::sleep(Duration::from_millis(10));
        let (writer, mut receiver) = duplex(64);
        // Poll this writer directly; the attachment's own cleanup is still unscheduled.
        write_frames(queue, writer, &links, id(2), attached.serial()).await;
        let mut data = Vec::new();
        receiver.read_to_end(&mut data).await.unwrap();
        assert!(data.is_empty(), "expired writer flushed historical data");
        attached.close().await.unwrap();
    }

    #[tokio::test]
    async fn custom_receive_clears_metadata_left_by_an_ip_transport() {
        let links = Links::new(id(1));
        let mut bound = links.transport().bind().unwrap();
        let (attached, _stream) = attachment(&links, id(2), None, TTL);
        let attached = attached.unwrap();
        links
            .lock()
            .inbox
            .as_ref()
            .unwrap()
            .try_send(Frame {
                peer: id(2),
                serial: attached.serial(),
                bytes: b"custom".to_vec(),
            })
            .unwrap();
        let mut bytes = [0; 32];
        let mut meta = [noq_udp::RecvMeta::default()];
        meta[0].addr = "127.0.0.1:19999".parse().unwrap();
        meta[0].dst_ip = Some(std::net::Ipv4Addr::LOCALHOST.into());
        meta[0].ecn = Some(noq_udp::EcnCodepoint::Ect0);
        let result = bound.poll_recv(
            &mut Context::from_waker(std::task::Waker::noop()),
            &mut [io::IoSliceMut::new(&mut bytes)],
            &mut meta,
            &mut [RecvInfo::default()],
        );
        assert!(matches!(result, Poll::Ready(Ok(1))));
        assert_eq!(meta[0].dst_ip, None);
        assert_eq!(meta[0].ecn, None);
        assert_eq!(meta[0].addr, noq_udp::RecvMeta::default().addr);
        attached.close().await.unwrap();
    }

    #[tokio::test]
    async fn replaced_tasks_still_consume_capacity_until_they_finish() {
        let links = Links::new(id(1));
        let _bound = links.transport().bind().unwrap();
        let mut handles: Vec<Attachment> = Vec::new();
        let mut streams = Vec::new();
        // Do not yield: all retired tasks are still queued for cleanup.
        for _ in 0..MAX_LINKS {
            let expected = handles.last().map(Attachment::serial);
            let (handle, stream) = attachment(&links, id(2), expected, TTL);
            handles.push(handle.unwrap());
            streams.push(stream);
        }
        let (extra, _stream) =
            attachment(&links, id(2), handles.last().map(Attachment::serial), TTL);
        assert!(
            extra.is_err(),
            "retiring tasks escaped the carrier capacity limit"
        );
        for handle in handles {
            handle.close().await.unwrap();
        }
        assert_eq!(links.active(), 0);
    }

    #[tokio::test]
    async fn replacement_rejects_late_frames_and_old_owner_cleanup() {
        let links = Links::new(id(1));
        let mut bound = links.transport().bind().unwrap();
        assert!(links.transport().bind().is_err());
        let (old, _old_stream) = attachment(&links, id(2), None, TTL);
        let old = old.unwrap();
        let (other, _other_stream) = attachment(&links, id(3), None, TTL);
        let other = other.unwrap();
        let (rejected, _rejected_stream) = attachment(&links, id(2), None, TTL);
        assert!(rejected.is_err());
        assert_eq!(links.lock().links[&id(2)].serial, old.serial());
        // Already queued old bytes must be fenced too, not merely future reads.
        links
            .lock()
            .inbox
            .as_ref()
            .unwrap()
            .try_send(Frame {
                peer: id(2),
                serial: old.serial(),
                bytes: b"old".to_vec(),
            })
            .unwrap();
        let (current, _current_stream) = attachment(&links, id(2), Some(old.serial()), TTL);
        let current = current.unwrap();
        tokio::time::timeout(Duration::from_millis(200), old.close())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(links.lock().links[&id(2)].serial, current.serial());
        links
            .lock()
            .inbox
            .as_ref()
            .unwrap()
            .try_send(Frame {
                peer: id(2),
                serial: current.serial(),
                bytes: b"new".to_vec(),
            })
            .unwrap();
        assert_eq!(receive(bound.as_mut()).await, b"new");
        assert_eq!(links.dropped(), 1);
        assert_eq!(links.lock().links[&id(3)].serial, other.serial());
        links
            .lock()
            .inbox
            .as_ref()
            .unwrap()
            .try_send(Frame {
                peer: id(3),
                serial: other.serial(),
                bytes: b"healthy".to_vec(),
            })
            .unwrap();
        assert_eq!(receive(bound.as_mut()).await, b"healthy");
        current.close().await.unwrap();
        assert_eq!(links.active(), 1);
        other.close().await.unwrap();
        assert_eq!(links.active(), 0);
    }

    #[tokio::test]
    async fn blocked_writer_is_cancelled_and_capacity_is_reclaimed() {
        let links = Links::new(id(1));
        let _bound = links.transport().bind().unwrap();
        let (attached, mut other) = attachment(&links, id(2), None, TTL);
        let attached = attached.unwrap();
        let out = links.lock().links[&id(2)].out.clone();
        out.try_send(vec![42; MAX_FRAME]).unwrap();
        // A one-byte duplex cannot drain the pending frame.
        assert_eq!(
            tokio::time::timeout(Duration::from_millis(200), other.read_u8())
                .await
                .unwrap()
                .unwrap(),
            42
        );
        tokio::time::timeout(Duration::from_millis(200), attached.close())
            .await
            .unwrap()
            .unwrap();
        assert!(out.is_closed());
        let mut received = Vec::new();
        tokio::time::timeout(Duration::from_millis(200), other.read_to_end(&mut received))
            .await
            .unwrap()
            .unwrap();
        assert!(received.len() <= 1);
        assert_eq!(links.active(), 0);
    }

    #[tokio::test]
    async fn fixed_lease_and_endpoint_drop_release_bounded_slots() {
        let links = Links::new(id(1));
        assert!(attachment(&links, id(2), None, TTL).0.is_err());
        let bound = links.transport().bind().unwrap();
        let mut handles = Vec::new();
        let mut streams = Vec::new();
        for seed in 2..2 + MAX_LINKS as u8 {
            let (handle, stream) = attachment(&links, id(seed), None, TTL);
            handles.push(handle.unwrap());
            streams.push(stream);
        }
        assert_eq!(links.active(), MAX_LINKS);
        assert!(attachment(&links, id(30), None, TTL).0.is_err());
        handles.pop().unwrap().close().await.unwrap();
        let (expiring, stream) = attachment(&links, id(30), None, Duration::from_millis(20));
        let expiring = expiring.unwrap();
        streams.push(stream);
        tokio::time::timeout(Duration::from_millis(500), async {
            while links.active() == MAX_LINKS {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        expiring.close().await.unwrap();
        drop(bound);
        assert_eq!(links.active(), 0);
        for handle in handles {
            tokio::time::timeout(Duration::from_millis(200), handle.close())
                .await
                .unwrap()
                .unwrap();
        }
        // A retired factory can bind fresh ears, never two simultaneous inboxes.
        assert!(links.transport().bind().is_ok());
    }

    #[cfg(unix)]
    async fn outer(key: &SecretKey, ip: std::net::IpAddr) -> super::super::Result<Endpoint> {
        Ok(Endpoint::builder(presets::Minimal)
            .secret_key(key.clone())
            .clear_ip_transports()
            .bind_addr((ip, 0))?
            .relay_mode(RelayMode::Disabled)
            .alpns(vec![b"khor/carrier-test/1".to_vec()])
            .bind()
            .await?)
    }
    #[cfg(unix)]
    async fn connection(
        a: &Endpoint,
        b: &Endpoint,
    ) -> super::super::Result<(iroh::endpoint::Connection, iroh::endpoint::Connection)> {
        let address = EndpointAddr::new(b.id())
            .with_addrs(b.bound_sockets().into_iter().map(TransportAddr::Ip));
        let (client, server) = tokio::join!(a.connect(address, b"khor/carrier-test/1"), async {
            b.accept().await.unwrap().await
        });
        Ok((client?, server?))
    }
    #[cfg(unix)]
    async fn native_two_legs(ip: std::net::IpAddr) -> super::super::Result<()> {
        let data = tempfile::tempdir()?;
        let a_identity =
            super::super::PrivateStore::initialize(&data.path().join("a"))?.identity()?;
        let b_identity =
            super::super::PrivateStore::initialize(&data.path().join("b"))?.identity()?;
        let a_key = a_identity.key();
        let b_key = b_identity.key();
        let m_key = SecretKey::from_bytes(&[23; 32]);
        let a = outer(&a_key, ip).await?;
        let m = outer(&m_key, ip).await?;
        let b = outer(&b_key, ip).await?;
        let (a_m, m_a) = connection(&a, &m).await?;
        let (m_b, b_m) = connection(&m, &b).await?;
        assert_eq!(a_m.remote_id(), m.id());
        assert_eq!(b_m.remote_id(), m.id());
        assert_eq!(m_b.remote_id(), b.id());
        // Fixture-only preamble opens each outer stream before inner QUIC starts.
        let (mut a_send, a_recv) = a_m.open_bi().await?;
        a_send.write_all(&[1]).await?;
        let (mut m_a_send, mut m_a_recv) = m_a.accept_bi().await?;
        assert_eq!(m_a_recv.read_u8().await?, 1);
        let (mut m_b_send, mut m_b_recv) = m_b.open_bi().await?;
        m_b_send.write_all(&[1]).await?;
        let (b_send, mut b_recv) = b_m.accept_bi().await?;
        assert_eq!(b_recv.read_u8().await?, 1);
        let forward = tokio::spawn(async move {
            tokio::try_join!(
                tokio::io::copy(&mut m_a_recv, &mut m_b_send),
                tokio::io::copy(&mut m_b_recv, &mut m_a_send)
            )
        });
        let inner_a = CarrierEndpoint::bind(&a_identity).await?;
        let inner_b = CarrierEndpoint::bind(&b_identity).await?;
        assert_eq!(inner_a.id(), a.id());
        assert_eq!(inner_b.id(), b.id());
        assert!(inner_a.connect_terminal(b.id()).await.is_err());
        let a_links = inner_a.links().clone();
        let b_links = inner_b.links().clone();
        let a_attached = a_links.attach(b.id(), None, a_recv, a_send, TTL)?;
        let b_attached = b_links.attach(a.id(), None, b_recv, b_send, TTL)?;
        let (client, server) = tokio::join!(inner_a.connect_terminal(b.id()), async {
            inner_b.incoming().await.unwrap().await
        });
        let client = client?;
        let server = server?;
        assert_eq!(client.remote_id(), b.id());
        assert_eq!(server.remote_id(), a.id());
        assert!(client.paths().iter().all(|p| !p.is_ip() && !p.is_relay()));
        let observed = client.diagnostics();
        assert_eq!(observed.mode, "peer_relay");
        assert!(observed.local_addresses.is_empty());
        assert!(observed.paths.iter().all(|path| path.kind == "peer_relay"));
        let serving = tokio::spawn(async move {
            let (mut send, mut recv) = server.accept_bi().await.unwrap();
            assert_eq!(recv.read_to_end(32).await.unwrap(), b"one-request");
            send.write_all(b"one-reply").await.unwrap();
            send.finish().unwrap();
            let _ = send.stopped().await;
        });
        let (mut send, mut recv) = client.open_bi().await?;
        send.write_all(b"one-request").await?;
        send.finish()?;
        assert_eq!(recv.read_to_end(32).await?, b"one-reply");
        serving.await?;
        // The middle's authenticated identity cannot substitute for final B.
        let wrong = EndpointAddr::new(m.id()).with_addrs([address(b.id())]);
        let (rejected, _server) = tokio::join!(
            inner_a.endpoint.connect(wrong, super::super::TERMINAL_ALPN),
            async { inner_b.incoming().await.unwrap().await }
        );
        assert!(rejected.is_err());
        let (first, concurrent, other) =
            tokio::join!(inner_a.close(), inner_a.finish_close(), inner_b.close());
        first?;
        concurrent?;
        other?;
        assert!(inner_a.endpoint.is_closed() && inner_b.endpoint.is_closed());
        a_attached.close().await?;
        b_attached.close().await?;
        assert_eq!(a_links.active() + b_links.active(), 0);
        forward.abort();
        let _ = forward.await;
        a.close().await;
        m.close().await;
        b.close().await;
        Ok(())
    }
    #[cfg(unix)] // Requires a Unix private-directory fixture.
    #[tokio::test]
    async fn two_real_quic_legs_preserve_inner_identity_without_ip_or_relay_fallback() {
        for ip in [
            std::net::Ipv4Addr::LOCALHOST.into(),
            std::net::Ipv6Addr::LOCALHOST.into(),
        ] {
            tokio::time::timeout(Duration::from_secs(15), native_two_legs(ip))
                .await
                .unwrap()
                .unwrap();
        }
    }
}

#[cfg(all(test, unix, feature = "ssh-carrier"))]
mod ssh_primitive_tests {
    use super::super::PrivateStore;
    use super::*;
    use tokio::io::{duplex, split};
    #[test]
    fn ssh_and_peer_relay_namespaces_cannot_be_substituted() {
        let id = iroh::SecretKey::from_bytes(&[41; 32]).public();
        let peer = Links::new(id);
        let ssh = Links::new_ssh(id);
        let TransportAddr::Custom(peer_addr) = address(id) else {
            panic!("expected custom");
        };
        let TransportAddr::Custom(ssh_addr) = ssh_address(id) else {
            panic!("expected custom");
        };
        assert_ne!(peer_addr.id(), ssh_addr.id());
        assert!(peer.is_valid_send_addr(&peer_addr));
        assert!(!peer.is_valid_send_addr(&ssh_addr));
        assert!(ssh.is_valid_send_addr(&ssh_addr));
        assert!(!ssh.is_valid_send_addr(&peer_addr));
        assert_eq!(kind(&ssh_addr), Some("ssh"));
        assert_eq!(kind(&peer_addr), Some("peer_relay"));
    }
    #[tokio::test]
    async fn ssh_carried_tls_keeps_device_identity_and_has_no_relay_or_ip()
    -> super::super::Result<()> {
        let root = tempfile::tempdir()?;
        let a_identity = PrivateStore::initialize(&root.path().join("a"))?.identity()?;
        let b_identity = PrivateStore::initialize(&root.path().join("b"))?.identity()?;
        let a = CarrierEndpoint::bind_ssh(&a_identity).await?;
        let b = CarrierEndpoint::bind_ssh(&b_identity).await?;
        let (left, right) = duplex(64 * 1024);
        let (ar, aw) = split(left);
        let (br, bw) = split(right);
        let aa = a
            .links()
            .attach(b.id(), None, ar, aw, Duration::from_secs(30))?;
        let ba = b
            .links()
            .attach(a.id(), None, br, bw, Duration::from_secs(30))?;
        let (client, server) = tokio::join!(a.connect_terminal(b.id()), async {
            b.incoming().await.unwrap().await
        });
        let client = client?;
        let server = server?;
        assert_eq!(client.remote_id(), b_identity.id());
        assert_eq!(server.remote_id(), a_identity.id());
        let observed = client.diagnostics();
        assert!(observed.local_addresses.is_empty());
        assert_eq!(observed.mode, "ssh");
        assert!(!observed.paths.is_empty());
        assert!(observed.paths.iter().all(|path| path.kind == "ssh"));
        let served = tokio::spawn(async move {
            let (mut send, mut recv) = server.accept_bi().await.unwrap();
            assert_eq!(recv.read_to_end(32).await.unwrap(), b"one-original-request");
            send.write_all(b"one-original-response").await.unwrap();
            send.finish().unwrap();
            let _ = send.stopped().await;
        });
        let (mut send, mut recv) = client.open_bi().await?;
        send.write_all(b"one-original-request").await?;
        send.finish()?;
        assert_eq!(recv.read_to_end(32).await?, b"one-original-response");
        served.await?;
        client.close(0u32.into(), b"done");
        aa.close().await?;
        ba.close().await?;
        a.close().await?;
        b.close().await?;
        Ok(())
    }
    #[tokio::test]
    async fn ssh_byte_peer_cannot_substitute_a_different_tls_device() -> super::super::Result<()> {
        let root = tempfile::tempdir()?;
        let a_identity = PrivateStore::initialize(&root.path().join("a"))?.identity()?;
        let b_identity = PrivateStore::initialize(&root.path().join("b"))?.identity()?;
        let wrong = PrivateStore::initialize(&root.path().join("wrong"))?
            .identity()?
            .id();
        let a = CarrierEndpoint::bind_ssh(&a_identity).await?;
        let b = CarrierEndpoint::bind_ssh(&b_identity).await?;
        let (left, right) = duplex(64 * 1024);
        let (ar, aw) = split(left);
        let (br, bw) = split(right);
        // Even an explicitly attached byte stream cannot make B authenticate C.
        let aa = a
            .links()
            .attach(wrong, None, ar, aw, Duration::from_secs(30))?;
        let ba = b
            .links()
            .attach(a.id(), None, br, bw, Duration::from_secs(30))?;
        let (client, _server) = tokio::join!(a.connect_terminal(wrong), async {
            tokio::time::timeout(super::super::WITHIN, async {
                b.incoming().await.unwrap().await
            })
            .await
        });
        assert!(client.is_err());
        aa.close().await?;
        ba.close().await?;
        a.close().await?;
        b.close().await?;
        Ok(())
    }
}
