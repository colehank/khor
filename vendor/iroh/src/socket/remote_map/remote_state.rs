// Khor: reviewed native extensions.
// Exact baseline and reversible patches: docs/architecture/evidence/p24/iroh-vendor.json.
use std::{
    collections::{BTreeSet, VecDeque},
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    task::Poll,
};

use iroh_base::{EndpointId, RelayUrl, TransportAddr};
use n0_error::StackResultExt;
use n0_future::{
    FuturesUnordered, FuturesUnorderedBounded, MaybeFuture, MergeUnbounded, Stream, StreamExt,
    boxed::BoxStream,
    future::{Boxed, now_or_never},
    task::JoinSet,
    time::{self, Duration, Instant},
};
use n0_watcher::Watcher;
use noq::{Closed, PathStats, PathStatus, WeakConnectionHandle};
use noq_proto::{PathError, PathEvent as NoqPathEvent, PathId, n0_nat_traversal};
use rustc_hash::FxHashMap;
use smallvec::{SmallVec, smallvec};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use tracing::{Instrument, Level, Span, debug, error, event, info_span, instrument, trace, warn};

use self::path_state::RemotePathState;
pub(crate) use self::path_watcher::PathStateReceiver;
pub use self::{
    path_watcher::{Path, PathEvent, PathEventStream, PathList, PathListIter, PathListStream},
    remote_info::{RemoteInfo, TransportAddrInfo, TransportAddrUsage},
};
use super::{MappedAddrs, Source};
use crate::{
    address_lookup::{AddressLookupFailed, AddressLookupServices, Item as AddressLookupItem},
    endpoint::DirectAddr,
    socket::ack_observation::{AckObservationRegistry, AckRegistration, PathAckObservation},
    socket::ack_optimization::{AckMove, AckOptimizer},
    socket::{
        Metrics as SocketMetrics, RELAY_PATH_MAX_IDLE_TIMEOUT,
        remote_map::remote_state::path_watcher::PathStateSender,
        transports::{self, OwnedTransmit, TransportsSender},
    },
};

mod path_state;
mod path_watcher;
mod remote_info;

/// How often to attempt holepunching.
///
/// If there have been no changes to the NAT address candidates, holepunching will not be
/// attempted more frequently than at this interval.
const HOLEPUNCH_ATTEMPTS_INTERVAL: Duration = Duration::from_secs(5);

/// The latency at or under which we don't try to upgrade to a better path.
const GOOD_ENOUGH_LATENCY: Duration = Duration::from_millis(10);

// TODO: use this
// /// How long since the last activity we try to keep an established endpoint peering alive.
// ///
// /// It's also the idle time at which we stop doing QAD queries to keep NAT mappings alive.
// pub(super) const SESSION_ACTIVE_TIMEOUT: Duration = Duration::from_secs(45);

/// How often we try to upgrade to a better path.
///
/// Even if we have some non-relay route that works.
const UPGRADE_INTERVAL: Duration = Duration::from_secs(60);

/// The time after which an idle [`RemoteStateActor`] stops.
///
/// The actor only enters the idle state if no connections are active and no inbox senders exist
/// apart from the one stored in the endpoint map. Stopping and restarting the actor in this state
/// is not an issue; a timeout here serves the purpose of not stopping-and-recreating actors
/// in a high frequency, and to keep data about previous path around for subsequent connections.
const ACTOR_MAX_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

// QUIC retransmits dropped Initials; a blocked transport must not retain them indefinitely.
const DATAGRAM_SEND_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_DATAGRAM_SEND_TASKS: usize = 16;
// Observer-only cap. Exhaustion retires observation, never a data connection.
const MAX_ACK_OBSERVERS: usize = 16;

/// A stream of events from all paths for all connections.
///
/// The connection is identified using [`ConnId`].  The event `Err` variant happens when the
/// actor has lagged processing the events, which is rather critical for us.
type PathEvents = MergeUnbounded<
    Pin<Box<dyn Stream<Item = (ConnId, Result<NoqPathEvent, noq::Lagged>)> + Send + Sync>>,
>;

/// A stream of events of announced NAT traversal candidate addresses for all connections.
///
/// The connection is identified using [`ConnId`].
type AddrEvents = MergeUnbounded<
    Pin<
        Box<
            dyn Stream<Item = (ConnId, Result<n0_nat_traversal::Event, noq::Lagged>)> + Send + Sync,
        >,
    >,
>;

/// The state we need to know about a single remote endpoint.
///
/// This actor manages all connections to the remote endpoint.  It will trigger holepunching
/// and select the best path etc.
pub(super) struct RemoteStateActor {
    /// All connections we have to this remote endpoint.
    connections: FxHashMap<ConnId, ConnectionState>,
    /// State of the actor and hooks into the rest of the remote endpoint.
    ///
    /// This is on a separate struct so that we can have parallel mutable borrows to
    /// `connections` and `state`.
    state: State,
}

/// State of the [`RemoteStateActor`] and hooks into the rest of the remote endpoint.
struct State {
    /// The endpoint ID of the remote endpoint.
    endpoint_id: EndpointId,

    // Hooks into the rest of the Socket.
    //
    /// Metrics.
    metrics: Arc<SocketMetrics>,
    /// Our local addresses.
    ///
    /// These are our local addresses and any reflexive transport addresses.
    local_direct_addrs: n0_watcher::Direct<BTreeSet<DirectAddr>>,
    /// The mapped addresses for this endpoint.
    mapped_addrs: MappedAddrs,
    /// Address lookup service, cloned from the socket.
    address_lookup: AddressLookupServices,

    // Internal state - Noq Connections we are managing.
    //
    /// Notifications when connections are closed.
    connections_close: FuturesUnordered<OnClosed>,
    ack_wakes: Option<
        FuturesUnorderedBounded<
            Pin<Box<dyn std::future::Future<Output = (ConnId, std::num::NonZeroU64)> + Send>>,
        >,
    >,
    ack_at: Option<Instant>,
    ack_optimizer: Option<AckOptimizer>,
    ack_optimization_at: Option<Instant>,
    ack_pending: Vec<(ConnId, std::num::NonZeroU64)>,
    /// Events emitted by Noq about path changes, for all paths, all connections.
    path_events: PathEvents,
    /// A stream of events of announced NAT traversal candidate addresses for all connections.
    addr_events: AddrEvents,

    // Internal state - Holepunching and path state.
    //
    /// All possible paths we are aware of.
    ///
    /// These paths might be entirely impossible to use, since they are added by Address Lookup
    /// mechanisms.  The are only potentially usable.
    paths: RemotePathState,
    /// Information about the last holepunching attempt.
    last_holepunch: Option<HolepunchAttempt>,
    last_activity_probe: Option<Instant>,

    /// The path we currently consider the preferred path to the remote endpoint.
    ///
    /// **We expect this path to work.** If we become aware this path is broken then it is
    /// set back to `None`.  Having a selected path does not mean we may not be able to get
    /// a better path: e.g. when the selected path is a relay path we still need to trigger
    /// holepunching regularly.
    ///
    /// We only select a path once the path is functional in Noq.
    selected_path: Option<transports::FourTuple>,
    /// Time at which we should schedule the next holepunch attempt.
    scheduled_holepunch: Option<Instant>,
    /// When to next attempt opening paths in [`Self::pending_open_paths`].
    scheduled_open_path: Option<Instant>,
    /// Paths which we still need to open.
    ///
    /// They failed to open because we did not have enough CIDs issued by the remote.
    pending_open_paths: VecDeque<transports::FourTuple>,

    // Internal state - address lookup
    //
    /// Stream of Address Lookup results, or always pending if Address Lookup is not running.
    address_lookup_stream: Option<BoxStream<Result<AddressLookupItem, AddressLookupFailed>>>,

    /// The path selector used to pick the preferred path among the candidates.
    path_selector: Arc<dyn PathSelector>,
}

