//! On-demand recovery uses the primary Endpoint and the original deadline.
use super::*;
use std::{
    future::Future,
    sync::atomic::{AtomicU8, AtomicU64},
};

#[derive(Clone)]
pub(super) struct Recovery {
    pub endpoint: Endpoint,
    pub hints: MemoryLookup,
    pub device: DeviceGate,
    pub probes: Arc<Semaphore>,
    pub closed: Arc<AtomicBool>,
    pub alpn: &'static [u8],
    pub attempts: Arc<AtomicU64>,
    pub stage: Arc<AtomicU8>,
    pub recent: Arc<std::sync::Mutex<Option<Recent>>>,
}
pub(super) struct Recent {
    connection: usize,
    path: String,
    elapsed: Duration,
    at: tokio::time::Instant,
}
#[derive(serde::Serialize)]
pub struct RecoverySnapshot {
    pub transport_stage: &'static str,
    pub probe_attempts_total: u64,
    pub authenticated_reconnections: u32,
}
pub enum Exchange {
    Reply(Vec<u8>),
    Unresponsive,
}
enum Probe {
    Fresh,
    Silent,
    Unavailable,
}
struct Streams {
    send: SendStream,
    recv: RecvStream,
    complete: bool,
}
impl Drop for Streams {
    fn drop(&mut self) {
        if !self.complete {
            let _ = self.send.reset(1u32.into());
            let _ = self.recv.stop(1u32.into());
        }
    }
}
impl OpenedConnection {
    pub fn recovery_snapshot(&self) -> Option<RecoverySnapshot> {
        self.recovery.as_ref().map(|r| RecoverySnapshot {
            transport_stage: match r.stage.load(Ordering::Acquire) {
                1 => "open",
                2 => "write",
                3 => "read",
                4 => "probe",
                5 => "redial",
                6 => "authenticated",
                7 => "response_bytes_received",
                _ => "idle",
            },
            probe_attempts_total: r.attempts.load(Ordering::Relaxed),
            authenticated_reconnections: self.transport.recoveries,
        })
    }
    fn observe(&self, stage: u8) {
        if let Some(r) = &self.recovery {
            r.stage.store(stage, Ordering::Release);
        }
    }
    pub async fn exchange_until<P: Future<Output = Result<()>>>(
        &self,
        bytes: &[u8],
        limit: usize,
        deadline: tokio::time::Instant,
        monitor: bool,
        framed: bool,
        permission: impl Fn() -> P,
    ) -> Result<Exchange> {
        tokio::time::timeout_at(deadline, async {
            let monitor = monitor && self.recovery.is_some();
            let phase = AtomicU8::new(0);
            let progress = AtomicU64::new(0);
            let acknowledged_after = AtomicU64::new(0);
            let operation = self.wire(
                bytes,
                limit,
                monitor.then_some(&phase),
                framed,
                &progress,
                &acknowledged_after,
            );
            tokio::pin!(operation);
            let Some(recovery) = self.recovery.as_ref().filter(|_| monitor) else {
                return Ok(Exchange::Reply(operation.await?));
            };
            let selected = self.connection.paths();
            let selected = selected.iter().find(|p| p.is_selected());
            let (path, rtt, before) = selected
                .map_or((String::new(), Duration::from_millis(100), 0), |p| {
                    (format!("{:?}", p.id()), p.rtt(), p.stats().frame_tx.stream)
                });
            let rtt = recovery
                .recent
                .lock()
                .ok()
                .and_then(|recent| {
                    recent
                        .as_ref()
                        .filter(|r| {
                            r.connection == self.connection.stable_id()
                                && r.path == path
                                && r.at.elapsed() <= Duration::from_secs(2)
                        })
                        .map(|r| rtt.min(r.elapsed))
                })
                .unwrap_or(rtt);
            // Launch an observation early even if an old RTT estimate is slow.
            // A higher observed RTT still protects its original data from being
            // declared silent too soon. Nothing extends the caller's deadline.
            let window = rtt
                .saturating_mul(2)
                .clamp(Duration::from_millis(250), Duration::from_millis(750));
            let observation = async {
                let mut previous = progress.load(Ordering::Acquire);
                let mut last = tokio::time::Instant::now();
                let mut probes = 0;
                let mut proof = None;
                for _ in 0..20 {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    let current = progress.load(Ordering::Acquire);
                    if current != previous {
                        previous = current;
                        last = tokio::time::Instant::now();
                        proof = None;
                        continue;
                    }
                    let stage = phase.load(Ordering::Acquire);
                    if !framed && stage == 3 {
                        return Result::Ok(false);
                    }
                    // Stream/send capacity can become available later. Keep
                    // observing; do not redial or replay to escape local limits.
                    if stage < 2 {
                        continue;
                    }
                    if proof.is_none() {
                        if probes == 3
                            || deadline.saturating_duration_since(tokio::time::Instant::now())
                                < window
                        {
                            return Result::Ok(false);
                        }
                        permission().await?;
                        probes += 1;
                        proof = Some(recovery.probe(self, window, deadline).await);
                        self.observe(if stage == 0 {
                            1
                        } else if stage == 1 {
                            2
                        } else {
                            3
                        });
                        if progress.load(Ordering::Acquire) != current {
                            previous = progress.load(Ordering::Acquire);
                            last = tokio::time::Instant::now();
                            proof = None;
                            continue;
                        }
                    }
                    if matches!(proof, Some(Probe::Unavailable)) {
                        return Result::Ok(false);
                    }
                    let observed = rtt.max(Duration::from_millis(
                        acknowledged_after.load(Ordering::Acquire),
                    ));
                    let quiet = observed
                        .saturating_add((observed / 2).max(Duration::from_millis(200)))
                        .max(if matches!(proof, Some(Probe::Silent)) {
                            Duration::from_millis(750)
                        } else {
                            Duration::from_millis(400)
                        });
                    if last.elapsed() < quiet {
                        continue;
                    }
                    let transmitted = self.connection.paths().iter().any(|p| {
                        format!("{:?}", p.id()) == path && p.stats().frame_tx.stream > before
                    });
                    return Result::Ok(
                        transmitted && matches!(proof, Some(Probe::Fresh | Probe::Silent)),
                    );
                }
                Result::Ok(false)
            };
            tokio::pin!(observation);
            tokio::select! {
                biased;
                reply=&mut operation=>Ok(Exchange::Reply(reply?)),
                proof=&mut observation=>{
                    if proof? {Ok(Exchange::Unresponsive)}
                    else {Ok(Exchange::Reply(operation.await?))}
                }
            }
        })
        .await?
    }
    async fn wire(
        &self,
        bytes: &[u8],
        limit: usize,
        phase: Option<&AtomicU8>,
        framed: bool,
        progress: &AtomicU64,
        acknowledged_after: &AtomicU64,
    ) -> Result<Vec<u8>> {
        self.check_policy()?;
        let started = tokio::time::Instant::now();
        self.observe(1);
        let (send, recv) = self.connection.open_bi().await?;
        self.observe(2);
        let mut streams = Streams {
            send,
            recv,
            complete: false,
        };
        if let Some(phase) = phase {
            phase.store(1, Ordering::Release);
        }
        streams.send.write_all(bytes).await?;
        streams.send.finish()?;
        self.observe(3);
        if let Some(phase) = phase {
            phase.store(2, Ordering::Release);
        }
        let bytes = {
            let response = read_response(&mut streams.recv, limit, framed, progress);
            tokio::pin!(response);
            match phase {
                None => response.await?,
                Some(phase) => {
                    let acknowledged = streams.send.stopped();
                    tokio::pin!(acknowledged);
                    tokio::select! {
                        biased;
                        reply=&mut response=>reply?,
                        stopped=&mut acknowledged=>{
                            if stopped?.is_some() {return error("peer stopped the request");}
                            acknowledged_after.store(started.elapsed().as_millis().min(u64::MAX as u128) as u64,Ordering::Release);
                            progress.fetch_add(1,Ordering::Release);
                            phase.store(3,Ordering::Release);response.await?
                        }
                    }
                }
            }
        };
        self.check_policy()?;
        streams.complete = true;
        self.observe(7);
        if let Some(recovery) = &self.recovery {
            let path = self
                .connection
                .paths()
                .iter()
                .find(|p| p.is_selected())
                .map(|p| format!("{:?}", p.id()));
            if let Some(path) = path
                && let Ok(mut recent) = recovery.recent.lock()
            {
                *recent = Some(Recent {
                    connection: self.connection.stable_id(),
                    path,
                    elapsed: started.elapsed(),
                    at: tokio::time::Instant::now(),
                });
            }
        }
        Ok(bytes)
    }
    /// Host may retry safe reads, or query a receipt. No payload is stored here.
    pub async fn redial_until(&self, deadline: tokio::time::Instant) -> Result<Self> {
        let recovery = self
            .recovery
            .as_ref()
            .ok_or("automatic recovery is disabled")?;
        self.observe(5);
        tokio::time::timeout_at(deadline, async {
            let mut state = recovery.device.lock().await;
            if recovery.closed.load(Ordering::Acquire) {
                return error("endpoint closed");
            }
            self.connection
                .close(1u32.into(), b"unresponsive business transport");
            let mut paths = self.connection.paths_stream();
            if paths.wait_any(|_| false).await.is_some() {
                return error("connection did not close");
            }
            let hint = EndpointAddr::new(self.remote_id()).with_relay_url(
                self.config
                    .relay_url()
                    .ok_or("relay not configured")?
                    .clone(),
            );
            recovery.hints.set_endpoint_info(hint.clone());
            let connection =
                connect_native(&recovery.endpoint, hint, recovery.alpn, &self.config).await?;
            if recovery.closed.load(Ordering::Acquire) || connection.remote_id() != self.remote_id()
            {
                connection.close(1u32.into(), b"closed or identity changed");
                return error("recovery closed or identity mismatch");
            }
            self.config.check_connection(&connection)?;
            self.observe(6);
            state.isolated.take();
            state.changed = false;
            Ok(Self {
                connection,
                _owner: None,
                transport: TransportInfo {
                    isolated: false,
                    local_addresses: recovery.endpoint.bound_sockets(),
                    mode: self.config.mode(),
                    paths: vec![],
                    recoveries: self.transport.recoveries.saturating_add(1),
                    probe_attempts: 0,
                },
                config: self.config.clone(),
                recovery: Some(recovery.clone()),
            })
        })
        .await?
    }
}
impl Recovery {
    async fn probe(
        &self,
        original: &OpenedConnection,
        window: Duration,
        deadline: tokio::time::Instant,
    ) -> Probe {
        let Ok(_slot) = self.probes.clone().try_acquire_owned() else {
            return Probe::Unavailable;
        };
        let Ok(state) = self.device.try_lock() else {
            return Probe::Unavailable;
        };
        if self.closed.load(Ordering::Acquire) {
            return Probe::Unavailable;
        }
        let endpoint = original
            ._owner
            .as_ref()
            .map_or(&self.endpoint, |owner| &owner.endpoint);
        let Some(address) = state.address else {
            return Probe::Unavailable;
        };
        let mut hint = EndpointAddr::new(original.remote_id()).with_ip_addr(address);
        if original._owner.is_none() {
            let Some(url) = original.config.relay_url() else {
                return Probe::Unavailable;
            };
            hint = hint.with_relay_url(url.clone());
        }
        original.observe(4);
        self.attempts.fetch_add(1, Ordering::Relaxed);
        match tokio::time::timeout_at(
            deadline.min(tokio::time::Instant::now() + window),
            connect_native(endpoint, hint, ALPN, &original.config),
        )
        .await
        {
            Ok(Ok(connection)) => {
                connection.close(0u32.into(), b"fresh transport observation complete");
                Probe::Fresh
            }
            Ok(Err(_)) => Probe::Unavailable,
            Err(_) => Probe::Silent,
        }
    }
}

