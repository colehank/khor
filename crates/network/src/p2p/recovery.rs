//! On-demand recovery uses the primary Endpoint and the original deadline.
use super::*;
use std::{
    future::Future,
    sync::atomic::{AtomicU8, AtomicU64},
};

#[derive(Clone)]
pub(super) struct Recovery {
    pub endpoint: Endpoint,
    pub device: DeviceGate,
    pub probes: Arc<Semaphore>,
    pub closed: Arc<AtomicBool>,
    pub alpn: &'static [u8],
    /// The original bind policy is retained so a recovery carrier can be
    /// created without consulting the primary endpoint's route cache.
    pub bind: Address,
    pub isolation_slots: Arc<Semaphore>,
    pub attempts: Arc<AtomicU64>,
    pub active_requests: Arc<AtomicU64>,
    pub active_started: Arc<AtomicU64>,
    pub stage: Arc<AtomicU8>,
    pub recent: Arc<std::sync::Mutex<Option<Recent>>>,
    /// Duration of the most recent fresh carrier dial. This is local-only
    /// evidence and is intentionally not used as a liveness decision.
    pub recent_redial_ms: Arc<AtomicU64>,
}
pub(super) struct Recent {
    connection: usize,
    path: iroh::endpoint::PathId,
    elapsed: Duration,
    at: tokio::time::Instant,
}
#[derive(serde::Serialize)]
pub struct RecoverySnapshot {
    pub transport_stage: &'static str,
    pub probe_attempts_total: u64,
    pub authenticated_reconnections: u32,
    /// Monotonic route generation observed by this connection's recovery
    /// controller. A missing value means the connection has no recovery
    /// controller, such as a direct-private connection.
    pub route_generation: Option<u64>,
    /// `fresh` means the current route has been authenticated, while `stale`
    /// means a replacement dial is pending. `unknown` is returned when the
    /// local route lock is temporarily busy.
    pub route_state: &'static str,
    pub selected_executor: &'static str,
    pub selected_egress: &'static str,
    pub fresh_redial_ms: Option<u64>,
}
pub enum Exchange {
    Reply(Vec<u8>),
    Unresponsive,
}

/// Returns whether an exchange failed because its authenticated transport or
/// stream became unusable. Business and protocol validation errors stay out of
/// this set so callers can replace a stale carrier without replaying a request
/// after an application-level rejection.
pub fn is_transport_failure(error: &(dyn std::error::Error + 'static)) -> bool {
    matches!(
        classify_error(error),
        "quic_transport_error"
            | "quic_connection_id_limit"
            | "quic_protocol_violation"
            | "quic_no_viable_path"
            | "peer_quic_connection_id_limit"
            | "peer_quic_protocol_violation"
            | "peer_quic_no_viable_path"
            | "quic_peer_transport_closed"
            | "quic_stateless_reset"
            | "quic_idle_timeout"
            | "quic_local_closed"
            | "quic_connection_ids_exhausted"
            | "stream_reset_by_peer"
            | "read_stream_closed"
            | "stream_stopped_by_peer"
            | "write_stream_closed"
            | "route_policy_violation"
    )
}
/// Conservative typed setup classification. Closed streams can be authorization
/// refusals and must never be promoted to retryable connection failures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateSetupFailure {
    ConnectionUnavailable,
    LocalContention,
    Deadline,
    StreamOrApplicationClosed,
    ProtocolOrPolicy,
}
pub fn candidate_setup_failure(error: &(dyn std::error::Error + 'static)) -> CandidateSetupFailure {
    use iroh::endpoint::{ConnectionError, ReadError, WriteError};
    let mut current = Some(error);
    for _ in 0..8 {
        let Some(error) = current else {
            break;
        };
        if let Some(connection) = error.downcast_ref::<ConnectionError>() {
            return match connection {
                ConnectionError::Reset | ConnectionError::TimedOut => {
                    CandidateSetupFailure::ConnectionUnavailable
                }
                ConnectionError::ApplicationClosed(_) => {
                    CandidateSetupFailure::StreamOrApplicationClosed
                }
                _ => CandidateSetupFailure::ProtocolOrPolicy,
            };
        }
        if matches!(
            error.downcast_ref::<ReadError>(),
            Some(ReadError::Reset(_) | ReadError::ClosedStream)
        ) || matches!(
            error.downcast_ref::<WriteError>(),
            Some(WriteError::Stopped(_) | WriteError::ClosedStream)
        ) {
            return CandidateSetupFailure::StreamOrApplicationClosed;
        }
        if error.is::<tokio::time::error::Elapsed>() {
            return CandidateSetupFailure::Deadline;
        }
        if matches!(
            error.downcast_ref::<std::fs::TryLockError>(),
            Some(std::fs::TryLockError::WouldBlock)
        ) {
            return CandidateSetupFailure::LocalContention;
        }
        if let Some(io) = error.downcast_ref::<std::io::Error>() {
            return match io.kind() {
                std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::ConnectionRefused
                | std::io::ErrorKind::NetworkDown
                | std::io::ErrorKind::NetworkUnreachable
                | std::io::ErrorKind::HostUnreachable => {
                    CandidateSetupFailure::ConnectionUnavailable
                }
                std::io::ErrorKind::WouldBlock => CandidateSetupFailure::LocalContention,
                std::io::ErrorKind::TimedOut => CandidateSetupFailure::Deadline,
                _ => CandidateSetupFailure::ProtocolOrPolicy,
            };
        }
        current = error.source();
    }
    CandidateSetupFailure::ProtocolOrPolicy
}

#[cfg(test)]
#[test]
fn candidate_setup_retry_whitelist_excludes_refusal_protocol_and_policy() {
    use iroh::endpoint::ConnectionError;
    assert_eq!(
        candidate_setup_failure(&ConnectionError::Reset),
        CandidateSetupFailure::ConnectionUnavailable
    );
    assert_eq!(
        candidate_setup_failure(&ConnectionError::TimedOut),
        CandidateSetupFailure::ConnectionUnavailable
    );
    assert_eq!(
        candidate_setup_failure(&ConnectionError::VersionMismatch),
        CandidateSetupFailure::ProtocolOrPolicy
    );
    assert_eq!(
        candidate_setup_failure(&ConnectionError::LocallyClosed),
        CandidateSetupFailure::ProtocolOrPolicy
    );
    assert_eq!(
        candidate_setup_failure(&std::fs::TryLockError::WouldBlock),
        CandidateSetupFailure::LocalContention
    );
    for kind in [
        std::io::ErrorKind::PermissionDenied,
        std::io::ErrorKind::InvalidData,
        std::io::ErrorKind::UnexpectedEof,
        std::io::ErrorKind::Other,
    ] {
        assert_eq!(
            candidate_setup_failure(&std::io::Error::from(kind)),
            CandidateSetupFailure::ProtocolOrPolicy
        );
    }
    assert_eq!(
        candidate_setup_failure(&std::io::Error::from(std::io::ErrorKind::TimedOut)),
        CandidateSetupFailure::Deadline
    );
}

/// Per-operation, local-only coordination for an explicitly selected fallback.
/// Progress invalidates every prior handoff request; this never grants authority.
#[derive(Clone)]
pub struct RecoveryObserver(tokio::sync::watch::Sender<DeliveryState>);
#[derive(Clone, Copy, Debug, Default)]
pub struct DeliveryState {
    pub revision: u64,
    pub stalled: bool,
    handoff: bool,
    handoff_at: Option<tokio::time::Instant>,
}
impl Default for RecoveryObserver {
    fn default() -> Self {
        Self(tokio::sync::watch::channel(DeliveryState::default()).0)
    }
}
impl RecoveryObserver {
    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<DeliveryState> {
        self.0.subscribe()
    }
    pub fn state(&self) -> DeliveryState {
        *self.0.borrow()
    }
    pub fn request_handoff(&self, revision: u64) {
        self.0.send_if_modified(|state| {
            if state.stalled && state.revision == revision && !state.handoff {
                state.handoff = true;
                state.handoff_at = Some(tokio::time::Instant::now());
                true
            } else {
                false
            }
        });
    }
    async fn wait_handoff<F, Fut>(&self, window: Duration, permission: &F) -> Result<()>
    where
        F: Fn() -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        let mut changes = self.subscribe();
        loop {
            let state = *changes.borrow_and_update();
            if state.stalled
                && state.handoff
                && let Some(ready) = state.handoff_at
            {
                // One existing window starts at this revision's first real
                // Ready. Repeated Ready cannot renew it; delivery cancels it.
                tokio::select! {
                    biased;
                    changed = changes.changed() => {
                        changed.map_err(|_| "recovery observer closed")?;
                        continue;
                    }
                    _ = tokio::time::sleep_until(ready + window) => {}
                }
                permission().await?;
                let current = self.state();
                if current.stalled && current.handoff && current.revision == state.revision {
                    return Ok(());
                }
            }
            changes
                .changed()
                .await
                .map_err(|_| "recovery observer closed")?;
        }
    }

    fn progress(&self) {
        self.0.send_modify(|state| {
            state.revision = state.revision.wrapping_add(1);
            state.stalled = false;
            state.handoff = false;
            state.handoff_at = None;
        });
    }
    fn stalled(&self) {
        self.0.send_modify(|state| state.stalled = true);
    }
}