impl RemoteStateActor {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        endpoint_id: EndpointId,
        local_direct_addrs: n0_watcher::Direct<BTreeSet<DirectAddr>>,
        mapped_addrs: MappedAddrs,
        metrics: Arc<SocketMetrics>,
        address_lookup: AddressLookupServices,
        path_selector: Arc<dyn PathSelector>,
    ) -> Self {
        let observe_acks = path_selector.ack_observation_registry().is_some();
        let optimize_acks = path_selector.ack_speed_optimization();
        Self {
            connections: FxHashMap::default(),
            state: State {
                endpoint_id,
                metrics: metrics.clone(),
                local_direct_addrs,
                mapped_addrs,
                address_lookup,
                connections_close: Default::default(),
                ack_wakes: observe_acks.then(|| FuturesUnorderedBounded::new(MAX_ACK_OBSERVERS)),
                ack_at: None,
                ack_optimizer: optimize_acks.then(AckOptimizer::default),
                ack_optimization_at: None,
                ack_pending: if observe_acks {
                    Vec::with_capacity(MAX_ACK_OBSERVERS)
                } else {
                    Vec::new()
                },
                path_events: Default::default(),
                addr_events: Default::default(),
                paths: RemotePathState::new(metrics),
                last_holepunch: None,
                last_activity_probe: None,
                selected_path: Default::default(),
                scheduled_holepunch: None,
                scheduled_open_path: None,
                pending_open_paths: VecDeque::new(),
                address_lookup_stream: None,
                path_selector,
            },
        }
    }

    pub(super) fn start(
        self,
        initial_msgs: Vec<RemoteStateMessage>,
        tasks: &mut JoinSet<(EndpointId, Vec<RemoteStateMessage>)>,
        shutdown_token: CancellationToken,
        parent_span: Span,
    ) -> mpsc::Sender<RemoteStateMessage> {
        let (tx, rx) = mpsc::channel(16);
        let endpoint_id = self.state.endpoint_id;

        // Ideally we'd use the endpoint span as parent.  We'd have to plug that span into
        // here somehow.  Instead we have no parent and explicitly set the me attribute.  If
        // we don't explicitly set a span we get the spans from whatever call happens to
        // first create the actor, which is often very confusing as it then keeps those
        // spans for all logging of the actor.
        tasks.spawn(
            self.run(initial_msgs, rx, shutdown_token)
                .instrument(info_span!(
                    parent: parent_span,
                    "RemoteStateActor",
                    remote = %endpoint_id.fmt_short(),
                )),
        );
        tx
    }

    /// Runs the main loop of the actor.
    async fn run(
        mut self,
        initial_msgs: Vec<RemoteStateMessage>,
        mut inbox: mpsc::Receiver<RemoteStateMessage>,
        shutdown_token: CancellationToken,
    ) -> (EndpointId, Vec<RemoteStateMessage>) {
        trace!("actor started");
        let mut send_tasks = FuturesUnorderedBounded::new(MAX_DATAGRAM_SEND_TASKS);
        for msg in initial_msgs {
            self.handle_message(msg, &mut send_tasks);
        }
        let idle_timeout = time::sleep(ACTOR_MAX_IDLE_TIMEOUT);
        n0_future::pin!(idle_timeout);

        let check_connections = time::interval(UPGRADE_INTERVAL);
        n0_future::pin!(check_connections);

        loop {
            let scheduled_path_open = match self.state.scheduled_open_path {
                Some(when) => MaybeFuture::Some(time::sleep_until(when)),
                None => MaybeFuture::None,
            };
            n0_future::pin!(scheduled_path_open);
            let recovery_at = self
                .connections
                .values()
                .flat_map(|c| {
                    [
                        c.recovery
                            .as_ref()
                            .map(|r| r.probe_at.unwrap_or(r.expires).min(r.expires)),
                        c.pending_preparation.as_ref().map(|p| p.expires),
                    ]
                    .into_iter()
                    .flatten()
                })
                .min();
            let recovery_timer = match recovery_at {
                Some(when) => MaybeFuture::Some(time::sleep_until(when)),
                None => MaybeFuture::None,
            };
            n0_future::pin!(recovery_timer);
            let ack_timer = match self.state.ack_at {
                Some(when) => MaybeFuture::Some(time::sleep_until(when)),
                None => MaybeFuture::None,
            };
            n0_future::pin!(ack_timer);
            let optimization_timer = match self.state.ack_optimization_at {
                Some(when) => MaybeFuture::Some(time::sleep_until(when)),
                None => MaybeFuture::None,
            };
            n0_future::pin!(optimization_timer);
            let scheduled_hp = match self.state.scheduled_holepunch {
                Some(when) => MaybeFuture::Some(time::sleep_until(when)),
                None => MaybeFuture::None,
            };
            n0_future::pin!(scheduled_hp);
            if !self.is_idle(&inbox) {
                idle_timeout
                    .as_mut()
                    .reset(Instant::now() + ACTOR_MAX_IDLE_TIMEOUT);
            }

            tokio::select! {
                biased;

                _ = shutdown_token.cancelled() => {
                    trace!("actor cancelled");
                    break;
                }
                Some(()) = send_tasks.next(), if !send_tasks.is_empty() => {}
                msg = inbox.recv() => {
                    match msg {
                        Some(msg) => self.handle_message(msg, &mut send_tasks),
                        None => break,
                    }
                }
                Some((id, evt)) = self.state.path_events.next() => {
                    self.handle_path_event(id, evt);
                }
                Some((id, evt)) = self.state.addr_events.next() => {
                    trace!(?id, ?evt, "remote addrs updated, triggering holepunching");
                    self.trigger_holepunching();
                }
                Some((conn_id, closed)) = self.state.connections_close.next(), if !self.state.connections_close.is_empty() => {
                    self.handle_connection_close(conn_id, closed);
                }
                Some(Some((id, source))) = maybe_next(self.state.ack_wakes.as_mut()), if self.state.ack_wakes.as_ref().is_some_and(|wakes| !wakes.is_empty()) => {
                    self.handle_ack_wake(id, source);
                }
                _ = &mut ack_timer => { self.handle_ack_samples(); }
                _ = &mut optimization_timer => { self.handle_ack_optimization(); }
                res = self.state.local_direct_addrs.updated() => {
                    if let Err(n0_watcher::Disconnected) = res {
                        trace!("direct address watcher disconnected, shutting down");
                        break;
                    }
                    self.update_local_direct_address();
                    trace!("local addrs updated, triggering holepunching");
                    self.trigger_holepunching();
                }
                _ = &mut recovery_timer => { self.probe_recovery_paths(); }
                _ = &mut scheduled_path_open => {
                    trace!("triggering scheduled path_open");
                    self.state.scheduled_open_path = None;
                    let mut addrs = std::mem::take(&mut self.state.pending_open_paths);
                    while let Some(addr) = addrs.pop_front() {
                        self.open_path_on_all_conns(&addr);
                    }
                }
                _ = &mut scheduled_hp => {
                    trace!("triggering scheduled holepunching");
                    self.state.scheduled_holepunch = None;
                    self.trigger_holepunching();
                }
                Some(item) = maybe_next(self.state.address_lookup_stream.as_mut()), if self.state.address_lookup_stream.is_some() => {
                    self.state.handle_address_lookup_item(item);
                }
                _ = check_connections.tick() => {
                    self.check_connections();
                }
                _ = &mut idle_timeout => {
                    if self.is_idle(&inbox) {
                        trace!("idle timeout expired and still idle: terminate actor");
                        break;
                    } else {
                        // Seems like we weren't really idle, so we reset
                        idle_timeout.as_mut().reset(Instant::now() + ACTOR_MAX_IDLE_TIMEOUT);
                    }
                }
            }
        }

        inbox.close();
        // There might be a race between checking `inbox.is_empty()` and `inbox.close()`,
        // so we pull out all messages that are left over.
        let mut leftover_msgs = Vec::with_capacity(inbox.len());
        inbox.recv_many(&mut leftover_msgs, inbox.len()).await;

        trace!("actor terminating");
        (self.state.endpoint_id, leftover_msgs)
    }

    /// Returns `true` if the actor is fully idle.
    fn is_idle(&self, inbox: &mpsc::Receiver<RemoteStateMessage>) -> bool {
        self.connections.is_empty()
            && inbox.is_empty()
            && self.state.paths.resolve_requests_is_empty()
    }

    /// Handles an actor message.
    #[instrument(skip(self))]
    fn handle_message(
        &mut self,
        msg: RemoteStateMessage,
        send_tasks: &mut FuturesUnorderedBounded<Boxed<()>>,
    ) {
        match msg {
            RemoteStateMessage::SendDatagram(sender, transmit) => {
                self.state
                    .handle_msg_send_datagram(sender, transmit, send_tasks);
            }
            RemoteStateMessage::AddConnection(handle, tx) => {
                self.handle_msg_add_connection(handle, tx);
            }
            RemoteStateMessage::ResolveRemote(addrs, tx) => {
                self.state.handle_msg_resolve_remote(addrs, tx);
            }
            RemoteStateMessage::ActiveDirectProbe {
                connection,
                relay_path,
                expires,
                reply,
            } => {
                let started = !reply.is_closed()
                    && Instant::now() < expires
                    && self.reprobe_direct_after_activity(connection, relay_path, expires);
                let _ = reply.send(started);
            }
            RemoteStateMessage::PreparePath {
                connection,
                path,
                expires,
                reply,
                pool_relays,
            } => {
                self.begin_path_preparation(connection, path, expires, reply, pool_relays);
            }
            RemoteStateMessage::FailedPath {
                connection,
                path,
                transmitted_before,
                received,
                expires,
                reply,
            } => {
                let allowed = !reply.is_closed() && Instant::now() < expires;
                let _ = reply.send(
                    allowed
                        && self.report_unresponsive_path(
                            connection,
                            path,
                            transmitted_before,
                            received,
                            expires,
                        ),
                );
            }
            RemoteStateMessage::RemoteInfo(tx) => {
                let addrs = self.state.paths.to_remote_addrs();
                let info = RemoteInfo {
                    endpoint_id: self.state.endpoint_id,
                    addrs,
                };
                tx.send(info).ok();
            }
            RemoteStateMessage::NetworkChange { is_major } => {
                self.handle_msg_network_change(is_major);
            }
        }
    }

    /// Handles [`RemoteStateMessage::AddConnection`].
    ///
    /// Error returns are fatal and kill the actor.
    fn handle_msg_add_connection(
        &mut self,
        conn: noq::Connection,
        tx: oneshot::Sender<PathStateReceiver>,
    ) {
        let (path_state_sender, path_state_receiver) = PathStateSender::new();
        self.state.metrics.num_conns_opened.inc();
        // Remove any conflicting stable_ids from the local state.
        let conn_id = ConnId(conn.stable_id());
        self.connections.remove(&conn_id);

        // Hook up paths, NAT addresses and connection closed event streams.
        self.state
            .path_events
            .push(Box::pin(conn.path_events().map(move |evt| (conn_id, evt))));
        self.state.addr_events.push(Box::pin(
            conn.nat_traversal_updates().map(move |evt| (conn_id, evt)),
        ));
        self.state.connections_close.push(OnClosed::new(&conn));

        // Add local addrs to the connection
        let local_addrs = self.state.local_candidates();
        update_qnt_candidates(&conn, &local_addrs);

        // Opt-in, setup-only registry binding. Default selectors have no factory,
        // slot, notification future or sample timer.
        let observers_available = self
            .connections
            .values()
            .filter(|state| {
                state
                    .ack
                    .as_ref()
                    .is_some_and(|registration| registration.signal.is_enabled())
            })
            .count()
            < MAX_ACK_OBSERVERS;
        let mut ack = observers_available
            .then(|| {
                self.state
                    .path_selector
                    .ack_observation_registry()
                    .and_then(|registry| {
                        let stats = conn.path_stats(PathId::ZERO)?;
                        registry.bind(stats.ack_observer_id?, stats.ack_observer_scope?)
                    })
            })
            .flatten();
        if let Some(registration) = ack.as_mut() {
            self.state.queue_ack_wait(conn_id, registration);
        }
        // Store the connection
        let conn_state = self
            .connections
            .entry(conn_id)
            .insert_entry(ConnectionState {
                handle: conn.weak_handle(),
                path_state: path_state_sender,
                paths: Default::default(),
                has_been_direct: false,
                ack,
                ack_seen: Default::default(),
                recovery: None,
                recovery_generation: 0,
                pending_preparation: None,
                managed_paths: SmallVec::new(),
            })
            .into_mut();

        // Store PathId(0), set path_status and select best path, check if holepunching
        // is needed.
        if let Some(path) = conn.path(PathId::ZERO) {
            let path_remote = self
                .state
                .register_and_configure_path(conn_id, conn_state, &path);

            if let Some(path_remote) = path_remote
                && !path_remote.is_relay()
                && conn.side().is_client()
            {
                // We may have raced this with a relay address.  Try and add any
                // relay addresses we have back.
                let relays = self
                    .state
                    .paths
                    .addrs()
                    .filter(|addr| addr.is_relay())
                    .map(|addr| transports::FourTuple::from_remote(addr.clone()))
                    .collect::<Vec<_>>();
                for open_addr in relays {
                    self.state
                        .open_path_on_conn(conn_id, conn_state, &conn, &open_addr);
                }
            }
        }
        self.trigger_holepunching();
        self.select_path();
        tx.send(path_state_receiver).ok();
    }

    fn reprobe_direct_after_activity(
        &mut self,
        handle: crate::endpoint::WeakConnectionHandle,
        relay_path: PathId,
        expires: Instant,
    ) -> bool {
        let now = Instant::now();
        if now >= expires
            || self
                .state
                .last_activity_probe
                .is_some_and(|at| now < at + HOLEPUNCH_ATTEMPTS_INTERVAL)
            || self
                .state
                .last_holepunch
                .as_ref()
                .is_some_and(|at| now < at.when + HOLEPUNCH_ATTEMPTS_INTERVAL)
        {
            return false;
        }
        let Some(candidate) = handle.upgrade() else {
            return false;
        };
        if candidate.remote_id() != self.state.endpoint_id
            || candidate.close_reason().is_some()
            || !candidate
                .paths()
                .iter()
                .any(|p| p.id() == relay_path && p.is_selected())
        {
            return false;
        }
        let Some(state) = self.connections.get(&ConnId(candidate.stable_id())) else {
            return false;
        };
        if state.recovery.is_some() || !state.paths.get(&relay_path).is_some_and(|p| p.is_relay()) {
            return false;
        }
        let Some(conn) = state.handle.upgrade() else {
            return false;
        };
        if !conn.side().is_client()
            || conn.close_reason().is_some()
            || conn
                .get_remote_nat_traversal_addresses()
                .map_or(true, |a| a.is_empty())
            || self.state.local_candidates().is_empty()
        {
            return false;
        }
        // One peer-wide admission, regardless of how many of its connections
        // request activity. Failure must not schedule a later idle retry.
        self.state.last_activity_probe = Some(now);
        self.state.do_holepunching_with_retry(conn, false)
    }

    fn begin_path_preparation(
        &mut self,
        handle: crate::endpoint::WeakConnectionHandle,
        path: PathId,
        expires: Instant,
        reply: oneshot::Sender<bool>,
        pool_relays: Option<Vec<RelayUrl>>,
    ) {
        if reply.is_closed() || Instant::now() >= expires {
            let _ = reply.send(false);
            return;
        }
        let Some(candidate) = handle.upgrade() else {
            let _ = reply.send(false);
            return;
        };
        if candidate.remote_id() != self.state.endpoint_id || candidate.close_reason().is_some() {
            let _ = reply.send(false);
            return;
        }
        let Some(origin) = self.connections.get_mut(&ConnId(candidate.stable_id())) else {
            let _ = reply.send(false);
            return;
        };
        let Some(conn) = origin.handle.upgrade() else {
            let _ = reply.send(false);
            return;
        };
        let Some(bad) = origin.paths.get(&path) else {
            let _ = reply.send(false);
            return;
        };
        if !conn.side().is_client() {
            let _ = reply.send(false);
            return;
        }
        let pool_relays = pool_relays.filter(|urls| urls.len() <= 4);
        let expected_peer = self.state.endpoint_id;
        if origin.paths.iter().any(|(id, addr)| {
            ((bad.is_ip() && addr.is_relay()) || (bad.is_relay() && addr.is_ip()))
                && pool_relays
                    .as_ref()
                    .is_none_or(|allowed| match addr.remote() {
                        transports::Addr::Relay(url, peer) => {
                            peer == expected_peer && allowed.contains(&url)
                        }
                        _ => true,
                    })
                && conn.path(*id).is_some_and(|p| p.status().is_ok())
        }) {
            let _ = reply.send(true);
            return;
        }
        if origin
            .pending_preparation
            .as_ref()
            .is_some_and(|p| !p.reply.is_closed() && Instant::now() < p.expires)
        {
            let _ = reply.send(false);
            return;
        }
        if let Some(old) = origin.pending_preparation.take() {
            let _ = old.reply.send(false);
        }
        let pool_alternative =
            |addr: &transports::Addr| match (bad.remote(), addr, pool_relays.as_ref()) {
                (
                    transports::Addr::Relay(old, peer),
                    transports::Addr::Relay(next, next_peer),
                    Some(allowed),
                ) => {
                    peer == expected_peer
                        && *next_peer == expected_peer
                        && &old != next
                        && allowed.contains(next)
                }
                _ => false,
            };
        let mut candidates: SmallVec<[transports::FourTuple; 4]> = self
            .state
            .paths
            .addrs()
            .filter(|a| {
                ((bad.is_ip() && a.is_relay())
                    || (bad.is_relay() && matches!(a, transports::Addr::Ip(_))))
                    && pool_relays.as_ref().is_none_or(|allowed| match a {
                        transports::Addr::Relay(url, peer) => {
                            *peer == expected_peer && allowed.contains(url)
                        }
                        _ => true,
                    })
            })
            .take(if bad.is_relay() && pool_relays.is_some() {
                1
            } else {
                2
            })
            .cloned()
            .map(transports::FourTuple::from_remote)
            .collect();
        if bad.is_relay() && pool_relays.is_some() {
            candidates.extend(
                self.state
                    .paths
                    .addrs()
                    .filter(|addr| pool_alternative(addr))
                    .take(3)
                    .cloned()
                    .map(transports::FourTuple::from_remote),
            );
        }
        origin.managed_paths.retain(|id| conn.path(*id).is_some());
        let mut probe_ids = SmallVec::<[PathId; 4]>::new();
        for addr in candidates {
            if origin.managed_paths.len() >= 8 {
                break;
            }
            let mapped = self.state.mapped_addrs.to_mapped_tuple(&addr);
            let opening = conn.open_path(mapped, PathStatus::Backup);
            if let Some(id) = opening.path_id() {
                if id != path {
                    if !origin.managed_paths.contains(&id) {
                        origin.managed_paths.push(id);
                    }
                    if let Some(candidate) = conn.path(id) {
                        let _ = candidate.ping();
                    }
                    if !probe_ids.contains(&id) {
                        probe_ids.push(id);
                    }
                }
            }
            // No queued retry on CID/path-capacity exhaustion.
        }
        if probe_ids.is_empty() {
            let _ = reply.send(false);
            return;
        }
        origin.pending_preparation = Some(PendingPathPreparation {
            handle,
            path,
            expires,
            reply,
            probe_ids,
            generation: origin.recovery_generation,
        });
    }

    fn finish_path_preparation(&mut self, pending: PendingPathPreparation) {
        let ready = if !pending.reply.is_closed() && Instant::now() < pending.expires {
            pending
                .handle
                .upgrade()
                .filter(|c| c.remote_id() == self.state.endpoint_id && c.close_reason().is_none())
                .and_then(|c| self.connections.get(&ConnId(c.stable_id())))
                .is_some_and(|state| {
                    state.recovery_generation == pending.generation
                        && state.paths.contains_key(&pending.path)
                        && state.handle.upgrade().is_some_and(|c| {
                            pending.probe_ids.iter().any(|id| {
                                state.paths.contains_key(id)
                                    && c.path(*id).is_some_and(|p| p.status().is_ok())
                            })
                        })
                })
        } else {
            false
        };
        // Preparation never closes a path. The caller must reconsider its
        // actual business progress and authorization before reporting failure.
        let _ = pending.reply.send(ready);
    }

    fn report_unresponsive_path(
        &mut self,
        handle: crate::endpoint::WeakConnectionHandle,
        path_id: PathId,
        transmitted_before: u64,
        received: u64,
        expires: Instant,
    ) -> bool {
        macro_rules! rejected {
            ($reason:literal) => {{
                eprintln!(
                    "{}",
                    concat!(
                        "{\"native_path_guard\":{\"accepted\":false,\"reason\":\"",
                        $reason,
                        "\"}}"
                    )
                );
                return false;
            }};
        }
        let Some(candidate) = handle.upgrade() else {
            rejected!("weak_closed");
        };
        if candidate.remote_id() != self.state.endpoint_id || candidate.close_reason().is_some() {
            rejected!("identity_or_connection_closed");
        }
        // The weak allocation identifies the original connection even after
        // cancellation; a reused numeric stable_id cannot identify a new one.
        let id = candidate.stable_id();
        let Some(origin) = self.connections.get_mut(&ConnId(id)) else {
            rejected!("connection_untracked");
        };
        let Some(conn) = origin.handle.upgrade() else {
            rejected!("connection_handle_closed");
        };
        let Some(bad) = origin.paths.get(&path_id).cloned() else {
            rejected!("path_not_registered");
        };
        let Some(path) = conn.path(path_id) else {
            rejected!("path_closed");
        };
        // Scope to the operation's former carrier, even if peer preference
        // changed while its data was outstanding. This counter is a native
        // guard, not proof of delivery or of one specific application stream.
        if !conn.side().is_client() {
            rejected!("server_side");
        }
        if path.stats().frame_tx.stream <= transmitted_before {
            rejected!("no_new_stream_transmission");
        }
        if path.stats().udp_rx.datagrams != received {
            rejected!("received_datagrams_changed");
        }
        if Instant::now() >= expires {
            rejected!("expired");
        }
        let preferred = self
            .state
            .path_selector
            .select(&PathSelectionContext::original(None, origin, Some(&bad)))
            .selected()
            .cloned();
        let Some(preferred) = preferred else {
            rejected!("no_established_alternative");
        };
        let Some(generation) = origin.recovery_generation.checked_add(1) else {
            rejected!("generation_exhausted");
        };
        // Snapshot every pre-existing duplicate at the proven failure, rather
        // than judging a low-frequency healthy flow in a short sample window.
        let original_progress = origin
            .paths
            .iter()
            .filter(|(id, tuple)| **id != path_id && *tuple == &bad)
            .take(8)
            .filter_map(|(id, _)| conn.path(*id).map(|p| (*id, p.stats().frame_rx.stream)))
            .collect();
        if path.close().is_err() {
            rejected!("close_refused");
        }
        origin.remove_path(&path_id, &conn);
        let now = Instant::now();
        origin.recovery_generation = generation;
        origin.recovery = Some(ConnectionRecovery {
            generation,
            probe_ids: SmallVec::new(),
            original: bad,
            original_progress,
            preferred,
            probe_at: Some(now + Duration::from_secs(1)),
            expires: now + Duration::from_secs(15),
            probes: 0,
            stream_activity: stream_activity(&conn),
        });
        // The shared peer preference is deliberately unchanged. Only the reported
        // connection abandons its path; another connection may still use it.
        self.apply_selected_path();
        true
    }

    fn probe_recovery_paths(&mut self) {
        let now = Instant::now();
        let mut changed = false;
        for state in self.connections.values_mut() {
            if state
                .pending_preparation
                .as_ref()
                .is_some_and(|p| now >= p.expires || p.reply.is_closed())
            {
                if let Some(pending) = state.pending_preparation.take() {
                    let _ = pending.reply.send(false);
                }
            }
            let Some(conn) = state.handle.upgrade() else {
                continue;
            };
            let Some(recovery) = state.recovery.as_mut() else {
                continue;
            };
            if now >= recovery.expires {
                state.recovery = None;
                changed = true;
                continue;
            }
            if !recovery.probe_at.is_some_and(|when| now >= when) {
                continue;
            }
            let activity = stream_activity(&conn);
            // Two bounded probes also cover a still-pending operation with no
            // working backup. Further probing requires actual STREAM activity.
            let should_probe = recovery.probes < 2 || activity > recovery.stream_activity;
            recovery.probes += 1;
            recovery.stream_activity = activity;
            recovery.probe_at = if recovery.probes < 3 {
                Some(now + Duration::from_secs(if recovery.probes == 1 { 2 } else { 4 }))
            } else {
                None
            };
            let original = recovery.original.clone();
            if should_probe {
                // New path validation, not a business request and not a replay.
                // The existing preferred backup remains Available while probing.
                let mapped = self.state.mapped_addrs.to_mapped_tuple(&original);
                state.managed_paths.retain(|id| conn.path(*id).is_some());
                if state.managed_paths.len() >= 8 {
                    continue;
                }
                // An existing path may be open but stuck, or still waiting for
                // an old validation PTO. Only a fresh bounded validation gives
                // this generation a new Established event. Never queue retries
                // or retire the only available path to obtain a CID.
                let opening = conn.open_path(mapped, PathStatus::Backup);
                if let Some(path_id) = opening.path_id() {
                    if !state.managed_paths.contains(&path_id) {
                        state.managed_paths.push(path_id);
                    }
                    if let Some(recovery) = state.recovery.as_mut() {
                        recovery.probe_ids.push(path_id);
                    }
                }
                // CID exhaustion gets no unbounded queued retry in this experiment.
            }
        }
        if changed {
            self.select_path();
        }
    }

    /// Handles [`RemoteStateMessage::NetworkChange`].
    fn handle_msg_network_change(&mut self, is_major: bool) {
        // Ping all the paths so loss-detection starts ASAP.
        for conn in self.connections.values() {
            if let Some(noq_conn) = conn.handle.upgrade() {
                for (path_id, addr) in &conn.paths {
                    if let Some(path) = noq_conn.path(*path_id) {
                        // Ping the current path
                        if let Err(err) = path.ping() {
                            warn!(%err, %path_id, ?addr, "failed to ping path");
                        }
                    }
                }
            }
        }

        if is_major {
            self.trigger_holepunching();
        }
    }

    fn handle_connection_close(&mut self, conn_id: ConnId, closed: Closed) {
        event!(
            target: "iroh::_events::conn::closed",
            Level::DEBUG,
            %conn_id,
            remote_id = %self.state.endpoint_id.fmt_short(),
            reason=?closed.reason,
        );

        if let Some(conn_state) = self.connections.remove(&conn_id) {
            self.state.metrics.num_conns_closed.inc();
            conn_state.path_state.close(closed);
        }
        if let Some(optimizer) = self.state.ack_optimizer.as_mut() {
            optimizer.closed(conn_id.0);
        }
        self.state.ack_optimization_at = None;
        self.state.ack_pending.retain(|(id, _)| *id != conn_id);
        if self.state.ack_pending.is_empty() {
            self.state.ack_at = None;
        }
        if self.connections.is_empty() {
            trace!("last connection closed - clearing selected_path");
            self.state.selected_path = None;
        }
    }

    fn handle_ack_wake(&mut self, id: ConnId, source: std::num::NonZeroU64) {
        let Some(state) = self.connections.get_mut(&id) else {
            return;
        };
        let Some(registration) = state
            .ack
            .as_mut()
            .filter(|registration| registration.id == source)
        else {
            return;
        };
        registration.queued = false;
        if !registration.signal.is_enabled() {
            return;
        }
        if registration.signal.is_pending() {
            let entry = (id, source);
            if !self.state.ack_pending.contains(&entry) {
                if self.state.ack_pending.len() == MAX_ACK_OBSERVERS {
                    registration.signal.stop();
                    return;
                }
                self.state.ack_pending.push(entry);
            }
            self.state
                .ack_at
                .get_or_insert_with(|| Instant::now() + Duration::from_millis(250));
        } else {
            self.state.queue_ack_wait(id, registration);
        }
    }

    fn handle_ack_samples(&mut self) {
        self.state.ack_at = None;
        let mut changed = false;
        let mut pending = std::mem::take(&mut self.state.ack_pending);
        for (id, source) in pending.drain(..) {
            let Some(state) = self.connections.get_mut(&id) else {
                continue;
            };
            let Some(registration) = state
                .ack
                .as_mut()
                .filter(|registration| registration.id == source)
            else {
                continue;
            };
            if !registration.signal.is_enabled() {
                continue;
            }
            // Clear first: a racing ACK must leave its own subsequent wake.
            if registration.signal.take_pending() {
                if let Some(conn) = state
                    .handle
                    .upgrade()
                    .filter(|conn| conn.close_reason().is_none())
                {
                    for (path, tuple) in &mut state.paths {
                        let Some(native) = conn.path(*path).filter(|path| path.status().is_ok())
                        else {
                            continue;
                        };
                        let Some(before) = conn
                            .path_stats(*path)
                            .and_then(|stats| stats.ack_rtt_sample)
                        else {
                            continue;
                        };
                        let Some(current) = native
                            .network_path()
                            .ok()
                            .and_then(|tuple| self.state.mapped_addrs.to_transport_tuple(&tuple))
                        else {
                            continue;
                        };
                        let Some(stats) = conn.path_stats(*path) else {
                            continue;
                        };
                        if stats.ack_observer_id != Some(registration.id)
                            || native.status().is_err()
                        {
                            continue;
                        }
                        if let Some(sample) = stats.ack_rtt_sample {
                            // The native generation cannot return to an old value.
                            // Bracket tuple lookup by snapshots from that same generation.
                            if sample.path_generation != before.path_generation {
                                continue;
                            }
                            if *tuple != current {
                                state.ack_seen.remove(path);
                                continue;
                            }
                            let key = (sample.path_generation, sample.sequence);
                            if state.ack_seen.get(path) != Some(&key) {
                                state.ack_seen.insert(*path, key);
                                changed = true;
                            }
                        }
                    }
                    state
                        .ack_seen
                        .retain(|path, _| state.paths.contains_key(path));
                }
            }
            if !registration.queued {
                self.state.queue_ack_wait(id, registration);
            }
        }
        self.state.ack_pending = pending;
        // A timer or obsolete wake never supplies evidence. Only a new genuine
        // source snapshot can reenter an explicitly opted-in selector.
        if changed {
            let context =
                PathSelectionContext::new(self.state.selected_path.as_ref(), &self.connections);
            self.state.path_selector.observe_ack_samples(&context);
            self.handle_ack_optimization();
        }
    }
    fn handle_ack_optimization(&mut self) {
        self.state.ack_optimization_at = None;
        let Some(optimizer) = self.state.ack_optimizer.as_mut() else {
            return;
        };
        if self.connections.len() != 1
            || self
                .connections
                .values()
                .any(|state| state.recovery.is_some() || state.pending_preparation.is_some())
        {
            optimizer.defer();
            return;
        }
        let now = noq_proto::AckObservationInstant::now();
        let context =
            PathSelectionContext::new(self.state.selected_path.as_ref(), &self.connections);
        let proposal = optimizer.evaluate(&context, now);
        self.state.ack_optimization_at =
            optimizer.next_wake(now).map(|delay| Instant::now() + delay);
        if let Some(proposal) = proposal {
            if self.apply_ack_move(&proposal) {
                self.state.ack_optimizer.as_mut().unwrap().applied(now);
            } else {
                self.state.ack_optimizer.as_mut().unwrap().defer();
            }
            self.state.ack_optimization_at = None;
        }
    }
    fn apply_ack_move(&mut self, proposal: &AckMove) -> bool {
        if !self
            .state
            .ack_optimizer
            .as_ref()
            .is_some_and(|optimizer| optimizer.commits_enabled())
        {
            return false;
        }
        if self.connections.len() != 1 || self.state.selected_path.as_ref() != Some(&proposal.from)
        {
            return false;
        }
        let context =
            PathSelectionContext::new(self.state.selected_path.as_ref(), &self.connections);
        let matching = context
            .paths()
            .filter_map(|path| {
                path.ack_observation()
                    .map(|sample| (path.network_path().clone(), sample.source))
            })
            .collect::<Vec<_>>();
        if !matching.contains(&(proposal.from.clone(), proposal.sources[0]))
            || !matching.contains(&(proposal.to.clone(), proposal.sources[1]))
        {
            return false;
        }
        let Some((id, state)) = self.connections.iter().next() else {
            return false;
        };
        if state.recovery.is_some()
            || state.pending_preparation.is_some()
            || !proposal
                .sources
                .iter()
                .all(|source| source.belongs_to_connection(id.0))
        {
            return false;
        }
        let Some(connection) = state.handle.upgrade() else {
            return false;
        };
        // This holds the original owner alive. Noq rechecks both native
        // generations, latest genuine sequences, roles and its clock under one
        // lock, before either role changes; rejection does not wake its driver.
        if connection.move_path_if_current(proposal.condition).is_err() {
            return false;
        }
        state.path_state.record_selected(&proposal.to);
        self.state.selected_path = Some(proposal.to.clone());
        true
    }

    /// Updates the local [`DirectAddr`]s to all connections.
    ///
    /// Each connection needs to have the local direct addresses to use as QNT address
    /// candidates.
    fn update_local_direct_address(&mut self) {
        let local_addrs = self.state.local_candidates();
        for conn in self.connections.values().filter_map(|s| s.handle.upgrade()) {
            update_qnt_candidates(&conn, &local_addrs);
        }
        // todo: trace
    }

    /// Triggers holepunching to the remote endpoint.
    ///
    /// This will manage the entire process of holepunching with the remote endpoint.
    ///
    /// - Holepunching happens on the Connection with the lowest [`ConnId`] which is a
    ///   client.
    ///   - Both endpoints may initiate holepunching if both have a client connection.
    ///   - Any opened paths are opened on all other connections without holepunching.
    /// - If there are no changes in local or remote candidate addresses since the
    ///   last attempt **and** there was a recent attempt, a trigger_holepunching call
    ///   will be scheduled instead.
    fn trigger_holepunching(&mut self) {
        if self.connections.is_empty() {
            trace!("not holepunching: no connections");
            return;
        }

        let Some(conn) = self
            .connections
            .iter()
            .filter_map(|(id, state)| state.handle.upgrade().map(|conn| (*id, conn)))
            .filter(|(_, conn)| conn.side().is_client())
            .min_by_key(|(id, _)| *id)
            .map(|(_, conn)| conn)
        else {
            trace!("not holepunching: no client connection");
            return;
        };
        let remote_candidates = match conn.get_remote_nat_traversal_addresses() {
            Ok(addrs) => BTreeSet::from_iter(addrs),
            Err(err) => {
                warn!("failed to get nat candidate addresses: {err:#}");
                return;
            }
        };
        let local_candidates = self.state.local_candidates();
        let new_candidates = self
            .state
            .last_holepunch
            .as_ref()
            .map(|last_hp| {
                // Addrs are allowed to disappear, but if there are new ones we need to
                // holepunch again.
                trace!(
                    ?last_hp,
                    ?local_candidates,
                    ?remote_candidates,
                    "candidates to holepunch?"
                );
                !remote_candidates.is_subset(&last_hp.remote_candidates)
                    || !local_candidates.is_subset(&last_hp.local_candidates)
            })
            .unwrap_or(true);
        if !new_candidates && let Some(ref last_hp) = self.state.last_holepunch {
            let next_hp = last_hp.when + HOLEPUNCH_ATTEMPTS_INTERVAL;
            let now = Instant::now();
            if next_hp > now {
                trace!(scheduled_in = ?(next_hp - now), "not holepunching: no new addresses");
                self.state.scheduled_holepunch = Some(next_hp);
                return;
            }
        }

        self.state.do_holepunching(conn);
    }

    #[instrument(skip(self))]
    fn handle_path_event(&mut self, conn_id: ConnId, event: Result<NoqPathEvent, noq::Lagged>) {
        let Ok(event) = event else {
            warn!("missed a PathEvent, RemoteStateActor lagging");
            if let Some(state) = self.connections.get_mut(&conn_id) {
                state.ack_seen.clear();
                // Lost topology events invalidate this observer only. Do not
                // guess topology or replace/close an authenticated connection.
                state.ack.take();
            }
            if let Some(optimizer) = self.state.ack_optimizer.as_mut() {
                optimizer.closed(conn_id.0);
            }
            self.state.ack_optimization_at = None;
            self.state.ack_pending.retain(|(id, _)| *id != conn_id);
            if self.state.ack_pending.is_empty() {
                self.state.ack_at = None;
            }
            // TODO: Is it possible to recover using the sync APIs to figure out what the
            //    state of the connection and it's paths are?
            return;
        };
        let Some(conn_state) = self.connections.get_mut(&conn_id) else {
            trace!("event for removed connection");
            return;
        };
        let Some(conn) = conn_state.handle.upgrade() else {
            trace!("event for closed connection");
            return;
        };
        trace!("path event");
        match event {
            NoqPathEvent::Established { id: path_id, .. } => {
                let Some(path) = conn.path(path_id) else {
                    trace!("path open event for unknown path");
                    return;
                };

                let established = self
                    .state
                    .register_and_configure_path(conn_id, conn_state, &path);
                let current_probe = established.as_ref().is_some_and(|tuple| {
                    conn_state.recovery.as_ref().is_some_and(|r| {
                        &r.original == tuple
                            && r.generation == conn_state.recovery_generation
                            && r.probe_ids.contains(&path_id)
                            && path.status().is_ok()
                    })
                });
                // status() only reports the local scheduling role, not current
                // health. A just-validated current-generation recovery path must
                // not lose to an open duplicate that made no business progress.
                let duplicate = established.as_ref().and_then(|tuple| {
                    conn_state.paths.iter().find_map(|(other_id, other_tuple)| {
                        (*other_id != path_id
                            && other_tuple == tuple
                            && (current_probe
                                || conn_state.managed_paths.contains(&path_id)
                                || conn_state.managed_paths.contains(other_id))
                            && conn.path(*other_id).is_some_and(|p| p.status().is_ok()))
                        .then_some(*other_id)
                    })
                });
                if conn.side().is_client()
                    && let Some(existing) = duplicate
                {
                    let old_progress = conn_state.recovery.as_ref().is_some_and(|r| {
                        let before = r
                            .original_progress
                            .iter()
                            .find(|(id, _)| *id == existing)
                            .map_or(0, |(_, count)| *count);
                        conn.path(existing)
                            .is_some_and(|p| p.stats().frame_rx.stream > before)
                    });
                    let keep_new = current_probe && !old_progress;
                    let (retiring, surviving) = if keep_new {
                        (existing, path_id)
                    } else {
                        (path_id, existing)
                    };
                    if conn.path(retiring).is_some_and(|p| p.close().is_ok()) {
                        conn_state.remove_path(&retiring, &conn);
                        if keep_new
                            && !conn_state.managed_paths.contains(&surviving)
                            && conn_state.managed_paths.len() < 8
                        {
                            conn_state.managed_paths.push(surviving);
                        }
                        if let Some(pending) = conn_state.pending_preparation.as_mut() {
                            for id in &mut pending.probe_ids {
                                if *id == retiring {
                                    *id = surviving;
                                }
                            }
                        }
                        // Both choices have fresh proof of the original tuple.
                        // Keeping a working older path must also release the
                        // recovery override, rather than waiting its full TTL.
                        if current_probe {
                            conn_state.recovery = None;
                        }
                        let pending = if conn_state
                            .pending_preparation
                            .as_ref()
                            .is_some_and(|p| p.probe_ids.contains(&surviving))
                        {
                            conn_state.pending_preparation.take()
                        } else {
                            None
                        };
                        if let Some(preferred) = self.state.current_recovery_preference(conn_state)
                            && let Some(recovery) = conn_state.recovery.as_mut()
                        {
                            recovery.preferred = preferred;
                        }
                        if let Some(pending) = pending {
                            self.finish_path_preparation(pending);
                        }
                        self.select_path();
                        return;
                    }
                }
                if current_probe {
                    conn_state.recovery = None;
                }
                let pending = if conn_state
                    .pending_preparation
                    .as_ref()
                    .is_some_and(|p| p.probe_ids.contains(&path_id))
                {
                    conn_state.pending_preparation.take()
                } else {
                    None
                };
                if let Some(preferred) = self.state.current_recovery_preference(conn_state)
                    && let Some(recovery) = conn_state.recovery.as_mut()
                {
                    recovery.preferred = preferred;
                }
                if let Some(pending) = pending {
                    self.finish_path_preparation(pending);
                }
                self.select_path();
            }
            NoqPathEvent::Abandoned { id, reason, .. } => {
                // Remove abandoned path from the conn state.
                let Some(network_path) = conn_state.remove_path(&id, &conn) else {
                    debug!(%id, "path not in path_id_map");
                    return;
                };

                // We track all known remote addresses for the peer in `State::paths`. The
                // paths are tracked by remote address only (we ignore the local
                // IP). Therefore, we mark a remote addr as abandoned in the remote-global
                // state only once no connections have any path to that remote addr.
                if !conn_state
                    .paths
                    .values()
                    .any(|tuple| tuple.remote() == network_path.remote())
                {
                    self.state.paths.abandoned_path(&network_path.remote());
                }

                event!(
                    target: "iroh::_events::path::abandoned",
                    Level::DEBUG,
                    remote = %self.state.endpoint_id.fmt_short(),
                    %conn_id,
                    path_id = %id,
                    %network_path,
                    ?reason
                );

                // If the remote closed our selected path, select a new one.
                self.select_path();
            }
            NoqPathEvent::Discarded { id, path_stats, .. } => {
                trace!(%id, ?path_stats, "path discarded");
            }
            NoqPathEvent::RemoteStatus { .. } | NoqPathEvent::ObservedAddr { .. } => {
                // Nothing to do for these events.
            }
            _ => {
                // We expect to keep noq and iroh in sync in all test setups, but in production it's totally possible
                // that iroh itself is linked against a newer version of noq with additional events we don't yet
                // know how to handle.
                #[cfg(test)]
                panic!("Unhandled path event: {event:?}");
            }
        }
    }

    /// Selects the preferred path by invoking the configured [`PathSelector`].
    ///
    /// The selected path is added to any connections which do not yet have it.  Any unused
    /// direct paths are closed for all connections.
    #[instrument(skip_all)]
    fn select_path(&mut self) {
        let current_path = self.state.selected_path.as_ref();
        let selected_addr = {
            let ctx = PathSelectionContext::new(current_path, &self.connections);
            let hold =
                self.state.ack_optimizer.as_ref().is_some_and(|optimizer| {
                    optimizer.bootstrapped() && optimizer.commits_enabled()
                }) && self.connections.len() == 1
                    && self.connections.values().all(|state| {
                        state.recovery.is_none() && state.pending_preparation.is_none()
                    })
                    && current_path.is_some_and(|current| {
                        self.connections.values().any(|state| {
                            state.handle.upgrade().is_some_and(|conn| {
                                state.paths.iter().any(|(id, road)| {
                                    road == current
                                        && conn.path(*id).is_some_and(|path| path.status().is_ok())
                                })
                            })
                        })
                    });
            if hold {
                None
            } else {
                self.state.path_selector.select(&ctx).selected().cloned()
            }
        };

        if let Some(addr) = selected_addr
            && self.state.selected_path.as_ref() != Some(&addr)
        {
            let prev_remote = self.state.selected_path.replace(addr.clone());
            event!(
                target: "iroh::_events::path::selected",
                Level::DEBUG,
                remote = %self.state.endpoint_id.fmt_short(),
                network_path = %addr,
                prev_network_path = %prev_remote.map(|p| format!("{p}")).unwrap_or("None".to_string()),
            );
        } else {
            trace!(?current_path, "keeping current path");
        }

        self.apply_selected_path();
        if let Some(optimizer) = self.state.ack_optimizer.as_mut() {
            optimizer.mark_bootstrapped(&PathSelectionContext::new(
                self.state.selected_path.as_ref(),
                &self.connections,
            ));
        }
    }

    /// Propagates a change of [`State::selected_path`] to noq.
    ///
    /// Iterates over all connections and applies the selected path as follows:
    /// - Prunes redundant IP paths; active original work can retain one native-ready
    ///   opposite-family backup in addition to its selected IP path
    /// - Sets all non-selected paths to [`PathStatus::Backup`]
    /// - Opens the selected path if it does not exist on the connection
    /// - Sets the selected path to [`PathStatus::Available`]
    fn apply_selected_path(&mut self) {
        let Some(selected) = self.state.selected_path.clone() else {
            // We can't open the selected path on all paths if we don't have one yet.  And
            // we can't close all "unselected" paths either, because we don't know which one
            // is selected.
            return;
        };

        for (conn_id, conn_state) in self.connections.iter() {
            let Some(conn) = conn_state.handle.upgrade() else {
                continue;
            };

            let selected = conn_state
                .recovery
                .as_ref()
                .map(|r| &r.preferred)
                .unwrap_or(&selected);
            // Open path if it doesn't exist yet.
            self.state
                .open_path_on_conn(*conn_id, conn_state, &conn, &selected);

            let pending_send = conn.pending_send_streams() != 0;
            // One already validated backup at most, and only for actual original
            // send halves (including before write / between acknowledged keys).
            // No new path, timer, probe or cross-connection preference is created.
            let retained_backup = if pending_send && conn.side().is_client() {
                conn_state
                    .paths
                    .iter()
                    .filter(|(_, road)| backup_family(road, selected))
                    .filter_map(|(id, _)| {
                        conn.ready_path_stats(*id)
                            .map(|(generation, stats)| (*id, generation, stats.rtt))
                    })
                    .min_by_key(|(id, _, rtt)| (*rtt, *id))
                    .map(|(id, generation, _)| (id, generation))
            } else {
                None
            };
            for (path_id, path_fourtuple) in conn_state.paths.iter() {
                let Some((generation, ready)) = conn.path_readiness(*path_id) else {
                    continue;
                };
                let Some(path) = conn.path(*path_id) else {
                    continue;
                };

                // Closes redundant IP paths. Active original work may retain one
                // current ready opposite-family backup in addition to selected IP.
                //
                // Relay and custom paths are kept open. Only the client closes paths,
                // to avoid the client and server independently closing different paths
                // and racing to abandon the last one.
                if prune_direct_path(
                    conn.side().is_client(),
                    path_fourtuple,
                    selected,
                    conn_state.paths.values().filter(|a| a.is_ip()).count(),
                    pending_send,
                    ready && retained_backup == Some((*path_id, generation)),
                ) {
                    trace!(?path_fourtuple, %conn_id, %path_id, "closing direct path");
                    match path.close_if_generation(generation) {
                        Err(noq_proto::ClosePathError::MultipathNotNegotiated) => {
                            error!("multipath not negotiated");
                        }
                        Err(noq_proto::ClosePathError::LastOpenPath) => {
                            error!("could not close last open path");
                        }
                        Err(noq_proto::ClosePathError::ClosedPath) => {
                            // We already closed this.
                        }
                        Ok(_) => {}
                    }
                    continue;
                }

                // Set path status: The selected path becomes Available, all other paths
                // become Backup.
                self.state.set_path_status(
                    *conn_id,
                    &path,
                    path_fourtuple,
                    Some(selected),
                    Some(generation),
                );
            }

            // Record the new selected path in the path watcher.
            conn_state.path_state.record_selected(&selected);
        }
    }

    fn open_path_on_all_conns(&mut self, open_addr: &transports::FourTuple) {
        for (conn_id, conn_state) in self.connections.iter() {
            let Some(conn) = conn_state.handle.upgrade() else {
                continue;
            };
            self.state
                .open_path_on_conn(*conn_id, conn_state, &conn, open_addr);
        }
    }

    /// Handles regularly checking if any paths need hole punching currently
    ///
    /// Currently we need to have 1 IP path, with a good enough latency.
    fn check_connections(&mut self) {
        let mut is_goodenough = true;
        for conn_state in self.connections.values() {
            let mut is_conn_goodenough = false;
            if let Some(conn) = conn_state.handle.upgrade() {
                let min_ip_rtt = conn_state
                    .paths
                    .iter()
                    .filter_map(|(path_id, addr)| {
                        if addr.is_ip() {
                            conn.path_stats(*path_id).map(|stats| stats.rtt)
                        } else {
                            None
                        }
                    })
                    .min();

                if let Some(min_ip_rtt) = min_ip_rtt {
                    let is_latency_goodenough = min_ip_rtt <= GOOD_ENOUGH_LATENCY;
                    is_conn_goodenough = is_latency_goodenough;
                } else {
                    // No IP transport found
                    is_conn_goodenough = false;
                }
            }
            is_goodenough &= is_conn_goodenough;
        }

        if !is_goodenough {
            debug!("connections are not good enough, triggering holepunching");
            self.trigger_holepunching();
        }
    }
}