// Negotiated transport envelopes: at most 25 empty progress frames followed
// by one bounded response. A progress frame is never a successful operation.
async fn read_response(
    recv: &mut RecvStream,
    limit: usize,
    framed: bool,
    progress: &AtomicU64,
) -> Result<Vec<u8>> {
    if !framed {
        return Ok(recv.read_to_end(limit).await?);
    }
    let bound = limit.checked_add(104).ok_or("response limit overflow")?;
    let mut wire = Vec::new();
    let mut chunk = [0u8; 4096];
    while let Some(count) = recv.read(&mut chunk).await? {
        if wire.len() + count > bound {
            return error("progress response oversized");
        }
        wire.extend_from_slice(&chunk[..count]);
        progress.fetch_add(count as u64, Ordering::Release);
    }
    let mut offset = 0;
    let mut empty = 0;
    while offset + 4 <= wire.len() {
        let size = u32::from_be_bytes(wire[offset..offset + 4].try_into()?) as usize;
        offset += 4;
        if size == 0 {
            empty += 1;
            if empty > 25 {
                return error("too many progress frames");
            }
            continue;
        }
        if size > limit || offset + size != wire.len() {
            return error("invalid final response frame");
        }
        return Ok(wire[offset..].to_vec());
    }
    error("final response missing")
}