enum Probe {
    Fresh,
    Silent,
    Unavailable,
}

/// Return a deliberately small, stable description of the selected route.
/// This is used by local diagnostics and contains no endpoint IDs, addresses,
/// relay URLs, or credentials.
fn selected_route(
    transport: &TransportInfo,
    connection: &Connection,
    config: &NetworkConfig,
) -> (&'static str, &'static str) {
    let executor = if transport.isolated {
        "isolated_carrier"
    } else if transport.mode == "peer_relay" {
        "peer_relay"
    } else {
        "primary_endpoint"
    };
    let egress = connection
        .paths()
        .iter()
        .find(|path| path.is_selected())
        .map(|path| match super::transport_kind(path.remote_addr()) {
            "ip" => "direct",
            "peer_relay" => "peer_relay",
            "relay" if matches!(path.remote_addr(), iroh::TransportAddr::Relay(url) if config.allows_relay(url)) => {
                "configured_relay"
            }
            "relay" => "relay",
            _ => "unknown",
        })
        .unwrap_or("unknown");
    (executor, egress)
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct RouteEvidence {
    pub route_generation: Option<u64>,
    pub route_state: &'static str,
    pub selected_executor: &'static str,
    pub selected_egress: &'static str,
    pub fresh_redial_ms: Option<u64>,
    pub authenticated_reconnections: u32,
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
    /// A local-only, identity-free snapshot intended for the netlab and
    /// diagnostic harness. It intentionally omits endpoint IDs, addresses,
    /// relay URLs, and credentials so the result can be attached to an
    /// acceptance report.
    pub fn route_evidence(&self) -> RouteEvidence {
        let (route_generation, route_state, fresh_redial_ms) = match &self.recovery {
            Some(recovery) => match recovery.device.try_lock() {
                Ok(state) => (
                    Some(state.route_generation),
                    if state.changed { "stale" } else { "fresh" },
                    match recovery.recent_redial_ms.load(Ordering::Acquire) {
                        0 => None,
                        value => Some(value),
                    },
                ),
                Err(_) => (None, "unknown", None),
            },
            None => (None, "unmanaged", None),
        };
        let (selected_executor, selected_egress) =
            selected_route(&self.transport, &self.connection, &self.config);
        RouteEvidence {
            route_generation,
            route_state,
            selected_executor,
            selected_egress,
            fresh_redial_ms,
            authenticated_reconnections: self.transport.recoveries,
        }
    }

    pub fn recovery_snapshot(&self) -> Option<RecoverySnapshot> {
        self.recovery.as_ref().map(|r| {
            let (route_generation, route_state) = match r.device.try_lock() {
                Ok(state) => (
                    Some(state.route_generation),
                    if state.changed { "stale" } else { "fresh" },
                ),
                Err(_) => (None, "unknown"),
            };
            let (selected_executor, selected_egress) =
                selected_route(&self.transport, &self.connection, &self.config);
            RecoverySnapshot {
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
                route_generation,
                route_state,
                selected_executor,
                selected_egress,
                fresh_redial_ms: match r.recent_redial_ms.load(Ordering::Acquire) {
                    0 => None,
                    value => Some(value),
                },
            }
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
        self.exchange_until_observed(
            bytes, limit, deadline, monitor, framed, permission, None, false, None,
        )
        .await
    }
    /// Opt-in coordination only. The ordinary exchange has no observer or
    /// alternate-carrier behavior. The caller retains the original deadline.
    #[allow(clippy::too_many_arguments)]
    pub async fn exchange_until_observed<P: Future<Output = Result<()>>>(
        &self,
        bytes: &[u8],
        limit: usize,
        deadline: tokio::time::Instant,
        monitor: bool,
        framed: bool,
        permission: impl Fn() -> P,
        observer: Option<&RecoveryObserver>,
        handoff_on_stall: bool,
        request_ack: Option<&super::RequestAck>,
    ) -> Result<Exchange> {
        if let Some(ack) = request_ack {
            ack.bind()?;
        }
        let observer = observer.filter(|_| monitor && framed && self.recovery.is_some());
        if let Some(observer) = observer {
            observer.progress();
        }
        let phase = AtomicU8::new(0);
        let observed_probe = AtomicU8::new(0);
        let probe_count = AtomicU8::new(0);
        let reported = AtomicU8::new(0);
        let diagnose = monitor && self.recovery.is_some();
        let mut spans = super::recovery_spans::Spans::begin();
        let ack_window = (diagnose && framed && self.config.relay_pool())
            .then(super::recovery_ack::Evidence::new);
        let timeline = pool_monitor::Trace::new(self, &phase, diagnose && framed);
        let mark = |stage, outcome| pool_monitor::mark(timeline.as_ref(), stage, outcome);
        let result: std::result::Result<Result<Exchange>, _> = tokio::time::timeout_at(deadline, async {
            let monitor = monitor && self.recovery.is_some();
            let progress = AtomicU64::new(0);
            let acknowledged_after=AtomicU64::new(0);
            let operation = self.wire(bytes, limit, monitor.then_some(&phase), framed, &progress, &acknowledged_after, ack_window.as_ref(), observer, request_ack);
            tokio::pin!(operation);
            let Some(recovery) = self.recovery.as_ref().filter(|_| monitor) else {
                return Ok(Exchange::Reply(operation.await?));
            };
            let selected = self.connection.paths();
            let selected = selected.iter().find(|p| p.is_selected());
            let (path, rtt, before) = selected.as_ref()
                .map_or((None, Duration::from_millis(100), 0), |p| {
                    (Some(p.id()), p.rtt(), p.stats().frame_tx.stream)
                });
            let native_path=selected.as_ref().map(|p|(p.id(),p.stats().udp_rx.datagrams));
            let carrier_streams=AtomicU64::new(selected.map_or(0,|p|p.stats().frame_rx.stream));
            let report_rx=AtomicU64::new(u64::MAX);
            let report_activity=AtomicU64::new(0);
            let remember_quiet=|| {
                if let Some(observer) = observer { observer.progress(); }
                if let Some(p)=self.connection.paths().iter().find(|p|Some(p.id())==native_path.map(|(id,_)|id)) {
                    carrier_streams.store(p.stats().frame_rx.stream,Ordering::Release);
                }
            };
            let rtt = recovery
                .recent
                .lock()
                .ok()
                .and_then(|recent| {
                    recent
                        .as_ref()
                        .filter(|r| r.connection==self.connection.stable_id() && Some(r.path) == path && r.at.elapsed() <= Duration::from_secs(2))
                        .map(|r| rtt.min(r.elapsed))
                })
                .unwrap_or(rtt);
            // Launch an observation early even if an old RTT estimate is slow.
            // A higher observed RTT still protects its original data from being
            // declared silent too soon. Nothing extends the caller's deadline.
            let window=rtt.saturating_mul(2).clamp(Duration::from_millis(250),Duration::from_millis(750));
            let mut probes=0;let mut proof=None;
            let mut prepared=false;let mut report_attempts=0;let mut preparations=0;
            let mut previous=progress.load(Ordering::Acquire);
            let mut last=tokio::time::Instant::now();
            let mut shared=self.delivery_progress.load(Ordering::Acquire);
            let mut concurrent_delivery=false;
            loop {
                let confirmed={
            let observation = async {
                for _ in 0..20 {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    let current=progress.load(Ordering::Acquire);
                    if current!=previous {mark("progress_reset","application");previous=current;last=tokio::time::Instant::now();proof=None;shared=self.delivery_progress.load(Ordering::Acquire);remember_quiet();continue;}
                    let delivered=self.delivery_progress.load(Ordering::Acquire);
                    if delivered!=shared {
                        mark("progress_reset","shared_delivery");shared=delivered;last=tokio::time::Instant::now();proof=None;
                        concurrent_delivery=true;remember_quiet();continue;
                    }
                    let stage=phase.load(Ordering::Acquire);
                    if !framed && stage==3 {mark("monitor_exit","unframed");return Result::Ok(false);}
                    // Stream/send capacity can become available later. Keep
                    // observing; do not redial or replay to escape local limits.
                    if stage<2 {mark("capacity_wait","pending");continue;}
                    // Normal high-RTT replies get their measured observation
                    // window before any alternate-path preparation.
                    if !prepared && last.elapsed()<window {pool_monitor::budget(timeline.as_ref(),"quiet_wait","initial_window",window);continue;}
                    if !prepared || proof.is_none() {
                        if proof.is_none() && (probes==3 || deadline.saturating_duration_since(tokio::time::Instant::now())<window) {mark("monitor_exit","probe_budget");return Result::Ok(false);}
                        mark("permission_begin","pending");permission().await?;mark("permission_return","allowed");
                        if !prepared && observer.is_some() && proof.is_none() {
                            // Opt-in candidate preparation can overlap native
                            // path validation. It still requires a bounded
                            // fresh transport observation and submitted bytes;
                            // only the later full native decision may hand off.
                            probes+=1;probe_count.store(probes,Ordering::Release);
                            pool_monitor::budget(timeline.as_ref(),"probe_begin","pending",window);
                            proof=Some(recovery.probe(self,window,deadline,timeline.as_ref()).await);
                            mark("probe_return",match proof {Some(Probe::Fresh)=>"fresh",Some(Probe::Silent)=>"silent",_=>"unavailable"});
                            observed_probe.store(match proof {Some(Probe::Fresh)=>1,Some(Probe::Silent)=>2,Some(Probe::Unavailable)=>3,None=>0},Ordering::Release);
                            if progress.load(Ordering::Acquire)==current
                                && matches!(proof,Some(Probe::Fresh|Probe::Silent))
                                && self.connection.paths().iter().any(|p|Some(p.id())==path && p.stats().frame_tx.stream>before)
                                && let Some(observer)=observer
                            { observer.stalled(); }
                        }
                        if !prepared {
                            prepared=true;
                            if let Some((carrier,_))=native_path {
                                let endpoint=self._owner.as_ref().map_or(&recovery.endpoint,|owner|&owner.endpoint);
                                while preparations<5 {
                                    if preparations>0 && observer.is_some_and(|observer| {
                                        let state=observer.state(); state.stalled && state.handoff
                                    }) {mark("prepare_exit","handoff");break;}
                                    let budget=deadline.saturating_duration_since(tokio::time::Instant::now()).saturating_sub(Duration::from_millis(500)).min(Duration::from_millis(750));
                                    if budget.is_zero() {mark("prepare_exit","budget");break;}
                                    if preparations>0 {mark("permission_begin","pending");permission().await?;mark("permission_return","allowed");}
                                    preparations+=1;
                                    let began=tokio::time::Instant::now();
                                    pool_monitor::budget(timeline.as_ref(),"prepare_begin","pending",budget);
                                    let ready=match recovery.probes.clone().try_acquire_owned() {
                                        Ok(_slot)=>endpoint.prepare_alternative_path(self.remote_id(),self.connection.weak_handle(),carrier,budget).await,
                                        Err(_)=>{mark("prepare_refused","capacity_busy");false},
                                    };
                                    if ready && let Some(evidence)=ack_window.as_ref() {evidence.prepared();}
                                    mark("prepare_return",if ready{"ready"}else{"rejected"});
                                    if ready || progress.load(Ordering::Acquire)!=current {break;}
                                    // A fast capacity refusal must not spin. An
                                    // old validation PTO must not monopolize all
                                    // remaining time either. Only bounded path
                                    // validations are repeated, never payloads.
                                    let left=budget.saturating_sub(began.elapsed());
                                    if !left.is_zero() {tokio::time::sleep(left).await;}
                                }
                            }
                        }
                        if proof.is_none() {
                            probes+=1;probe_count.store(probes,Ordering::Release);
                            pool_monitor::budget(timeline.as_ref(),"probe_begin","pending",window);
                            proof=Some(recovery.probe(self,window,deadline,timeline.as_ref()).await);
                            mark("probe_return",match proof {Some(Probe::Fresh)=>"fresh",Some(Probe::Silent)=>"silent",_=>"unavailable"});
                            observed_probe.store(match proof {Some(Probe::Fresh)=>1,Some(Probe::Silent)=>2,Some(Probe::Unavailable)=>3,None=>0},Ordering::Release);
                        }
                        if progress.load(Ordering::Acquire)!=current {mark("progress_reset","after_prepare");previous=progress.load(Ordering::Acquire);last=tokio::time::Instant::now();proof=None;shared=self.delivery_progress.load(Ordering::Acquire);remember_quiet();continue;}
                    }
                    let delivered=self.delivery_progress.load(Ordering::Acquire);
                    if delivered!=shared {
                        mark("progress_reset","after_probe_shared");shared=delivered;last=tokio::time::Instant::now();proof=None;
                        concurrent_delivery=true;remember_quiet();continue;
                    }
                    if matches!(proof,Some(Probe::Unavailable)) {mark("monitor_exit","probe_unavailable");return Result::Ok(false);}
                    let ready_before_ack=ack_window.as_ref().is_some_and(|evidence|evidence.ready_before_ack());
                    let native_at_ack=if matches!(proof,Some(Probe::Fresh|Probe::Silent)) {ack_window.as_ref().and_then(|evidence|evidence.native_at_ack())}else{None};
                    let observed=super::recovery_ack::observation_rtt(self.config.relay_pool(),rtt,Duration::from_millis(acknowledged_after.load(Ordering::Acquire)),ready_before_ack,native_at_ack);
                    pool_monitor::budget(timeline.as_ref(),"rtt_input",if ready_before_ack && native_at_ack.is_some(){"recovered_native"}else{"legacy_elapsed"},observed);
                    let quiet=observed.saturating_add((observed/2).max(Duration::from_millis(200)))
                        .max(if matches!(proof,Some(Probe::Silent)){Duration::from_millis(750)}else{Duration::from_millis(400)});
                    let quiet=if concurrent_delivery {quiet.max(Duration::from_secs(1))} else {quiet};
                    if last.elapsed()<quiet {pool_monitor::budget(timeline.as_ref(),"quiet_wait","measured_quiet",quiet);continue;}
                    let transmitted=self.connection.paths().iter().any(|p|Some(p.id())==path&&p.stats().frame_tx.stream>before);
                    let Some(stats)=self.connection.paths().iter().find(|p|Some(p.id())==native_path.map(|(id,_)|id)).map(|p|p.stats()) else {mark("monitor_exit","old_path_missing");return Result::Ok(false);};
                    // Actual carrier STREAM reception also protects concurrent
                    // readers not yet polled by their application futures.
                    if stats.frame_rx.stream!=carrier_streams.load(Ordering::Acquire)
                        || self.delivery_progress.load(Ordering::Acquire)!=shared {
                        mark("progress_reset","carrier_or_shared");shared=self.delivery_progress.load(Ordering::Acquire);
                        last=tokio::time::Instant::now();proof=None;concurrent_delivery=true;
                        remember_quiet();continue;
                    }
                    report_rx.store(stats.udp_rx.datagrams,Ordering::Release);
                    report_activity.store(shared,Ordering::Release);
                    mark("monitor_confirm",if transmitted{"transmitted"}else{"no_transmission"});
                    return Result::Ok(transmitted && matches!(proof,Some(Probe::Fresh|Probe::Silent)));
                }
                mark("monitor_exit","observations_exhausted");Result::Ok(false)
            };
                    tokio::pin!(observation);
                    tokio::select! {
                        biased;
                        reply=&mut operation=>return Ok(Exchange::Reply(reply?)),
                        proof=&mut observation=>proof?,
                    }
                };
                let mut report_rejected = false;
                if confirmed {
                    if let Some(observer) = observer { observer.stalled(); }
                    mark("permission_begin","pending");
                    tokio::select! {
                        biased;
                        reply=&mut operation=>return Ok(Exchange::Reply(reply?)),
                        allowed=permission()=>allowed?,
                    }
                    mark("permission_return","allowed");
                        let applied=if self.delivery_progress.load(Ordering::Acquire)!=report_activity.load(Ordering::Acquire) {mark("report_skipped","shared_progress");false} else if let Some((path,_))=native_path {
                            let endpoint=self._owner.as_ref().map_or(&recovery.endpoint,|owner|&owner.endpoint);
                            mark("report_begin","pending");reported.store(3,Ordering::Release);
                            let feedback=endpoint.report_unresponsive_path(self.remote_id(),self.connection.weak_handle(),path,before,report_rx.load(Ordering::Acquire),deadline.saturating_duration_since(tokio::time::Instant::now()).min(Duration::from_millis(500)));
                            tokio::pin!(feedback);
                            tokio::select! {
                                biased;
                                reply=&mut operation=>return Ok(Exchange::Reply(reply?)),
                                applied=&mut feedback=>applied,
                            }
                        } else {mark("report_skipped","no_path");false};
                        mark("report_return",if applied{"accepted"}else{"rejected"});report_attempts+=1;
                        reported.store(if applied {2}else{1},Ordering::Release);
                        report_rejected = !applied;
                        eprintln!("{{\"business_recovery\":{{\"path_report\":\"{}\",\"connection_preserved\":true}}}}",if applied {"accepted"}else{"rejected"});
                        if !applied && report_attempts<2
                            && deadline.saturating_duration_since(tokio::time::Instant::now())>Duration::from_millis(500)
                        {
                            // A rejected stale snapshot or cold alternate is not
                            // a permanent liveness conclusion. Re-observe and
                            // prepare once more, retaining the completed TLS
                            // observation and all original deadline/permission
                            // guards. Never replay the business operation.
                            if let Some((carrier,_))=native_path
                                && self.connection.paths().iter().find(|p|p.id()==carrier)
                                    .is_some_and(|p|p.stats().udp_rx.datagrams!=report_rx.load(Ordering::Acquire))
                            {last=tokio::time::Instant::now();}
                            mark("monitor_restart","report_rejected");prepared=false;
                            continue;
                        }

                }
                // An explicitly selected active carrier is owned by the
                // outer fallback controller. Once the bounded path report has
                // been rejected twice, return immediately so that controller
                // can spend the remaining request budget on a fresh carrier.
                if confirmed && handoff_on_stall && report_rejected {
                    mark("monitor_exit","handoff");break Ok(Exchange::Unresponsive);
                }
                if confirmed && let Some(observer) = observer {
                    // Native restoration gets its original observation window.
                    // Any bytes/ACK invalidate the candidate's revision. No
                    // request is replayed and no connection is closed here.
                    let handoff = async {
                        observer.wait_handoff(window, &permission).await?;
                        Result::Ok(Exchange::Unresponsive)
                    };
                    tokio::pin!(handoff);
                    let decision = tokio::select! {
                        biased;
                        reply=&mut operation=>Ok(Exchange::Reply(reply?)),
                        ready=&mut handoff=>ready,
                    };
                    // Observe only after the competitive decision has finished.
                    // These local scalars never grant authority or select a path.
                    static DIAGNOSTIC: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    if matches!(&decision, Ok(Exchange::Unresponsive))
                        && *DIAGNOSTIC.get_or_init(|| std::env::var_os("KHOR_DIAG_TRACE").is_some())
                    {
                        let paths = self.connection.paths();
                        let original_present = paths.iter().any(|p| Some(p.id()) == native_path.map(|(id, _)| id));
                        let relay_only = !paths.is_empty() && paths.iter().all(|p| super::transport_kind(p.remote_addr()) == "relay");
                        let state = observer.state();
                        eprintln!("{{\"business_handoff\":{{\"original_path_present\":{original_present},\"path_count\":{},\"relay_only\":{relay_only},\"progress_invalidated\":{}}}}}", paths.len(), !state.stalled || !state.handoff);
                    }
                    break decision;
                }
                mark("monitor_exit",if confirmed {"reported_wait"}else{"unconfirmed_wait"});
                break Ok(Exchange::Reply(operation.await?));
            }
        }).await;
        let reply = match result {
            Ok(Ok(reply)) => reply,
            Ok(Err(error)) => {
                if let Some(span) = spans.as_mut() {
                    span.outcome = super::recovery_spans::Outcome::PreReplyError;
                }
                pool_monitor::finish(timeline.as_ref(), "request_error");
                if diagnose {
                    failure_event(
                        "request_failed",
                        phase.load(Ordering::Acquire),
                        observed_probe.load(Ordering::Acquire),
                        probe_count.load(Ordering::Acquire),
                        reported.load(Ordering::Acquire),
                        classify_error(error.as_ref()),
                    );
                }
                return Err(error);
            }
            Err(error) => {
                if let Some(span) = spans.as_mut() {
                    span.outcome = super::recovery_spans::Outcome::PreReplyDeadline;
                }
                pool_monitor::finish(timeline.as_ref(), "deadline");
                if diagnose {
                    failure_event(
                        "deadline",
                        phase.load(Ordering::Acquire),
                        observed_probe.load(Ordering::Acquire),
                        probe_count.load(Ordering::Acquire),
                        reported.load(Ordering::Acquire),
                        "deadline_or_permission",
                    );
                }
                return Err(error.into());
            }
        };
        mark(
            "wire_return",
            if matches!(reply, Exchange::Reply(_)) {
                "reply"
            } else {
                "unresponsive"
            },
        );
        // Every Reply, including both biased-select fast exits, crosses the
        // same current-permission barrier before any bytes reach the caller.
        if matches!(reply, Exchange::Reply(_)) {
            if let Some(span) = spans.as_mut() {
                span.reply();
            }
            if tokio::time::Instant::now() >= deadline {
                if let Some(span) = spans.as_mut() {
                    span.outcome = super::recovery_spans::Outcome::ReplyExpired;
                }
                pool_monitor::finish(timeline.as_ref(), "response_expired");
                return error("business response expired before permission check");
            }
            if let Some(span) = spans.as_mut() {
                span.permission_begin();
            }
            mark("permission_begin", "pending");
            match tokio::time::timeout_at(deadline, permission()).await {
                Ok(Ok(())) => {
                    if let Some(span) = spans.as_mut() {
                        span.permission_end();
                    }
                    mark("permission_return", "allowed");
                }
                Ok(Err(error)) => {
                    if let Some(span) = spans.as_mut() {
                        span.permission_end();
                        span.outcome = super::recovery_spans::Outcome::PermissionError;
                    }
                    pool_monitor::finish(timeline.as_ref(), "permission_error");
                    if diagnose {
                        failure_event(
                            "permission_after_reply",
                            phase.load(Ordering::Acquire),
                            observed_probe.load(Ordering::Acquire),
                            probe_count.load(Ordering::Acquire),
                            reported.load(Ordering::Acquire),
                            "permission",
                        );
                    }
                    return Err(error);
                }
                Err(error) => {
                    if let Some(span) = spans.as_mut() {
                        span.outcome = super::recovery_spans::Outcome::PermissionDeadline;
                    }
                    pool_monitor::finish(timeline.as_ref(), "permission_deadline");
                    if diagnose {
                        failure_event(
                            "permission_deadline",
                            phase.load(Ordering::Acquire),
                            observed_probe.load(Ordering::Acquire),
                            probe_count.load(Ordering::Acquire),
                            reported.load(Ordering::Acquire),
                            "permission",
                        );
                    }
                    return Err(error.into());
                }
            }
            if tokio::time::Instant::now() >= deadline {
                if let Some(span) = spans.as_mut() {
                    span.outcome = super::recovery_spans::Outcome::PermissionCompletedTooLate;
                }
                pool_monitor::finish(timeline.as_ref(), "response_expired");
                return error("business response expired after permission check");
            }
        }
        pool_monitor::finish(
            timeline.as_ref(),
            if matches!(reply, Exchange::Reply(_)) {
                "reply"
            } else {
                "unresponsive"
            },
        );
        if let Some(span) = spans.as_mut() {
            span.outcome = if matches!(reply, Exchange::Reply(_)) {
                super::recovery_spans::Outcome::Complete
            } else {
                super::recovery_spans::Outcome::Unresponsive
            };
        }
        Ok(reply)
    }
    #[allow(clippy::too_many_arguments)]
    async fn wire(
        &self,
        bytes: &[u8],
        limit: usize,
        phase: Option<&AtomicU8>,
        framed: bool,
        progress: &AtomicU64,
        acknowledged_after: &AtomicU64,
        ack_window: Option<&super::recovery_ack::Evidence>,
        observer: Option<&RecoveryObserver>,
        request_ack: Option<&super::RequestAck>,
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
            let response = read_response(
                &mut streams.recv,
                limit,
                framed,
                progress,
                &self.delivery_progress,
                observer,
            );
            tokio::pin!(response);
            match phase {
                None if request_ack.is_none() => response.await?,
                _ => {
                    let acknowledged = streams.send.stopped();
                    tokio::pin!(acknowledged);
                    tokio::select! {
                        biased;
                        reply=&mut response=>reply?,
                        stopped=&mut acknowledged=>{
                            if stopped?.is_some() {return error("peer stopped the request");}
                            if let Some(ack)=request_ack {ack.complete();}
                            if let Some(evidence)=ack_window {
                                evidence.acknowledge(|| {
                                    let paths=self.connection.paths();
                                    if paths.is_empty() || paths.len()>8 || paths.iter().any(|path|match path.remote_addr(){
                                        iroh::TransportAddr::Relay(url)=>!self.config.allows_relay(url),
                                        iroh::TransportAddr::Ip(_)=>!self.config.automatic(),
                                        _=>true,
                                    }) {return None;}
                                    // Use every registered native path on this original
                                    // connection, including a slower original carrier.
                                    // Never choose only the new low-RTT route.
                                    super::recovery_ack::maximum_native_rtt(paths.iter().map(|path|path.rtt()))
                                });
                            }
                            acknowledged_after.store(started.elapsed().as_millis().min(u64::MAX as u128) as u64,Ordering::Release);
                            progress.fetch_add(1,Ordering::Release);
                            if let Some(observer) = observer { observer.progress(); }
                            self.delivery_progress.fetch_add(1,Ordering::Release);
                            if let Some(phase)=phase {phase.store(3,Ordering::Release);}response.await?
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
                .map(|p| p.id());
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
        tokio::time::timeout_at(deadline, async {
            let mut state = recovery.device.lock().await;
            if recovery.closed.load(Ordering::Acquire) {
                return error("endpoint closed");
            }
            let route = state.address.ok_or("peer route hint missing")?;
            // Retire both the route generation and its owner before dialing.
            // A failed outer connection must never keep its old MemoryLookup
            // carrier eligible for the replacement.
            state.route_generation = state.route_generation.wrapping_add(1);
            let recovery_generation = state.route_generation;
            state.changed = true;
            let stale_owner = state.isolated.take();
            drop(state);
            self.connection
                .close(1u32.into(), b"unresponsive business transport");
            let mut paths = self.connection.paths_stream();
            if paths.wait_any(|_| false).await.is_some() {
                return error("connection did not close");
            }
            if let Some(owner) = stale_owner {
                owner.release_slot();
                let endpoint = owner.endpoint.clone();
                tokio::spawn(async move {
                    let _ = tokio::time::timeout(WITHIN, endpoint.close()).await;
                });
            }
            let redial_started = tokio::time::Instant::now();
            let (connection, owner) = recovery
                .fresh_dial(self.remote_id(), route, &self.config, deadline)
                .await?;
            recovery.recent_redial_ms.store(
                redial_started.elapsed().as_millis().min(u64::MAX as u128) as u64,
                Ordering::Release,
            );
            if recovery.closed.load(Ordering::Acquire) || connection.remote_id() != self.remote_id()
            {
                connection.close(1u32.into(), b"closed or identity changed");
                return error("recovery closed or identity mismatch");
            }
            self.config.check_connection(&connection)?;
            let mut state = recovery.device.lock().await;
            if state.route_generation != recovery_generation {
                connection.close(1u32.into(), b"route generation superseded");
                return error("route generation superseded during recovery");
            }
            state.isolated = owner.clone();
            state.changed = false;
            let local_addresses = owner
                .as_ref()
                .map_or(&recovery.endpoint, |o| &o.endpoint)
                .bound_sockets();
            Ok(Self {
                delivery_progress: AtomicU64::new(0),
                connection,
                transport: TransportInfo {
                    business_reply: None,
                    address_discovery: None,
                    isolated: owner.is_some(),
                    local_addresses,
                    mode: self.config.mode(),
                    paths: vec![],
                    recoveries: self.transport.recoveries.saturating_add(1),
                    probe_attempts: 0,
                },
                _owner: owner,
                config: self.config.clone(),
                recovery: Some(recovery.clone()),
            })
        })
        .await?
    }
}
// A probe only authenticates a fresh transport. It never carries the pending
// operation, selects a replacement path, or relaxes the native path guard.
// Native automatic policies may observe only their explicitly authorized Relay
// origins. Legacy IP and strict Relay eligibility remains unchanged.
pub(super) fn probe_hint(
    config: &NetworkConfig,
    route: Option<Address>,
    peer: DeviceId,
    include_relays: bool,
) -> Option<EndpointAddr> {
    match route? {
        Address::NativeAuto
            if config.native_automatic() && (config.relay_pool() || include_relays) =>
        {
            config.check_address(Address::NativeAuto).ok()?;
            config.with_relay_hints(EndpointAddr::new(peer)).ok()
        }
        Address::Ip(address) => {
            let hint = EndpointAddr::new(peer).with_ip_addr(address);
            if include_relays {
                config.with_relay_hints(hint).ok()
            } else {
                Some(hint)
            }
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProbeRoute {
    address: Option<Address>,
    generation: u64,
    changed: bool,
}
impl ProbeRoute {
    fn snapshot(state: &DeviceState) -> Self {
        Self {
            address: state.address,
            generation: state.route_generation,
            changed: state.changed,
        }
    }
}
fn guarded_probe(config: &NetworkConfig) -> bool {
    config.relay_pool() || config.native_automatic()
}
fn probe_route<'a>(
    state: tokio::sync::MutexGuard<'a, DeviceState>,
    guarded: bool,
) -> (ProbeRoute, Option<tokio::sync::MutexGuard<'a, DeviceState>>) {
    let route = ProbeRoute::snapshot(&state);
    // A guarded native observation is read-only. Never serialize sibling handshakes by
    // keeping their shared device lock through a bounded network await.
    (route, (!guarded).then_some(state))
}

impl Recovery {
    async fn fresh_dial(
        &self,
        peer: DeviceId,
        route: Address,
        config: &NetworkConfig,
        deadline: tokio::time::Instant,
    ) -> Result<(Connection, Option<Arc<Outbound>>)> {
        if config.native_automatic() {
            config.check_address(route)?;
            // The failed QUIC connection was closed above. Reuse the native
            // endpoint/registration so sibling peers and ALPNs retain theirs.
            let hint = config.with_relay_hints(EndpointAddr::new(peer))?;
            let connection = connect_native(&self.endpoint, hint, self.alpn, config).await?;
            return Ok((connection, None));
        }
        let permit = self
            .isolation_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| std::io::Error::other("fresh recovery carrier capacity reached"))?;
        let bind = match self.bind {
            Address::Relay => Address::Relay,
            Address::NativeAuto => {
                return error("native auto cannot allocate a fresh Relay endpoint");
            }
            Address::Ip(mut bind) => {
                bind.set_port(0);
                Address::Ip(bind)
            }
        };
        let hint = match route {
            Address::NativeAuto => return error("native auto policy mismatch"),
            Address::Relay => config.with_relay_hints(EndpointAddr::new(peer))?,
            Address::Ip(address) => {
                let mut hint = EndpointAddr::new(peer).with_ip_addr(address);
                if config.automatic() {
                    hint = config.with_relay_hints(hint)?;
                }
                hint
            }
        };
        let hints = MemoryLookup::default();
        hints.set_endpoint_info(hint.clone());
        let events = super::network_events::subscribe(config.platform_network_changes());
        let endpoint = build_with_until(
            self.endpoint.secret_key().clone(),
            bind,
            hints,
            false,
            config,
            deadline,
        )
        .await?;
        let owner = Arc::new(Outbound {
            _network_events: super::network_events::attach(&endpoint, events),
            endpoint,
            permit: std::sync::Mutex::new(Some(permit)),
        });
        let connection = connect_native(&owner.endpoint, hint, self.alpn, config).await?;
        Ok((connection, Some(owner)))
    }

    async fn probe(
        &self,
        original: &OpenedConnection,
        window: Duration,
        deadline: tokio::time::Instant,
        timeline: Option<&pool_monitor::Trace<'_>>,
    ) -> Probe {
        let Ok(_slot) = self.probes.clone().try_acquire_owned() else {
            pool_monitor::mark(timeline, "probe_refused", "capacity_busy");
            return Probe::Unavailable;
        };
        let Ok(state) = self.device.try_lock() else {
            pool_monitor::mark(timeline, "probe_refused", "device_busy");
            return Probe::Unavailable;
        };
        if self.closed.load(Ordering::Acquire) {
            pool_monitor::mark(timeline, "probe_refused", "closed");
            return Probe::Unavailable;
        }
        let guarded = guarded_probe(&original.config);
        let (route, _legacy_guard) = probe_route(state, guarded);
        if guarded && route.changed {
            pool_monitor::mark(timeline, "probe_refused", "route_changed");
            return Probe::Unavailable;
        }
        let endpoint = original
            ._owner
            .as_ref()
            .map_or(&self.endpoint, |owner| &owner.endpoint);
        let Some(hint) = probe_hint(
            &original.config,
            route.address,
            original.remote_id(),
            original._owner.is_none(),
        ) else {
            pool_monitor::mark(timeline, "probe_refused", "hint_unavailable");
            return Probe::Unavailable;
        };
        self.stage.store(4, Ordering::Release);
        self.attempts.fetch_add(1, Ordering::Relaxed);
        let observed = match tokio::time::timeout_at(
            deadline.min(tokio::time::Instant::now() + window),
            endpoint.connect(hint, ALPN),
        )
        .await
        {
            Ok(Ok(connection)) => {
                connection.close(0u32.into(), b"fresh transport observation complete");
                Probe::Fresh
            }
            Ok(Err(_)) => Probe::Unavailable,
            Err(_) => Probe::Silent,
        };
        if guarded {
            let Ok(state) = self.device.try_lock() else {
                pool_monitor::mark(timeline, "probe_refused", "post_device_busy");
                return Probe::Unavailable;
            };
            if self.closed.load(Ordering::Acquire) || ProbeRoute::snapshot(&state) != route {
                pool_monitor::mark(timeline, "probe_refused", "post_route_changed");
                return Probe::Unavailable;
            }
        }
        observed
    }
}

// Negotiated transport envelopes: at most 25 empty progress frames followed
// by one bounded response. A progress frame is never a successful operation.
async fn read_response(
    recv: &mut RecvStream,
    limit: usize,
    framed: bool,
    progress: &AtomicU64,
    shared: &AtomicU64,
    observer: Option<&RecoveryObserver>,
) -> Result<Vec<u8>> {
    if !framed {
        let bytes = recv.read_to_end(limit).await?;
        shared.fetch_add(1, Ordering::Release);
        return Ok(bytes);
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
        if let Some(observer) = observer {
            observer.progress();
        }
        shared.fetch_add(1, Ordering::Release);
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

fn failure_event(kind: &str, phase: u8, probe: u8, count: u8, reported: u8, category: &str) {
    let stage = match phase {
        0 => "open_stream",
        1 => "write_request",
        2 => "read_unacknowledged",
        _ => "read_response",
    };
    let probe = match probe {
        1 => "fresh_handshake",
        2 => "silent",
        3 => "unavailable",
        _ => "none_or_pending",
    };
    let report = match reported {
        1 => "rejected",
        2 => "accepted",
        3 => "pending_or_cancelled",
        _ => "not_attempted",
    };
    eprintln!(
        "{{\"business_recovery_failure\":{{\"kind\":\"{}\",\"stage\":\"{}\",\"probe\":\"{}\",\"probe_observations\":{},\"path_report\":\"{}\",\"redialed\":false,\"error_class\":\"{}\"}}}}",
        kind, stage, probe, count, report, category
    );
}

// Never format a peer-supplied reason. Only native error variants cross this boundary.
fn classify_error(error: &(dyn std::error::Error + 'static)) -> &'static str {
    use iroh::endpoint::{ConnectionError, ReadError, ReadToEndError, StoppedError, WriteError};
    let mut current = Some(error);
    for _ in 0..8 {
        let Some(error) = current else {
            break;
        };
        if let Some(error) = error.downcast_ref::<ConnectionError>() {
            return match error {
                ConnectionError::VersionMismatch => "quic_version_mismatch",
                ConnectionError::TransportError(error) => match u64::from(error.code) {
                    0x9 => "quic_connection_id_limit",
                    0xa => "quic_protocol_violation",
                    0x10 => "quic_no_viable_path",
                    _ => "quic_transport_error",
                },
                ConnectionError::ConnectionClosed(error) => match u64::from(error.error_code) {
                    0x9 => "peer_quic_connection_id_limit",
                    0xa => "peer_quic_protocol_violation",
                    0x10 => "peer_quic_no_viable_path",
                    _ => "quic_peer_transport_closed",
                },
                ConnectionError::ApplicationClosed(_) => "quic_peer_application_closed",
                ConnectionError::Reset => "quic_stateless_reset",
                ConnectionError::TimedOut => "quic_idle_timeout",
                ConnectionError::LocallyClosed => "quic_local_closed",
                ConnectionError::CidsExhausted => "quic_connection_ids_exhausted",
            };
        }
        if matches!(error.downcast_ref::<ReadError>(), Some(ReadError::Reset(_))) {
            return "stream_reset_by_peer";
        }
        if matches!(
            error.downcast_ref::<ReadError>(),
            Some(ReadError::ClosedStream)
        ) {
            return "read_stream_closed";
        }
        if matches!(
            error.downcast_ref::<WriteError>(),
            Some(WriteError::Stopped(_))
        ) {
            return "stream_stopped_by_peer";
        }
        if matches!(
            error.downcast_ref::<WriteError>(),
            Some(WriteError::ClosedStream)
        ) {
            return "write_stream_closed";
        }
        if matches!(
            error.downcast_ref::<ReadToEndError>(),
            Some(ReadToEndError::TooLong)
        ) {
            return "response_too_long";
        }
        if matches!(
            error.downcast_ref::<ReadError>(),
            Some(ReadError::ZeroRttRejected)
        ) || matches!(
            error.downcast_ref::<WriteError>(),
            Some(WriteError::ZeroRttRejected)
        ) || matches!(
            error.downcast_ref::<StoppedError>(),
            Some(StoppedError::ZeroRttRejected)
        ) {
            return "zero_rtt_rejected";
        }
        if let Some(error) = error.downcast_ref::<std::io::Error>() {
            // Exact local literals only; never emit the source string.
            match error.to_string().as_str() {
                "connection violated auto_direct_relay allowed routes" => {
                    return "route_policy_violation";
                }
                "peer stopped the request" => return "peer_stopped_request",
                "too many progress frames" => return "progress_frame_limit",
                "progress response oversized" => return "progress_response_limit",
                "final response missing" => return "final_response_missing",
                "invalid final response frame" => return "final_response_frame_invalid",
                _ => {}
            }
        }
        current = error.source();
    }
    "local_policy_or_protocol_error"
}

#[cfg(test)]
pub(super) fn classify_error_for_test(error: &(dyn std::error::Error + 'static)) -> &'static str {
    classify_error(error)
}

#[cfg(test)]
mod observer_tests {
    use super::*;

    async fn poll_once<F: Future>(mut future: std::pin::Pin<&mut F>) -> std::task::Poll<F::Output> {
        std::future::poll_fn(|cx| std::task::Poll::Ready(future.as_mut().poll(cx))).await
    }

    #[tokio::test]
    async fn single_native_probe_releases_device_lock_and_cancellation_reclaims_it() -> Result<()> {
        for (config, guarded) in [
            (
                NetworkConfig::public_native_auto_direct_relay("https://relay.example/")?,
                true,
            ),
            (
                NetworkConfig::public_relay_only("https://relay.example/")?,
                false,
            ),
            (
                NetworkConfig::public_auto_direct_relay("https://relay.example/")?,
                false,
            ),
            (NetworkConfig::default(), false),
        ] {
            let device = Mutex::new(DeviceState::default());
            let mut observation = Box::pin(async {
                let (_route, _retained) = probe_route(device.lock().await, guarded_probe(&config));
                std::future::pending::<()>().await;
            });
            assert!(poll_once(observation.as_mut()).await.is_pending());
            assert_eq!(device.try_lock().is_ok(), guarded);
            drop(observation);
            assert!(
                device.try_lock().is_ok(),
                "canceled probe retained the device lock"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn pool_observation_releases_device_lock_but_legacy_retains_it() {
        for pool in [true, false] {
            let device = Mutex::new(DeviceState::default());
            let observation = async {
                let (_route, _retained) = probe_route(device.lock().await, pool);
                std::future::pending::<()>().await;
            };
            tokio::pin!(observation);
            assert!(poll_once(observation.as_mut()).await.is_pending());
            // This is a real second task's acquisition while the original
            // observation future remains pending, not after it has returned.
            let sibling = async { device.try_lock().is_ok() };
            assert_eq!(sibling.await, pool);
        }
    }
    #[test]
    fn released_pool_snapshot_never_accepts_changed_route_generation_or_retirement() {
        let mut state = DeviceState {
            address: Some(Address::NativeAuto),
            route_generation: 7,
            ..Default::default()
        };
        let route = ProbeRoute::snapshot(&state);
        state.route_generation = 8;
        assert_ne!(ProbeRoute::snapshot(&state), route);
        state.route_generation = 7;
        state.changed = true;
        assert_ne!(ProbeRoute::snapshot(&state), route);
        state.changed = false;
        state.address = Some(Address::Relay);
        assert_ne!(ProbeRoute::snapshot(&state), route);
        state.address = Some(Address::NativeAuto);
        assert_eq!(ProbeRoute::snapshot(&state), route);
    }

    #[tokio::test(start_paused = true)]
    async fn late_ready_keeps_the_existing_observation_window() {
        let observer = RecoveryObserver::default();
        observer.stalled();
        let window = Duration::from_millis(250);
        let allow = || async { Ok(()) };
        let handoff = observer.wait_handoff(window, &allow);
        tokio::pin!(handoff);
        assert!(poll_once(handoff.as_mut()).await.is_pending());
        // Native recovery was observed long before this candidate became Ready.
        tokio::time::advance(Duration::from_secs(2)).await;
        observer.request_handoff(observer.state().revision);
        assert!(
            poll_once(handoff.as_mut()).await.is_pending(),
            "late Ready consumed the old window"
        );
        tokio::time::advance(window - Duration::from_millis(1)).await;
        assert!(poll_once(handoff.as_mut()).await.is_pending());
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(matches!(
            poll_once(handoff.as_mut()).await,
            std::task::Poll::Ready(Ok(()))
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn repeated_ready_cannot_renew_the_observation_window() {
        let observer = RecoveryObserver::default();
        observer.stalled();
        let revision = observer.state().revision;
        observer.request_handoff(revision);
        let allow = || async { Ok(()) };
        let handoff = observer.wait_handoff(Duration::from_millis(250), &allow);
        tokio::pin!(handoff);
        assert!(poll_once(handoff.as_mut()).await.is_pending());
        tokio::time::advance(Duration::from_millis(200)).await;
        observer.request_handoff(revision);
        assert!(poll_once(handoff.as_mut()).await.is_pending());
        tokio::time::advance(Duration::from_millis(50)).await;
        assert!(matches!(
            poll_once(handoff.as_mut()).await,
            std::task::Poll::Ready(Ok(()))
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn progress_cancels_ready_and_a_new_revision_needs_its_own_window() {
        let observer = RecoveryObserver::default();
        observer.stalled();
        let old = observer.state().revision;
        observer.request_handoff(old);
        let permissions = AtomicU8::new(0);
        let allow = || async {
            permissions.fetch_add(1, Ordering::SeqCst);
            Ok(())
        };
        let handoff = observer.wait_handoff(Duration::from_millis(250), &allow);
        tokio::pin!(handoff);
        assert!(poll_once(handoff.as_mut()).await.is_pending());
        tokio::time::advance(Duration::from_millis(100)).await;
        observer.progress();
        observer.stalled();
        observer.request_handoff(old);
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(poll_once(handoff.as_mut()).await.is_pending());
        assert_eq!(permissions.load(Ordering::SeqCst), 0);
        observer.request_handoff(observer.state().revision);
        assert!(poll_once(handoff.as_mut()).await.is_pending());
        tokio::time::advance(Duration::from_millis(250)).await;
        assert!(matches!(
            poll_once(handoff.as_mut()).await,
            std::task::Poll::Ready(Ok(()))
        ));
        assert_eq!(permissions.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn handoff_preserves_permission_denial_and_the_original_total_deadline() {
        let observer = RecoveryObserver::default();
        observer.stalled();
        observer.request_handoff(observer.state().revision);
        let permissions = AtomicU8::new(0);
        let deny = || async {
            permissions.fetch_add(1, Ordering::SeqCst);
            error("test permission denied")
        };
        let deadline = tokio::time::Instant::now() + Duration::from_millis(100);
        let bounded = tokio::time::timeout_at(
            deadline,
            observer.wait_handoff(Duration::from_millis(250), &deny),
        );
        tokio::pin!(bounded);
        assert!(poll_once(bounded.as_mut()).await.is_pending());
        tokio::time::advance(Duration::from_millis(100)).await;
        assert!(matches!(
            poll_once(bounded.as_mut()).await,
            std::task::Poll::Ready(Err(_))
        ));
        assert_eq!(
            permissions.load(Ordering::SeqCst),
            0,
            "grace extended the original budget"
        );
        let handoff = observer.wait_handoff(Duration::from_millis(250), &deny);
        tokio::pin!(handoff);
        assert!(poll_once(handoff.as_mut()).await.is_pending());
        tokio::time::advance(Duration::from_millis(150)).await;
        let std::task::Poll::Ready(Err(error)) = poll_once(handoff.as_mut()).await else {
            panic!("eligible handoff bypassed current permission denial");
        };
        assert_eq!(error.to_string(), "test permission denied");
        assert_eq!(permissions.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn ineffective_ready_does_not_notify_watchers() {
        let observer = RecoveryObserver::default();
        let mut changes = observer.subscribe();
        observer.request_handoff(0);
        assert!(
            !changes.has_changed().unwrap(),
            "Ready without a stall notified"
        );
        observer.stalled();
        changes.borrow_and_update();
        let revision = observer.state().revision;
        observer.request_handoff(revision.wrapping_add(1));
        assert!(!changes.has_changed().unwrap(), "stale Ready notified");
        observer.request_handoff(revision);
        assert!(changes.has_changed().unwrap());
        changes.borrow_and_update();
        for _ in 0..1024 {
            observer.request_handoff(revision);
            assert!(!changes.has_changed().unwrap(), "duplicate Ready notified");
        }
        observer.progress();
        changes.borrow_and_update();
        observer.request_handoff(revision);
        assert!(!changes.has_changed().unwrap(), "cancelled Ready notified");
    }

    #[test]
    fn progress_and_new_operations_invalidate_every_old_handoff() {
        let observer = RecoveryObserver::default();
        observer.request_handoff(0);
        assert!(!observer.state().handoff);
        observer.stalled();
        let old = observer.state().revision;
        observer.request_handoff(old);
        assert!(observer.state().handoff);
        observer.progress();
        assert!(!observer.state().stalled);
        assert!(!observer.state().handoff);
        observer.stalled();
        observer.request_handoff(old);
        assert!(
            !observer.state().handoff,
            "late candidate took a new operation"
        );
        observer.request_handoff(observer.state().revision);
        assert!(observer.state().handoff);
    }

    #[test]
    fn application_failures_are_not_reclassified_as_transport_failures() {
        let stopped = std::io::Error::other("peer stopped the request");
        assert_eq!(classify_error_for_test(&stopped), "peer_stopped_request");
        assert!(!is_transport_failure(&stopped));

        let invalid = std::io::Error::other("invalid final response frame");
        assert_eq!(
            classify_error_for_test(&invalid),
            "final_response_frame_invalid"
        );
        assert!(!is_transport_failure(&invalid));
    }

    #[test]
    fn route_policy_failure_is_recoverable_but_unclassified_errors_are_not() {
        let policy = std::io::Error::other("connection violated auto_direct_relay allowed routes");
        assert_eq!(classify_error_for_test(&policy), "route_policy_violation");
        assert!(is_transport_failure(&policy));

        let other = std::io::Error::other("unrelated application failure");
        assert_eq!(
            classify_error_for_test(&other),
            "local_policy_or_protocol_error"
        );
        assert!(!is_transport_failure(&other));
    }
}