impl State {
    fn queue_ack_wait(&mut self, id: ConnId, registration: &mut AckRegistration) {
        let Some(wakes) = self.ack_wakes.as_mut() else {
            registration.signal.stop();
            return;
        };
        let wait = registration.wait();
        let future: Pin<
            Box<dyn std::future::Future<Output = (ConnId, std::num::NonZeroU64)> + Send>,
        > = Box::pin(async move { (id, wait.await) });
        if wakes.try_push(future).is_err() {
            registration.queued = false;
            registration.signal.stop();
        }
    }

    /// Handles [`RemoteStateMessage::SendDatagram`].
    fn handle_msg_send_datagram(
        &mut self,
        sender: Box<TransportsSender>,
        transmit: OwnedTransmit,
        send_tasks: &mut FuturesUnorderedBounded<Boxed<()>>,
    ) {
        // Sending datagrams might fail, e.g. because we don't have the right transports set
        // up to handle sending this owned transmit to.
        // After all, we try every single path that we know (relay URL, IP address), even
        // though we might not have a relay transport or ip-capable transport set up.
        // So these errors must not be fatal for this actor (or even this operation).

        let targets = if let Some(addr) = self.selected_path.as_ref() {
            trace!(?addr, "sending datagram to selected path");

            // TODO(Frando): We might want to include a local IP here in the future, if we confidently
            // know that it is the correct one.
            // See https://github.com/n0-computer/iroh/issues/4280.
            smallvec![transports::FourTuple::from_remote(addr.remote())]
        } else {
            trace!(
                paths = ?self.paths.addrs().collect::<Vec<_>>(),
                "sending datagram to all known paths",
            );
            if self.paths.is_empty() {
                warn!("Cannot send datagrams: No paths to remote endpoint known");
            }

            let mut targets = SmallVec::new();
            for addr in self.paths.addrs() {
                // We never want to send to our local addresses.
                // The local address set is updated in the main loop so we can use `peek` here.
                if let transports::Addr::Ip(sockaddr) = addr
                    && self
                        .local_direct_addrs
                        .peek()
                        .iter()
                        .any(|a| a.addr == *sockaddr)
                {
                    trace!(%sockaddr, "not sending datagram to our own address");

                // TODO(Frando): We might want to include a local IP here in the future, if we confidently
                // know that it is the correct one.
                // See https://github.com/n0-computer/iroh/issues/4280.
                } else {
                    targets.push(transports::FourTuple::from_remote(addr.clone()));
                }
            }
            // This message is received *before* a connection is added.  So we do
            // not yet have a connection to holepunch.  Instead we trigger
            // holepunching when AddConnection is received.
            targets
        };

        if targets.is_empty() {
            return;
        }
        let send = Box::pin(
            async move {
                if time::timeout(
                    DATAGRAM_SEND_TIMEOUT,
                    send_datagram_to_targets(sender, transmit, targets),
                )
                .await
                .is_err()
                {
                    debug!("Datagram send timed out");
                }
            }
            .instrument(Span::current()),
        );
        if send_tasks.try_push(send).is_err() {
            debug!("dropping datagram: send task limit reached");
        }
    }

    /// Handles [`RemoteStateMessage::ResolveRemote`].
    fn handle_msg_resolve_remote(
        &mut self,
        addrs: BTreeSet<TransportAddr>,
        tx: oneshot::Sender<Result<(), AddressLookupFailed>>,
    ) {
        let addrs = to_transports_addr(self.endpoint_id, addrs);
        self.paths.insert_multiple(addrs, Source::App);
        self.paths.resolve_remote(tx);
        // Start Address Lookup if we have no selected path.
        self.trigger_address_lookup();
    }

    /// Triggers Address Lookup for the remote endpoint, if needed.
    ///
    /// Does not start Address Lookup if we have a selected path or if Address Lookup is
    /// currently running.
    fn trigger_address_lookup(&mut self) {
        if self.selected_path.is_some() || self.address_lookup_stream.is_some() {
            return;
        }
        let stream = self.address_lookup.resolve(self.endpoint_id);
        let stream = stream.filter_map(|item| match item {
            // We don't care about errors from individual services, we just continue.
            // Individual errors are buffered into the final error by `AddressLookupServices::resolve`,
            // and if the lookup fails we return them upstream with the final `AddressLookupFailed` error.
            Ok(Err(_err)) => None,
            Ok(Ok(item)) => Some(Ok(item)),
            Err(err) => Some(Err(err)),
        });
        self.address_lookup_stream = Some(Box::pin(stream));
    }

    /// Handles an address lookup result.
    ///
    /// All address lookup results end up being sent here. It takes care of updating the
    /// [`RemotePathState`] with the results.
    fn handle_address_lookup_item(
        &mut self,
        item: Option<Result<AddressLookupItem, AddressLookupFailed>>,
    ) {
        match item {
            None => {
                self.paths.address_lookup_finished(Ok(()));
                self.address_lookup_stream = None;
            }
            Some(Err(err)) => {
                if let AddressLookupFailed::NoServiceConfigured { .. } = err {
                    trace!("Address Lookup not configured");
                } else {
                    debug!("Address Lookup failed: {err:#}");
                }
                self.paths.address_lookup_finished(Err(err));
                self.address_lookup_stream = None;
            }
            Some(Ok(item)) => {
                if item.endpoint_id() != self.endpoint_id {
                    warn!(
                        ?item,
                        "Address Lookup emitted item for wrong remote endpoint"
                    );
                } else {
                    let source = Source::AddressLookup {
                        name: item.provenance().to_string(),
                    };
                    let addrs =
                        to_transports_addr(self.endpoint_id, item.into_endpoint_addr().addrs);
                    self.paths.insert_multiple(addrs, source);
                }
            }
        }
    }

    /// Unconditionally perform holepunching.
    #[instrument(skip_all)]
    fn do_holepunching(&mut self, conn: noq::Connection) {
        let _ = self.do_holepunching_with_retry(conn, true);
    }

    fn do_holepunching_with_retry(&mut self, conn: noq::Connection, retry: bool) -> bool {
        self.metrics.holepunch_attempts.inc();
        let local_candidates = self.local_candidates();
        match conn.initiate_nat_traversal_round() {
            Ok(remote_candidates) => {
                let remote_candidates = remote_candidates
                    .iter()
                    .map(|addr| SocketAddr::new(addr.ip().to_canonical(), addr.port()))
                    .collect();
                event!(
                    target: "iroh::_events::qnt::init",
                    Level::DEBUG,
                    remote = %self.endpoint_id.fmt_short(),
                    ?local_candidates,
                    ?remote_candidates,
                );
                self.last_holepunch = Some(HolepunchAttempt {
                    when: Instant::now(),
                    local_candidates,
                    remote_candidates,
                });
                true
            }
            Err(err) => {
                debug!("failed to initiate NAT traversal: {err:#}");
                use noq_proto::n0_nat_traversal::Error;
                match err {
                    Error::Closed
                    | Error::TooManyAddresses
                    | Error::WrongConnectionSide
                    | Error::ExtensionNotNegotiated => {
                        // Fatal, no need to retry for now
                    }
                    Error::Multipath(_) | Error::NotEnoughAddresses if retry => {
                        // Retry in a bit
                        let now = Instant::now();
                        let next_hp = now + Duration::from_millis(100);
                        trace!(scheduled_in = ?(next_hp - now), "holepunching retry");
                        self.scheduled_holepunch = Some(next_hp);
                    }
                    Error::Multipath(_) | Error::NotEnoughAddresses => {}
                }
                false
            }
        }
    }

    /// Register a path with our state and configure path-specific settings.
    ///
    /// This inserts the path in the [`ConnectionState`] and [`Self::paths`].
    ///
    /// It configures the path with the correct path status (see [`Self::set_path_status`]),
    /// and applies path-type-specific settings:
    /// Relay paths get a longer idle timeout to accommodate transparent reconnection
    /// by the relay actor (see [`RELAY_PATH_MAX_IDLE_TIMEOUT`]).
    fn register_and_configure_path(
        &mut self,
        conn_id: ConnId,
        conn_state: &mut ConnectionState,
        path: &noq::Path,
    ) -> Option<transports::FourTuple> {
        let network_path = self
            .mapped_addrs
            .to_transport_tuple(&path.network_path().ok()?)?;
        event!(
            target: "iroh::_events::path::open",
            Level::DEBUG,
            remote = %self.endpoint_id.fmt_short(),
            %conn_id,
            path_id=%path.id(),
            %network_path,
        );
        conn_state.add_open_path(network_path.clone(), path.id(), &self.metrics);
        if network_path.is_relay()
            && let Err(e) = path.set_max_idle_timeout(Some(RELAY_PATH_MAX_IDLE_TIMEOUT))
        {
            debug!(?e, "failed to set relay path idle timeout");
        }

        let selected = conn_state
            .recovery
            .as_ref()
            .map(|r| &r.preferred)
            .or(self.selected_path.as_ref())
            .cloned();
        self.set_path_status(conn_id, path, &network_path, selected.as_ref(), None);
        self.paths
            .insert_open_path(network_path.remote(), Source::Connection);
        Some(network_path)
    }

    // A fresh native Established event may supply a better original-connection
    // primary after fallback. Reuse the existing selector and exact recovery
    // generation/expiry; never renew that recovery or mutate peer-global choice.
    fn current_recovery_preference(
        &self,
        connection: &ConnectionState,
    ) -> Option<transports::FourTuple> {
        let recovery = connection.recovery.as_ref().filter(|r| {
            r.generation == connection.recovery_generation && Instant::now() < r.expires
        })?;
        self.path_selector
            .select(&PathSelectionContext::original(
                None,
                connection,
                Some(&recovery.original),
            ))
            .selected()
            .cloned()
    }

    fn set_path_status(
        &mut self,
        conn_id: ConnId,
        path: &noq::Path,
        network_path: &transports::FourTuple,
        selected: Option<&transports::FourTuple>,
        generation: Option<u64>,
    ) {
        let status = if selected == Some(network_path) {
            PathStatus::Available
        } else {
            PathStatus::Backup
        };
        let changed = match generation {
            Some(generation) => path.set_status_if_generation(generation, status),
            None => path.set_status(status).map(Some),
        };
        match changed {
            Err(error) => warn!(?error, ?network_path, ?status, "set_status failed"),
            Ok(Some(prev_status)) if prev_status != status => {
                event!(
                    target: "iroh::_events::path::set_status",
                    Level::DEBUG,
                    remote = %self.endpoint_id.fmt_short(),
                    %conn_id,
                    path_id=%path.id(),
                    %network_path,
                    ?status,
                    ?prev_status,
                );
            }
            Ok(_) => {}
        }
    }

    fn open_path_on_conn(
        &mut self,
        conn_id: ConnId,
        conn_state: &ConnectionState,
        conn: &noq::Connection,
        open_4tuple: &transports::FourTuple,
    ) {
        // Only the client opens paths; the server receives them via
        // QUIC frames and reacts to PathOpened events.
        if conn.side().is_server() {
            return;
        }
        // Already open on this connection; nothing to do.
        if conn_state.paths.values().any(|a| a == open_4tuple) {
            return;
        }

        let mapped_4tuple = self.mapped_addrs.to_mapped_tuple(open_4tuple);
        let selected = conn_state
            .recovery
            .as_ref()
            .map(|r| &r.preferred)
            .or(self.selected_path.as_ref());
        let path_status = if selected == Some(open_4tuple) {
            PathStatus::Available
        } else {
            PathStatus::Backup
        };

        let fut = conn.open_path_ensure(mapped_4tuple, path_status);
        match fut.path_id() {
            Some(path_id) => {
                trace!(%conn_id, %path_id, ?path_status, "opening new path");
            }
            None => {
                let ret = now_or_never(fut);
                match ret {
                    Some(Err(PathError::RemoteCidsExhausted))
                    | Some(Err(PathError::MaxPathIdReached)) => {
                        self.scheduled_open_path =
                            Some(Instant::now() + Duration::from_millis(333));
                        // The number of distinct candidate 4-tuples for a remote is
                        // small (single digits), so `contains` is a short linear scan
                        // and bounds the queue to that set.
                        if !self.pending_open_paths.contains(open_4tuple) {
                            self.pending_open_paths.push_back(open_4tuple.clone());
                        }
                        trace!(?open_4tuple, ?ret, "scheduling open_path");
                    }
                    _ => warn!(?ret, "Opening path failed"),
                }
            }
        }
    }

    /// Returns the current set of local direct addresses.
    fn local_candidates(&mut self) -> BTreeSet<SocketAddr> {
        self.local_direct_addrs
            .get()
            .iter()
            .map(|d| d.addr)
            .collect()
    }
}

/// Updates QNT's candidate addresses to be the current set of direct addresses.
///
/// `direct_addrs` must be a set of addresses extracted from the endpoint's current
/// [`DirectAddr`]s.
fn update_qnt_candidates(conn: &noq::Connection, direct_addrs: &BTreeSet<SocketAddr>) {
    let noq_candidates = match conn.get_local_nat_traversal_addresses() {
        Ok(addrs) => BTreeSet::from_iter(addrs),
        Err(err) => {
            warn!("failed to get local nat candidates: {err:#}");
            return;
        }
    };
    for addr in direct_addrs.difference(&noq_candidates) {
        if let Err(err) = conn.add_nat_traversal_address(*addr) {
            warn!("failed adding local addr: {err:#}",);
        }
    }
    for addr in noq_candidates.difference(direct_addrs) {
        if let Err(err) = conn.remove_nat_traversal_address(*addr) {
            warn!("failed removing local addr: {err:#}");
        }
    }
    trace!(?direct_addrs, "updated local QNT addresses");
}

fn send_datagram<'a>(
    sender: &'a mut TransportsSender,
    addr: transports::FourTuple,
    owned_transmit: OwnedTransmit,
) -> impl Future<Output = n0_error::Result<()>> + 'a {
    std::future::poll_fn(move |cx| {
        let transmit = transports::Transmit {
            ecn: owned_transmit.ecn,
            contents: owned_transmit.contents.as_ref(),
            segment_size: owned_transmit.segment_size,
        };

        Pin::new(&mut *sender)
            .poll_send(cx, &addr, &transmit)
            .map(|res| res.with_context(|_| format!("failed to send datagram to {:?}", addr)))
    })
}

async fn send_datagram_to_targets(
    sender: Box<TransportsSender>,
    transmit: OwnedTransmit,
    targets: SmallVec<[transports::FourTuple; 8]>,
) {
    let mut sends = targets
        .into_iter()
        .map(|target| {
            let mut sender = sender.clone();
            let transmit = transmit.clone();
            async move {
                if let Err(err) = send_datagram(&mut sender, target.clone(), transmit).await {
                    debug!(?target, "failed to send datagram: {err:#}");
                }
            }
        })
        .collect::<FuturesUnordered<_>>();
    while sends.next().await.is_some() {}
}

/// Messages to send to the [`RemoteStateActor`].
#[derive(derive_more::Debug)]
pub(crate) enum RemoteStateMessage {
    /// Sends a datagram to all known paths.
    ///
    /// Used to send QUIC Initial packets.  If there is no working direct path this will
    /// trigger holepunching.
    ///
    /// This is not acceptable to use on the normal send path, as it is an async send
    /// operation with a bunch more copying.  So it should only be used for sending QUIC
    /// Initial packets.
    #[debug("SendDatagram(..)")]
    SendDatagram(Box<TransportsSender>, OwnedTransmit),
    /// Adds an active connection to this remote endpoint.
    ///
    /// The actor will downgrade the connection to a [`noq::WeakConnectionHandle`] as soon
    /// as it processes the message. It will keep hold of the weak handle until it closes,
    /// but only update to a strong [`noq::Connection`] for brief moments.
    ///
    /// The actor will actively manage paths on the connection and start holepunching as needed.
    #[debug("AddConnection({})", _0.stable_id())]
    AddConnection(noq::Connection, oneshot::Sender<PathStateReceiver>),
    /// Asks if there is any possible path that could be used.
    ///
    /// This adds the provided transport addresses to the list of potential paths for this
    /// remote and starts Address Lookup if needed.
    ///
    /// Sends back `Ok` immediately if the provided address list is non-empy or we have are
    /// other known paths.  Otherwise sends back `Ok` once Address Lookup produces a result,
    /// or the Address Lookup error if Address Lookup fails or produces no results,
    #[debug("ResolveRemote(..)")]
    ResolveRemote(
        BTreeSet<TransportAddr>,
        oneshot::Sender<Result<(), AddressLookupFailed>>,
    ),
    /// Returns information about the remote.
    ///
    /// This currently only includes a list of all known transport addresses for the remote.
    RemoteInfo(oneshot::Sender<RemoteInfo>),
    ActiveDirectProbe {
        connection: crate::endpoint::WeakConnectionHandle,
        relay_path: PathId,
        expires: Instant,
        reply: oneshot::Sender<bool>,
    },
    PreparePath {
        connection: crate::endpoint::WeakConnectionHandle,
        path: PathId,
        expires: Instant,
        reply: oneshot::Sender<bool>,
        pool_relays: Option<Vec<RelayUrl>>,
    },
    FailedPath {
        connection: crate::endpoint::WeakConnectionHandle,
        path: PathId,
        transmitted_before: u64,
        received: u64,
        expires: Instant,
        reply: oneshot::Sender<bool>,
    },
    /// The network status has changed in some way
    NetworkChange { is_major: bool },
}

/// Information about a holepunch attempt.
///
/// Addresses are always stored in canonical form.
#[derive(Debug)]
struct HolepunchAttempt {
    when: Instant,
    /// The set of local addresses which could take part in holepunching.
    ///
    /// This does not mean every address here participated in the holepunching.  E.g. we
    /// could have tried only a sub-set of the addresses because a previous attempt already
    /// covered part of the range.
    ///
    /// We do not store this as a [`DirectAddr`] because this is checked for equality and we
    /// do not want to compare the sources of these addresses.
    local_candidates: BTreeSet<SocketAddr>,
    /// The set of remote addresses which could take part in holepunching.
    ///
    /// Like [`Self::local_candidates`] we may not have used them.
    remote_candidates: BTreeSet<SocketAddr>,
}

/// Newtype to track Connections.
///
/// The wrapped value is the [`noq::Connection::stable_id`] value, and is thus only valid
/// for active connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, derive_more::Display)]
#[display("{_0}")]
struct ConnId(usize);

/// A connection managed by the [`RemoteStateActor`].
///
/// - A handle to the connection.
/// - The paths we know about.
/// - Some stuff to make observers happy.
#[derive(Debug)]
struct ConnectionState {
    /// Weak handle to the connection.
    handle: WeakConnectionHandle,
    /// Writer-side handle for the connection's path observation state.
    ///
    /// The matching [`PathStateReceiver`] is held by the [`Connection`].
    ///
    /// [`Connection`]: crate::endpoint::Connection
    path_state: PathStateSender,
    /// The open paths that exist on this connection.
    ///
    /// This might be lagging from the connection state inside noq itself as this can only
    /// be updated once we received the event from noq.
    ///
    /// IP paths *should* have the local IP address filled in by the time we receive the
    /// event. The noq established event is only emitted once at least one datagram is
    /// received from the peer on the path.
    paths: FxHashMap<PathId, transports::FourTuple>,
    /// Whether this connection has ever had a direct path.
    ///
    /// Used for recording metrics.
    has_been_direct: bool,
    ack: Option<AckRegistration>,
    ack_seen: FxHashMap<PathId, (u64, u64)>,
    recovery: Option<ConnectionRecovery>,
    recovery_generation: u64,
    pending_preparation: Option<PendingPathPreparation>,
    // Preparation and recovery-created paths. Bounded independently of native quotas.
    managed_paths: SmallVec<[PathId; 8]>,
}

#[derive(Debug)]
struct PendingPathPreparation {
    handle: crate::endpoint::WeakConnectionHandle,
    path: PathId,
    expires: Instant,
    reply: oneshot::Sender<bool>,
    probe_ids: SmallVec<[PathId; 4]>,
    generation: u64,
}

#[derive(Debug)]
struct ConnectionRecovery {
    generation: u64,
    probe_ids: SmallVec<[PathId; 3]>,
    original: transports::FourTuple,
    original_progress: SmallVec<[(PathId, u64); 8]>,
    preferred: transports::FourTuple,
    probe_at: Option<Instant>,
    expires: Instant,
    probes: u8,
    stream_activity: u64,
}

fn stream_activity(conn: &noq::Connection) -> u64 {
    let stats = conn.stats();
    stats.frame_tx.stream.saturating_add(stats.frame_rx.stream)
}

impl ConnectionState {
    /// Tracks an open path for the connection.
    fn add_open_path(
        &mut self,
        network_path: transports::FourTuple,
        path_id: PathId,
        metrics: &Arc<SocketMetrics>,
    ) {
        match network_path {
            transports::FourTuple::Ip { .. } => metrics.paths_direct.inc(),
            transports::FourTuple::Relay { .. } => metrics.paths_relay.inc(),
            transports::FourTuple::Custom { .. } => metrics.paths_custom.inc(),
        };
        if !self.has_been_direct && network_path.is_ip() {
            self.has_been_direct = true;
            metrics.num_conns_direct.inc();
        }

        self.paths.insert(path_id, network_path.clone());
        if let Some(conn) = self.handle.upgrade()
            && let Some(path) = conn.path(path_id)
        {
            let handle = path.weak_handle();
            self.path_state.record_opened(handle, network_path);
        }
    }

    /// Removes a path from this connection.
    fn remove_path(
        &mut self,
        path_id: &PathId,
        conn: &noq::Connection,
    ) -> Option<transports::FourTuple> {
        self.managed_paths.retain(|owned| owned != path_id);
        let addr = self.paths.remove(path_id)?;
        self.path_state.record_abandoned(*path_id, conn);
        Some(addr)
    }
}

/// State of the endpoint relevant for path selection.
///
/// Constructed by the endpoint and passed to [`PathSelector::select`].  Borrows from
/// the endpoint's internal data.
#[derive(Debug)]
#[cfg_attr(not(feature = "unstable-custom-transports"), allow(unreachable_pub))]
pub struct PathSelectionContext<'a> {
    current: Option<&'a transports::FourTuple>,
    source: PathsSource<'a>,
}

/// Either a reference to live connection state, or a synthesized list of paths
/// (for unit-testing selectors).
#[derive(Debug)]
enum PathsSource<'a> {
    Live(&'a FxHashMap<ConnId, ConnectionState>),
    Original {
        state: &'a ConnectionState,
        excluded: Option<&'a transports::FourTuple>,
    },
    #[cfg(test)]
    Test(Vec<PathSelectionData<'a>>),
}

#[cfg_attr(not(feature = "unstable-custom-transports"), allow(unreachable_pub))]
impl<'a> PathSelectionContext<'a> {
    fn new(
        current: Option<&'a transports::FourTuple>,
        connections: &'a FxHashMap<ConnId, ConnectionState>,
    ) -> Self {
        Self {
            current,
            source: PathsSource::Live(connections),
        }
    }

    fn original(
        current: Option<&'a transports::FourTuple>,
        state: &'a ConnectionState,
        excluded: Option<&'a transports::FourTuple>,
    ) -> Self {
        Self {
            current,
            source: PathsSource::Original { state, excluded },
        }
    }

    /// Constructs a context with synthetic path data for testing.
    #[cfg(test)]
    pub(crate) fn for_test(
        current: Option<&'a transports::FourTuple>,
        paths: Vec<PathSelectionData<'a>>,
    ) -> Self {
        Self {
            current,
            source: PathsSource::Test(paths),
        }
    }

    /// The path currently considered the preferred path to the remote endpoint, if any.
    pub fn current(&self) -> Option<&transports::FourTuple> {
        self.current
    }

    /// Iterator over candidate paths.
    ///
    /// The same address may appear more than once when it is a path on multiple
    /// connections to the remote.  Selectors that care should aggregate as appropriate.
    pub fn paths(&self) -> Box<dyn Iterator<Item = PathSelectionData<'a>> + '_> {
        match &self.source {
            PathsSource::Live(connections) => Box::new(
                connections
                    .values()
                    .filter_map(|state| state.handle.upgrade().map(|conn| (state, conn)))
                    .flat_map(|(state, conn)| {
                        state.paths.iter().map(move |(path_id, addr)| {
                            PathSelectionData::live(
                                addr,
                                *path_id,
                                conn.clone(),
                                state
                                    .ack
                                    .as_ref()
                                    .filter(|registration| registration.signal.is_enabled())
                                    .and_then(|_| {
                                        state
                                            .ack_seen
                                            .get(path_id)
                                            .map(|(generation, _)| *generation)
                                    }),
                            )
                        })
                    }),
            ),
            PathsSource::Original { state, excluded } => {
                Box::new(state.handle.upgrade().into_iter().flat_map(move |conn| {
                    state
                        .paths
                        .iter()
                        .filter(move |(_, road)| *excluded != Some(*road))
                        .map(move |(id, road)| {
                            PathSelectionData::live(
                                road,
                                *id,
                                conn.clone(),
                                state
                                    .ack
                                    .as_ref()
                                    .filter(|r| r.signal.is_enabled())
                                    .and_then(|_| state.ack_seen.get(id).map(|entry| entry.0)),
                            )
                        })
                }))
            }
            #[cfg(test)]
            PathsSource::Test(paths) => Box::new(paths.iter().cloned()),
        }
    }
}

/// Data the selector sees about one candidate path.
//
// In production this borrows from a live connection and looks up stats from noq on
// demand.  In `#[cfg(test)]` builds it can also wrap synthesized stats so selectors
// can be unit-tested without standing up real connections.
#[cfg_attr(not(feature = "unstable-custom-transports"), allow(unreachable_pub))]
#[derive(derive_more::Debug, Clone)]
pub struct PathSelectionData<'a> {
    network_path: &'a transports::FourTuple,
    #[debug(skip)]
    source: StatsSource,
}

#[derive(Clone)]
enum StatsSource {
    Live {
        path_id: PathId,
        conn: noq::Connection,
        observed_generation: Option<u64>,
    },
    /// Boxed so `PathStats` (100+ bytes, 14 fields) doesn't inflate the enum's
    /// size in production where only the `Live` variant is ever constructed.
    #[cfg(test)]
    Test(Option<Box<PathStats>>),
}

#[cfg_attr(not(feature = "unstable-custom-transports"), allow(unreachable_pub))]
impl<'a> PathSelectionData<'a> {
    fn live(
        network_path: &'a transports::FourTuple,
        path_id: PathId,
        conn: noq::Connection,
        observed_generation: Option<u64>,
    ) -> Self {
        Self {
            network_path,
            source: StatsSource::Live {
                path_id,
                conn,
                observed_generation,
            },
        }
    }

    /// Constructs a [`PathSelectionData`] with synthetic stats for testing.
    ///
    /// `PathStats` is `#[non_exhaustive]` so callers build it via
    /// `let mut s = PathStats::default(); s.rtt = ...;`.
    #[cfg(test)]
    pub(crate) fn for_test(
        network_path: &'a transports::FourTuple,
        stats: Option<PathStats>,
    ) -> Self {
        Self {
            network_path,
            source: StatsSource::Test(stats.map(Box::new)),
        }
    }

    /// The network path of the candidate path.
    pub fn network_path(&self) -> &transports::FourTuple {
        self.network_path
    }

    /// Genuine identity-bound source, available only for explicitly observed
    /// connections. Cumulative counters and initial RTT never populate it.
    pub fn ack_observation(&self) -> Option<PathAckObservation> {
        match &self.source {
            StatsSource::Live {
                path_id,
                conn,
                observed_generation,
            } => {
                if conn.close_reason().is_some() || conn.path(*path_id)?.status().is_err() {
                    return None;
                }
                let stats = conn.path_stats(*path_id)?;
                let sample = stats.ack_rtt_sample?;
                if Some(sample.path_generation) != *observed_generation {
                    return None;
                }
                Some(PathAckObservation::new(
                    stats.ack_observer_scope?,
                    stats.ack_observer_id?,
                    conn.stable_id(),
                    *path_id,
                    sample,
                ))
            }
            #[cfg(test)]
            StatsSource::Test(_) => None,
        }
    }
    /// Returns path statistics if available.
    pub fn stats(&self) -> Option<PathStats> {
        match &self.source {
            StatsSource::Live { path_id, conn, .. } => {
                conn.ready_path_stats(*path_id).map(|(_, stats)| stats)
            }
            #[cfg(test)]
            StatsSource::Test(stats) => stats.as_deref().copied(),
        }
    }
}

/// Trait to configure path selection.
///
/// Most users do not need to provide their own selector.
#[cfg_attr(not(feature = "unstable-custom-transports"), allow(unreachable_pub))]
pub trait PathSelector: Send + Sync + std::fmt::Debug + 'static {
    /// Explicit opt-in to local, bounded ACK-source notifications. The default
    /// supplies no observer and preserves the existing native scheduling.
    fn ack_observation_registry(&self) -> Option<Arc<AckObservationRegistry>> {
        None
    }
    /// Observe genuine ACK-source changes on the actor's bounded opt-in wake.
    /// This callback cannot select, open or close a path. Default is no work.
    fn observe_ack_samples(&self, _ctx: &PathSelectionContext<'_>) {}
    /// Explicit experimental single-connection speed optimization. Disabled by default.
    fn ack_speed_optimization(&self) -> bool {
        false
    }

    /// Pick the selected path to carry application data among the currently
    /// open network paths to the remote endpoint.
    ///
    /// Build the result by starting from [`PathSelection::none`] and calling
    /// [`PathSelection::set`] for the path the selector wants active.
    ///
    /// Returning an empty [`PathSelection`] keeps the current selection unchanged.
    fn select(&self, ctx: &PathSelectionContext<'_>) -> PathSelection;
}

/// The set of paths a [`PathSelector`] has chosen.
///
/// Today this holds at most one path.  Build via [`PathSelection::none`] +
/// [`PathSelection::set`].
#[derive(Debug, Clone)]
#[cfg_attr(not(feature = "unstable-custom-transports"), allow(unreachable_pub))]
pub struct PathSelection {
    selection: Option<transports::FourTuple>,
}

#[cfg_attr(not(feature = "unstable-custom-transports"), allow(unreachable_pub))]
impl PathSelection {
    /// An empty selection.
    pub fn none() -> Self {
        Self { selection: None }
    }

    /// Sets the path as the selected path.
    ///
    /// This discards any previously selected path and sets this one as a single selected
    /// path.
    pub fn set(&mut self, path: &PathSelectionData<'_>) {
        if self.selection.is_some() {
            tracing::warn!(
                path = %path.network_path(),
                "PathSelection already contains a path; ignoring additional path"
            );
            return;
        }
        self.selection = Some(path.network_path.clone());
    }

    /// The selected path: the one data should be sent on. This is not public so
    /// we can later allow for selecting multiple paths without changing the
    /// public API of `PathSelection`.
    ///
    /// Returns `None` when nothing has been selected.
    pub(crate) fn selected(&self) -> Option<&transports::FourTuple> {
        self.selection.as_ref()
    }
}

/// Future that resolves to the `conn_id` once a connection is closed.
///
/// This uses [`noq::Connection::on_closed`], which does not keep the connection alive
/// while awaiting the future.
struct OnClosed {
    conn_id: ConnId,
    inner: noq::OnClosed,
}

impl OnClosed {
    fn new(conn: &noq::Connection) -> Self {
        Self {
            conn_id: ConnId(conn.stable_id()),
            inner: conn.on_closed(),
        }
    }
}

impl Future for OnClosed {
    type Output = (ConnId, Closed);

    fn poll(mut self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> Poll<Self::Output> {
        let closed = std::task::ready!(Pin::new(&mut self.inner).poll(cx));
        Poll::Ready((self.conn_id, closed))
    }
}

/// Converts an iterator of [`TransportAddr'] into an iterator of [`transports::Addr`].
fn to_transports_addr(
    endpoint_id: EndpointId,
    addrs: impl IntoIterator<Item = TransportAddr>,
) -> impl Iterator<Item = transports::Addr> {
    addrs.into_iter().filter_map(move |addr| match addr {
        TransportAddr::Relay(relay_url) => Some(transports::Addr::from((relay_url, endpoint_id))),
        TransportAddr::Ip(sockaddr) => Some(transports::Addr::from(sockaddr)),
        TransportAddr::Custom(custom_addr) => Some(transports::Addr::from(custom_addr)),
        _ => {
            warn!(?addr, "Unsupported TransportAddr");
            None
        }
    })
}

/// Returns the next item if `maybe_stream` is `Some`, or `None` otherwise.
async fn maybe_next<S: Stream + Unpin>(maybe_stream: Option<&mut S>) -> Option<Option<S::Item>> {
    match maybe_stream {
        None => None,
        Some(s) => Some(s.next().await),
    }
}

// Only this connection's current, native-ready opposite-family backup can be
// retained. Opening an empty half does not prove traffic, but it must not lose
// its already admitted route before the next key. Native idle limits still run.
fn backup_family(candidate: &transports::FourTuple, selected: &transports::FourTuple) -> bool {
    match (candidate, selected) {
        (
            transports::FourTuple::Ip {
                remote: candidate, ..
            },
            transports::FourTuple::Ip {
                remote: selected, ..
            },
        ) => candidate.is_ipv4() != selected.is_ipv4(),
        (transports::FourTuple::Ip { .. }, _) => true,
        _ => false,
    }
}

fn prune_direct_path(
    client: bool,
    candidate: &transports::FourTuple,
    selected: &transports::FourTuple,
    ip_paths: usize,
    pending_send: bool,
    retain_ready_backup: bool,
) -> bool {
    client
        && candidate.is_ip()
        && candidate != selected
        && ip_paths > 1
        && !(pending_send && retain_ready_backup)
}

#[cfg(all(test, not(wasm_browser)))]
mod tests {
    use super::*;

    fn direct(address: &str) -> transports::FourTuple {
        transports::FourTuple::from_remote(transports::Addr::Ip(address.parse().unwrap()))
    }

    #[test]
    fn original_empty_send_half_keeps_its_ready_opposite_family_backup() {
        let old = direct("127.0.0.1:40001");
        let ready = direct("[::1]:40002");
        assert!(ready.is_ip() && old.is_ip());
        assert!(
            !prune_direct_path(true, &ready, &old, 2, true, true),
            "newly established opposite-family path was pruned before original work could use it"
        );
        // An idle connection and an unretained candidate keep the original policy.
        assert!(prune_direct_path(true, &ready, &old, 2, false, true));
        assert!(!prune_direct_path(false, &ready, &old, 2, true, true));
        assert!(!prune_direct_path(true, &ready, &old, 1, true, false));
        assert!(prune_direct_path(true, &ready, &old, 2, true, false));
    }

    #[test]
    fn standby_family_retention_does_not_expand_same_family_idle_or_custom_candidates() {
        let v4 = direct("127.0.0.1:41001");
        let other_v4 = direct("127.0.0.2:41002");
        let v6 = direct("[::1]:41003");
        let relay = transports::FourTuple::Relay {
            url: "https://relay.example.invalid".parse().unwrap(),
            endpoint_id: iroh_base::SecretKey::from_bytes(&[3; 32]).public(),
        };
        assert!(!backup_family(&v4, &v4));
        assert!(!backup_family(&other_v4, &v4));
        assert!(backup_family(&v6, &v4));
        assert!(backup_family(&v4, &v6));
        assert!(!backup_family(&relay, &v4));
        assert!(backup_family(&v4, &relay));
        // Even many candidate paths receive only one retained marker; every
        // unmarked candidate and all idle client candidates retain pruning.
        for retained in [false, true] {
            assert!(prune_direct_path(true, &v6, &v4, 8, false, retained));
            assert_eq!(
                prune_direct_path(true, &v6, &v4, 8, true, retained),
                !retained
            );
        }
    }

    #[test]
    fn original_relay_selection_keeps_one_ready_ip_backup() {
        let relay = transports::FourTuple::Relay {
            url: "https://relay.example.invalid".parse().unwrap(),
            endpoint_id: iroh_base::SecretKey::from_bytes(&[2; 32]).public(),
        };
        let ready = direct("[::1]:40003");
        assert!(
            !prune_direct_path(true, &ready, &relay, 2, true, true),
            "static IP map count pruned the last retained native-ready IP backup"
        );
        assert!(prune_direct_path(true, &ready, &relay, 2, true, false));
        assert!(!prune_direct_path(true, &relay, &ready, 2, true, false));
        assert!(!prune_direct_path(true, &ready, &ready, 2, true, false));
    }

    #[tokio::test]
    async fn blocked_relay_does_not_delay_direct_initial() {
        let receiver = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let (mut sender, _relay_receiver) = TransportsSender::with_bounded_relay(
            1,
            [transports::IpConfig::V4 {
                ip_net: "127.0.0.1/8".parse().unwrap(),
                port: 0,
                is_required: true,
                is_default: true,
            }]
            .into_iter(),
        );
        let relay = transports::FourTuple::Relay {
            url: "https://relay.example.invalid".parse().unwrap(),
            endpoint_id: iroh_base::SecretKey::from_bytes(&[1; 32]).public(),
        };
        let transmit = OwnedTransmit {
            ecn: None,
            contents: bytes::Bytes::from_static(b"initial"),
            segment_size: None,
        };
        send_datagram(&mut sender, relay.clone(), transmit.clone())
            .await
            .unwrap();
        let sends = send_datagram_to_targets(
            Box::new(sender),
            transmit,
            smallvec![
                relay,
                transports::FourTuple::from_remote(transports::Addr::Ip(
                    receiver.local_addr().unwrap(),
                )),
            ],
        );
        let mut buf = [0; 64];
        // The Relay queue stays full while the later Direct target receives its Initial.
        tokio::select! {
            _ = sends => panic!("blocked Relay send unexpectedly completed"),
            received = time::timeout(Duration::from_secs(1), receiver.recv(&mut buf)) => {
                let len = received.expect("Direct send blocked behind Relay").unwrap();
                assert_eq!(&buf[..len], b"initial");
            }
        }
    }
}
