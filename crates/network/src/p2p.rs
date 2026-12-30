//! Explicit infrastructure policy over authenticated iroh. No public discovery or fallback.
#[cfg(feature = "carrier")]
pub mod carrier;
mod network_events;
mod policy;
mod pool_monitor;
mod pool_trace;
mod recovery;
mod request_ack;
pub use request_ack::RequestAck;
mod recovery_ack;
mod recovery_spans;
#[cfg(all(test, unix))]
mod recovery_tests;
mod reprobe;
pub use recovery::{
    CandidateSetupFailure, DeliveryState, Exchange, RecoveryObserver, RecoverySnapshot,
    RouteEvidence, candidate_setup_failure, is_transport_failure,
};
mod store;
#[cfg(windows)]
mod windows_io;
use iroh::{
    Endpoint, EndpointAddr, RelayMode, SecretKey,
    address_lookup::memory::MemoryLookup,
    endpoint::{QuicTransportConfig, presets},
};
pub use iroh::{
    EndpointId as DeviceId,
    endpoint::{Connection, Incoming, RecvStream, SendStream},
};
pub use policy::{Address, NetworkConfig};
use std::{
    net::SocketAddr,
    ops::Deref,
    sync::{Arc, Weak},
    time::Duration,
};
pub use store::{Identity, PrivateStore, RecordLock};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};

use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

pub const SHARING_ALPN: &[u8] = b"khor/sharing/1";
pub const TERMINAL_ALPN: &[u8] = b"khor/terminal/1";
pub const ALPN: &[u8] = b"khor/status/1";
pub const STATUS_PROGRESS_ALPN: &[u8] = b"khor/status-progress/1";
pub const ROUTING_ALPN: &[u8] = b"khor/routing/1";
#[cfg(feature = "peer-relay")]
pub const PEER_RELAY_ALPN: &[u8] = b"khor/peer-relay/1";
pub const WITHIN: Duration = Duration::from_secs(5);
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub fn error<T>(message: &str) -> Result<T> {
    Err(std::io::Error::other(message).into())
}

#[derive(Clone, Copy)]
pub struct VerifiedPeer(DeviceId);
impl VerifiedPeer {
    /// Only a fully completed iroh TLS connection can produce this principal.
    pub fn of(connection: &Connection) -> Self {
        Self(connection.remote_id())
    }
    pub fn id(self) -> DeviceId {
        self.0
    }
}

/// Local diagnostics only. Never included in a remote status response.
#[derive(Clone, Debug, serde::Serialize)]
pub struct TransportInfo {
    /// Local end-to-end terminal reply timing, including application processing.
    /// Absent unless a caller has validated an authorized business reply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub business_reply: Option<BusinessReplyInfo>,
    pub isolated: bool,
    pub local_addresses: Vec<SocketAddr>,
    pub mode: &'static str,
    pub paths: Vec<PathInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address_discovery: Option<AddressDiscoveryInfo>,
    #[serde(skip_serializing_if = "zero_recoveries")]
    pub recoveries: u32,
    #[serde(skip_serializing_if = "zero_probes")]
    pub probe_attempts: u64,
}

/// Process-local monotonic observations, not pure network RTT, fresh ACK proof,
/// or attribution to the selected path. No authority or identifiers are exported.
#[derive(Clone, Debug, serde::Serialize)]
pub struct BusinessReplyInfo {
    pub connection_type: &'static str,
    pub operation: &'static str,
    /// Local to this TerminalClient; replacement connections increment it.
    pub connection_generation: u64,
    /// Counts actual successful measured replies, never diagnostics reads.
    pub completed_sample: u64,
    pub request_started_us: u64,
    pub completed_us: u64,
    pub observed_at_us: u64,
}

/// Explicit local observations. Mapping values and infrastructure credentials are omitted.
#[derive(Clone, Debug, serde::Serialize)]
pub struct AddressDiscoveryInfo {
    pub qad_enabled: bool,
    pub configured_qad_port: Option<u16>,
    pub primary_endpoint_report_ready: bool,
    pub primary_endpoint_matches_connection: bool,
    pub qad_ipv4_round_trip: bool,
    pub qad_ipv6_round_trip: bool,
    pub mapped_ipv4_observed: bool,
    pub mapped_ipv6_observed: bool,
    // These belong to this business QUIC connection, not its separate QAD connection.
    pub connection_reach_out_tx: u64,
    pub connection_path_challenge_tx: u64,
    pub connection_path_response_rx: u64,
    pub active_direct_reprobe_requests: u64,
    pub active_direct_reprobe_rounds_started: u64,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct PathInfo {
    pub id: String,
    pub kind: &'static str,
    pub selected: bool,
    pub on_configured_relay: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub configured_relay_index: Option<usize>,
    pub tx_bytes: u64,
    pub rx_bytes: u64,
    pub tx_datagrams: u64,
    pub rx_datagrams: u64,
    pub stream_frames_tx: u64,
    pub stream_frames_rx: u64,
    pub rtt_ms: f64,
}
fn zero_probes(value: &u64) -> bool {
    *value == 0
}
fn zero_recoveries(value: &u32) -> bool {
    *value == 0
}
fn paths(connection: &Connection, config: &NetworkConfig) -> Vec<PathInfo> {
    connection.paths().iter().map(|path| {
        let stats = path.stats();
        PathInfo {
            id: format!("{:?}", path.id()),
            kind: transport_kind(path.remote_addr()),
            selected: path.is_selected(),
            on_configured_relay: matches!(path.remote_addr(), iroh::TransportAddr::Relay(url) if config.allows_relay(url)),
            configured_relay_index: match path.remote_addr() {
                iroh::TransportAddr::Relay(url) => config.relay_index(url),
                _ => None,
            },
            tx_bytes: stats.udp_tx.bytes,
            rx_bytes: stats.udp_rx.bytes,
            tx_datagrams: stats.udp_tx.datagrams,
            rx_datagrams: stats.udp_rx.datagrams,
            stream_frames_tx: stats.frame_tx.stream,
            stream_frames_rx: stats.frame_rx.stream,
            rtt_ms: stats.rtt.as_secs_f64() * 1000.0,
        }
    }).collect()
}
fn transport_kind(address: &iroh::TransportAddr) -> &'static str {
    match address {
        iroh::TransportAddr::Relay(_) => "relay",
        iroh::TransportAddr::Ip(_) => "ip",
        #[cfg(feature = "carrier")]
        iroh::TransportAddr::Custom(address) if carrier::is_address(address) => {
            carrier::kind(address).unwrap_or("other")
        }
        _ => "other",
    }
}

pub struct OpenedConnection {
    delivery_progress: std::sync::atomic::AtomicU64,
    connection: Connection,
    // Keep this generation alive while a caller still uses its connection.
    _owner: Option<Arc<Outbound>>,
    transport: TransportInfo,
    config: NetworkConfig,
    recovery: Option<recovery::Recovery>,
}
impl Deref for OpenedConnection {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.connection
    }
}
impl OpenedConnection {
    pub fn automatic_recovery(&self) -> bool {
        self.recovery.is_some()
    }
    pub fn check_policy(&self) -> Result<()> {
        self.config.check_connection(&self.connection)
    }
    pub fn transport(&self) -> TransportInfo {
        self.transport.clone()
    }
    pub fn diagnostics(&self) -> TransportInfo {
        let mut result = self.transport.clone();
        result.paths = paths(&self.connection, &self.config);
        result.probe_attempts = self
            .recovery
            .as_ref()
            .map_or(0, |recovery| recovery.attempts.load(Ordering::Relaxed));
        if self.config.observes_discovery() {
            use iroh::Watcher;
            let report = self
                .recovery
                .as_ref()
                .and_then(|r| r.endpoint.net_report().get());
            let stats = self.connection.stats();
            result.address_discovery = Some(AddressDiscoveryInfo {
                qad_enabled: self.config.qad_port().is_some(),
                configured_qad_port: self.config.qad_port(),
                primary_endpoint_report_ready: report.is_some(),
                primary_endpoint_matches_connection: self._owner.is_none(),
                qad_ipv4_round_trip: report.as_ref().is_some_and(|r| r.udp_v4),
                qad_ipv6_round_trip: report.as_ref().is_some_and(|r| r.udp_v6),
                mapped_ipv4_observed: report.as_ref().is_some_and(|r| r.global_v4.is_some()),
                mapped_ipv6_observed: report.as_ref().is_some_and(|r| r.global_v6.is_some()),
                connection_reach_out_tx: stats.frame_tx.reach_out,
                connection_path_challenge_tx: stats.frame_tx.path_challenge,
                connection_path_response_rx: stats.frame_rx.path_response,
                active_direct_reprobe_requests: self
                    .recovery
                    .as_ref()
                    .map_or(0, |r| r.active_requests.load(Ordering::Relaxed)),
                active_direct_reprobe_rounds_started: self
                    .recovery
                    .as_ref()
                    .map_or(0, |r| r.active_started.load(Ordering::Relaxed)),
            });
        }
        result
    }
}

#[derive(Default)]
struct DeviceState {
    /// Last authenticated route hint. It is an enum so relay-only recovery
    /// cannot accidentally fall through an IP-only path.
    address: Option<Address>,
    /// Monotonic local generation. Every endpoint change or explicit
    /// invalidation advances it before a replacement dial is allowed.
    route_generation: u64,
    /// A stale marker consumed only after a fresh carrier authenticates.
    changed: bool,
    isolated: Option<Arc<Outbound>>,
    reprobe: reprobe::Activity,
}
type DeviceGate = Arc<Mutex<DeviceState>>;
struct Outbound {
    _network_events: Option<network_events::Registration<Endpoint>>,
    endpoint: Endpoint,
    permit: std::sync::Mutex<Option<OwnedSemaphorePermit>>,
}
impl Drop for Outbound {
    fn drop(&mut self) {
        // Closing endpoints retain their slot until bounded shutdown completes.
        let endpoint = self.endpoint.clone();
        let permit = self.permit.get_mut().ok().and_then(Option::take);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _permit = permit;
                let _ = tokio::time::timeout(WITHIN, endpoint.close()).await;
            });
        }
    }
}
impl Outbound {
    /// Release isolation capacity as soon as this generation is retired.
    /// Endpoint shutdown is bounded separately and the owner is no longer
    /// reachable from device state after retirement.
    fn release_slot(&self) {
        if let Some(events) = &self._network_events {
            events.stop();
        }
        if let Ok(mut permit) = self.permit.lock() {
            permit.take();
        }
    }
}

pub struct DirectEndpoint {
    _network_events: Option<network_events::Registration<Endpoint>>,
    config: NetworkConfig,
    bind: Address,
    endpoint: Endpoint,
    hints: MemoryLookup,
    devices: std::sync::Mutex<BTreeMap<DeviceId, DeviceGate>>,
    closed: Arc<AtomicBool>,
    probes: Arc<Semaphore>,
    isolation_slots: Arc<Semaphore>,
    isolated: std::sync::Mutex<Vec<Weak<Outbound>>>,
}
/// A narrow handle to the same configured endpoint, for Host's authorized
/// second leg. It adds no socket, discovery service or independent policy.
#[cfg(feature = "peer-relay")]
#[derive(Clone)]
pub struct PeerRelayDialer {
    endpoint: Endpoint,
    config: NetworkConfig,
}
#[cfg(feature = "peer-relay")]
impl PeerRelayDialer {
    pub async fn connect(&self, peer: DeviceId, address: Address) -> Result<Connection> {
        if self.config.native_automatic() {
            self.config.check_address(address)?;
        }
        let hint = match address {
            Address::NativeAuto => {
                self.config.check_address(address)?;
                self.config.with_relay_hints(EndpointAddr::new(peer))?
            }
            Address::Relay => self.config.with_relay_hints(EndpointAddr::new(peer))?,
            Address::Ip(ip) => {
                self.config.check_address(address)?;
                let hint = EndpointAddr::new(peer).with_ip_addr(ip);
                if self.config.relay_url().is_some() {
                    self.config.with_relay_hints(hint)?
                } else {
                    hint
                }
            }
        };
        let connection =
            tokio::time::timeout(WITHIN, self.endpoint.connect(hint, PEER_RELAY_ALPN)).await??;
        if connection.remote_id() != peer || self.endpoint.is_closed() {
            connection.close(1u32.into(), b"forwarding identity changed");
            return error("forwarding identity changed");
        }
        self.config.check_connection(&connection)?;
        Ok(connection)
    }
}
impl DirectEndpoint {
    #[cfg(feature = "peer-relay")]
    pub fn peer_relay_dialer(&self) -> PeerRelayDialer {
        PeerRelayDialer {
            endpoint: self.endpoint.clone(),
            config: self.config.clone(),
        }
    }
    #[cfg(feature = "peer-relay")]
    pub fn enable_peer_relay(self, terminal: bool) -> Self {
        let mut protocols = vec![PEER_RELAY_ALPN.to_vec()];
        if terminal {
            protocols.extend([
                STATUS_PROGRESS_ALPN.to_vec(),
                ALPN.to_vec(),
                TERMINAL_ALPN.to_vec(),
            ]);
        }
        self.endpoint.set_alpns(protocols);
        self
    }
    #[cfg(feature = "peer-relay")]
    pub async fn connect_peer_relay_address(
        &self,
        peer: DeviceId,
        address: Address,
    ) -> Result<OpenedConnection> {
        // A relay hint in auto mode uses only its explicitly configured Relay.
        // Native-auto uses its own explicit hint; old binding and relay_only stay strict.
        if matches!(address, Address::Relay)
            && self.config.relay_url().is_some()
            && !self.config.native_automatic()
        {
            self.dial_relay(peer, PEER_RELAY_ALPN, address).await
        } else {
            self.connect_for(peer, address, PEER_RELAY_ALPN).await
        }
    }
    /// Forget the isolated transport generation for a peer after its active
    /// carrier has failed. The next dial must build a fresh endpoint instead
    /// of reusing a stale route whose outer connection has already closed.
    #[cfg(feature = "peer-relay")]
    pub async fn reset_peer_relay_route(&self, peer: DeviceId) -> Result<()> {
        let device = self.device(peer)?;
        let owner = {
            let mut state = device.lock().await;
            state.route_generation = state.route_generation.wrapping_add(1);
            state.changed = true;
            state.isolated.take()
        };
        // Retiring an Outbound must free the slot before the replacement dial.
        // Endpoint shutdown runs independently and cannot consume the next
        // generation's isolation capacity or its business deadline.
        if let Some(owner) = owner {
            owner.release_slot();
            let endpoint = owner.endpoint.clone();
            tokio::spawn(async move {
                let _ = tokio::time::timeout(WITHIN, endpoint.close()).await;
            });
        }
        Ok(())
    }
    pub async fn bind(identity: &Identity, bind: SocketAddr) -> Result<Self> {
        Self::bind_with(identity, Address::Ip(bind), NetworkConfig::default()).await
    }
    pub async fn bind_with(
        identity: &Identity,
        bind: Address,
        config: NetworkConfig,
    ) -> Result<Self> {
        Self::bind_until(identity, bind, config, tokio::time::Instant::now() + WITHIN).await
    }
    pub async fn bind_until(
        identity: &Identity,
        bind: Address,
        config: NetworkConfig,
        deadline: tokio::time::Instant,
    ) -> Result<Self> {
        let hints = MemoryLookup::default();
        let events = network_events::subscribe(config.platform_network_changes());
        let endpoint =
            build_with_until(identity.key(), bind, hints.clone(), true, &config, deadline).await?;
        Ok(Self {
            _network_events: network_events::attach(&endpoint, events),
            config,
            bind,
            endpoint,
            hints,
            devices: Default::default(),
            closed: Arc::new(AtomicBool::new(false)),
            probes: Arc::new(Semaphore::new(2)),
            isolation_slots: Arc::new(Semaphore::new(4)),
            isolated: Default::default(),
        })
    }
    pub async fn bind_terminal(identity: &Identity, bind: SocketAddr) -> Result<Self> {
        Self::bind_terminal_with(identity, Address::Ip(bind), NetworkConfig::default()).await
    }
    pub async fn bind_terminal_with(
        identity: &Identity,
        bind: Address,
        config: NetworkConfig,
    ) -> Result<Self> {
        let endpoint = Self::bind_with(identity, bind, config).await?;
        Ok(endpoint.enable_terminal())
    }
    pub async fn bind_sharing(identity: &Identity, bind: SocketAddr) -> Result<Self> {
        Self::bind_sharing_with(identity, Address::Ip(bind), NetworkConfig::default()).await
    }
    pub async fn bind_sharing_with(
        identity: &Identity,
        bind: Address,
        config: NetworkConfig,
    ) -> Result<Self> {
        let endpoint = Self::bind_with(identity, bind, config).await?;
        Ok(endpoint.enable_sharing())
    }
    pub fn enable_terminal(self) -> Self {
        self.endpoint.set_alpns(vec![
            STATUS_PROGRESS_ALPN.to_vec(),
            ALPN.to_vec(),
            TERMINAL_ALPN.to_vec(),
        ]);
        self
    }
    pub fn enable_sharing(self) -> Self {
        self.endpoint.set_alpns(vec![
            STATUS_PROGRESS_ALPN.to_vec(),
            ALPN.to_vec(),
            TERMINAL_ALPN.to_vec(),
            SHARING_ALPN.to_vec(),
        ]);
        self
    }
    pub fn enable_routing(self) -> Self {
        self.endpoint.set_alpns(vec![
            STATUS_PROGRESS_ALPN.to_vec(),
            ALPN.to_vec(),
            TERMINAL_ALPN.to_vec(),
            SHARING_ALPN.to_vec(),
            ROUTING_ALPN.to_vec(),
        ]);
        self
    }
    pub async fn connect_routing_address(
        &self,
        peer: DeviceId,
        address: Address,
    ) -> Result<OpenedConnection> {
        self.connect_for(peer, address, ROUTING_ALPN).await
    }
    pub async fn connect_sharing(
        &self,
        peer: DeviceId,
        address: SocketAddr,
    ) -> Result<OpenedConnection> {
        self.connect_for(peer, Address::Ip(address), SHARING_ALPN)
            .await
    }
    pub fn id(&self) -> DeviceId {
        self.endpoint.id()
    }
    /// Active and closing isolated carriers, for local resource diagnostics.
    pub fn isolated_channels(&self) -> usize {
        4 - self.isolation_slots.available_permits()
    }
    pub fn addresses(&self) -> Vec<SocketAddr> {
        self.endpoint.bound_sockets()
    }
    pub async fn incoming(&self) -> Option<Incoming> {
        self.endpoint.accept().await
    }
    pub async fn handshake(incoming: Incoming) -> Result<Connection> {
        Ok(tokio::time::timeout(WITHIN, async { incoming.await }).await??)
    }
    pub async fn connect(&self, peer: DeviceId, address: SocketAddr) -> Result<OpenedConnection> {
        self.connect_for(peer, Address::Ip(address), ALPN).await
    }
    pub async fn connect_terminal(
        &self,
        peer: DeviceId,
        address: SocketAddr,
    ) -> Result<OpenedConnection> {
        self.connect_for(peer, Address::Ip(address), TERMINAL_ALPN)
            .await
    }
    pub async fn connect_address(
        &self,
        peer: DeviceId,
        address: Address,
    ) -> Result<OpenedConnection> {
        self.connect_for(peer, address, ALPN).await
    }
    pub async fn connect_terminal_address(
        &self,
        peer: DeviceId,
        address: Address,
    ) -> Result<OpenedConnection> {
        self.connect_for(peer, address, TERMINAL_ALPN).await
    }
    pub async fn connect_sharing_address(
        &self,
        peer: DeviceId,
        address: Address,
    ) -> Result<OpenedConnection> {
        self.connect_for(peer, address, SHARING_ALPN).await
    }
    pub fn policy_matches(&self, config: &NetworkConfig) -> bool {
        self.config.same_instance(config)
    }
    pub fn mode(&self) -> &'static str {
        self.config.mode()
    }
    pub fn configured_relay(&self) -> Option<String> {
        self.config.relay_url().map(ToString::to_string)
    }
    fn device(&self, peer: DeviceId) -> Result<DeviceGate> {
        let mut devices = self
            .devices
            .lock()
            .map_err(|_| "device registry poisoned")?;
        if !devices.contains_key(&peer) && devices.len() == 128 {
            return error("device dial capacity reached");
        }
        Ok(devices
            .entry(peer)
            .or_insert_with(|| Arc::new(Mutex::new(DeviceState::default())))
            .clone())
    }
    async fn dial_relay(
        &self,
        peer: DeviceId,
        alpn: &'static [u8],
        route: Address,
    ) -> Result<OpenedConnection> {
        tokio::time::timeout(WITHIN, async {
            let device = self.device(peer)?;
            let mut generation = device.lock().await;
            if self.closed.load(Ordering::Acquire) || self.endpoint.is_closed() {
                return error("endpoint closed");
            }
            if generation.address != Some(route) {
                generation.route_generation = generation.route_generation.wrapping_add(1);
                generation.changed = generation.address.is_some();
                generation.address = Some(route);
                generation.isolated.take();
            }
            let hint = self.config.with_relay_hints(EndpointAddr::new(peer))?;
            // A route invalidated by peer-relay recovery must not fall back to
            // the primary endpoint. iroh keeps that endpoint's old relay dial
            // eligible, so use a fresh isolated carrier and leave `changed`
            // set until that carrier authenticates successfully.
            let replacing_stale_route = generation.changed;
            let (connection, owner) = if self.config.native_automatic() {
                if generation.changed {
                    return error("native auto stale route requires original connection recovery");
                }
                // Keep the sole native Relay registration. Never wrap this
                // shared endpoint in Outbound, whose Drop closes its endpoint.
                self.hints.set_endpoint_info(hint.clone());
                let connection = connect_native(&self.endpoint, hint, alpn, &self.config).await?;
                (connection, None)
            } else if generation.changed {
                let (connection, owner) = self.isolate_relay_for(hint.clone(), alpn).await?;
                (connection, Some(owner))
            } else if let Some(owner) = generation.isolated.clone() {
                let connection = connect_native(&owner.endpoint, hint, alpn, &self.config)
                    .await
                    .map_err(|_| std::io::Error::other("isolated relay peer handshake failed"))?;
                (connection, Some(owner))
            } else {
                self.hints.set_endpoint_info(hint.clone());
                let connection = connect_native(&self.endpoint, hint, alpn, &self.config)
                    .await
                    .map_err(|_| std::io::Error::other("configured relay peer handshake failed"))?;
                (connection, None)
            };
            if self.closed.load(Ordering::Acquire) || connection.remote_id() != peer {
                connection.close(1u32.into(), b"endpoint closed or identity mismatch");
                return error("relay endpoint closed or peer identity mismatch");
            }
            self.config.check_connection(&connection)?;
            if replacing_stale_route && !self.config.native_automatic() {
                let Some(owner) = owner.as_ref() else {
                    connection.close(1u32.into(), b"fresh relay owner missing");
                    return error("fresh relay owner missing");
                };
                generation.isolated = Some(owner.clone());
                generation.changed = false;
            }
            Ok(OpenedConnection {
                delivery_progress: std::sync::atomic::AtomicU64::new(0),
                connection,
                _owner: owner,
                transport: TransportInfo {
                    business_reply: None,
                    address_discovery: None,
                    isolated: generation.isolated.is_some(),
                    local_addresses: generation
                        .isolated
                        .as_ref()
                        .map_or_else(|| self.addresses(), |owner| owner.endpoint.bound_sockets()),
                    mode: self.mode(),
                    paths: vec![],
                    recoveries: 0,
                    probe_attempts: 0,
                },
                recovery: Some(recovery::Recovery {
                    endpoint: self.endpoint.clone(),
                    device: device.clone(),
                    probes: self.probes.clone(),
                    closed: self.closed.clone(),
                    alpn,
                    bind: self.bind,
                    isolation_slots: self.isolation_slots.clone(),
                    active_requests: Arc::new(AtomicU64::new(0)),
                    active_started: Arc::new(AtomicU64::new(0)),
                    stage: Arc::new(std::sync::atomic::AtomicU8::new(0)),
                    attempts: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                    recent: Arc::new(std::sync::Mutex::new(None)),
                    recent_redial_ms: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                }),
                config: self.config.clone(),
            })
        })
        .await?
    }
    async fn connect_for(
        &self,
        peer: DeviceId,
        address: Address,
        alpn: &'static [u8],
    ) -> Result<OpenedConnection> {
        self.config.check_address(address)?;
        let Address::Ip(address) = address else {
            return self.dial_relay(peer, alpn, address).await;
        };
        if address.port() == 0 || !unicast(address) {
            return error("invalid peer IP hint");
        }
        tokio::time::timeout(WITHIN, async {
            // Only this device's dials serialize. Another slow peer cannot consume
            // a healthy device's setup budget or replace its cached generation.
            let device = self.device(peer)?;
            let mut generation = device.lock().await;
            if self.closed.load(Ordering::Acquire) || self.endpoint.is_closed() {
                return error("endpoint closed");
            }
            if generation.address != Some(Address::Ip(address)) {
                generation.route_generation = generation.route_generation.wrapping_add(1);
                generation.changed = generation.address.is_some();
                generation.address = Some(Address::Ip(address));
                generation.isolated.take(); // A live Client keeps its own lease.
            }
            let mut hint = EndpointAddr::new(peer).with_ip_addr(address);
            if self.config.automatic() {
                hint = self.config.with_relay_hints(hint)?;
            }
            let (connection, owner) = if self.config.automatic() && (generation.changed || generation.isolated.is_some()) {
                // An isolated direct hint must never discard the configured Relay.
                // Race it against the primary Endpoint; never register a second
                // Endpoint with this same identity at that Relay.
                let cached = generation.isolated.clone();
                let direct_hint = EndpointAddr::new(peer).with_ip_addr(address);
                let direct = async {
                    let (connection, owner) = match cached {
                        Some(owner) => (connect_native(&owner.endpoint,direct_hint,alpn,&self.config).await?, owner),
                        None => self.isolate_for(direct_hint, alpn).await?,
                    };
                    Result::Ok((connection, Some(owner)))
                };
                let primary = async {
                    self.hints.set_endpoint_info(hint.clone());
                    let connection = connect_native(&self.endpoint,hint,alpn,&self.config).await?;
                    Result::Ok((connection, None))
                };
                tokio::pin!(direct);tokio::pin!(primary);
                let result = tokio::select! {
                    direct_result = &mut direct => match direct_result { Ok(value)=>Ok(value), Err(_)=>primary.await },
                    primary_result = &mut primary => match primary_result { Ok(value)=>Ok(value), Err(_)=>direct.await },
                }?;
                generation.isolated = result.1.clone();
                if result.1.is_none() { generation.changed = false; }
                result
            } else {
                match generation.isolated.clone() {
                Some(owner) => (connect_native(&owner.endpoint,hint,alpn,&self.config).await?, Some(owner)),
                None if generation.changed => {
                    // Public iroh 1.7 cannot clear the stale initial route per dial.
                    // Do not spend the entire deadline awaiting that route first.
                    // The clean carrier owns its own explicit MemoryLookup hint;
                    // leave the primary's other in-flight/active connections intact.
                    let (connection, owner) = self.isolate_for(hint, alpn).await?;
                    generation.isolated = Some(owner.clone());
                    (connection, Some(owner))
                }
                None => {
                    self.hints.set_endpoint_info(hint.clone());
                    (connect_native(&self.endpoint,hint,alpn,&self.config).await?, None)
                }
                }
            };
            if self.closed.load(Ordering::Acquire) {
                connection.close(1u32.into(), b"endpoint closed");
                return error("endpoint closed");
            }
            if connection.remote_id() != peer {
                return error("unexpected authenticated peer");
            }
            let transport = TransportInfo {
                business_reply: None,
                address_discovery: None,
                recoveries: 0, probe_attempts: 0,
                mode: self.mode(),
                paths: vec![],
                isolated: owner.is_some(),
                local_addresses: owner
                    .as_ref()
                    .map_or_else(|| self.addresses(), |owner| owner.endpoint.bound_sockets()),
            };
            Ok(OpenedConnection {
                delivery_progress: std::sync::atomic::AtomicU64::new(0),
                connection,
                _owner: owner,
                transport,
                recovery: self.config.automatic().then(|| recovery::Recovery {
                    endpoint: self.endpoint.clone(), device: device.clone(),
                    probes: self.probes.clone(), closed: self.closed.clone(), alpn,
                    bind: self.bind,
                    isolation_slots: self.isolation_slots.clone(),
                    active_requests: Arc::new(AtomicU64::new(0)), active_started: Arc::new(AtomicU64::new(0)),
                    stage: Arc::new(std::sync::atomic::AtomicU8::new(0)), attempts: Arc::new(std::sync::atomic::AtomicU64::new(0)), recent: Arc::new(std::sync::Mutex::new(None)), recent_redial_ms: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                }),
                config: self.config.clone(),
            })
        })
        .await?
    }
    #[cfg(all(test, unix))]
    async fn isolate(&self, hint: EndpointAddr) -> Result<(Connection, Arc<Outbound>)> {
        self.isolate_for(hint, ALPN).await
    }
    async fn isolate_for(
        &self,
        hint: EndpointAddr,
        alpn: &'static [u8],
    ) -> Result<(Connection, Arc<Outbound>)> {
        let mut bind = self.addresses().first().copied().ok_or("endpoint closed")?;
        bind.set_port(0);
        let config = if self.config.platform_network_changes() {
            NetworkConfig::default().with_platform_network_changes()
        } else {
            NetworkConfig::default()
        };
        self.isolate_with_bind(hint, alpn, Address::Ip(bind), &config)
            .await
    }

    async fn isolate_relay_for(
        &self,
        hint: EndpointAddr,
        alpn: &'static [u8],
    ) -> Result<(Connection, Arc<Outbound>)> {
        if self.config.native_automatic() {
            return error("native auto retains its single Relay registration");
        }
        let bind = match self.bind {
            Address::Relay => Address::Relay,
            Address::NativeAuto => {
                return error("native auto retains its single Relay registration");
            }
            Address::Ip(mut bind) => {
                bind.set_port(0);
                Address::Ip(bind)
            }
        };
        self.isolate_with_bind(hint, alpn, bind, &self.config).await
    }

    async fn isolate_with_bind(
        &self,
        hint: EndpointAddr,
        alpn: &'static [u8],
        bind: Address,
        config: &NetworkConfig,
    ) -> Result<(Connection, Arc<Outbound>)> {
        let permit = match self.isolation_slots.clone().try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) => {
                // Evict one idle generation, never a Client-held channel.
                // Its shutdown retains the slot; waiting is still within
                // this dial's original budget.
                if !self.evict_idle()? {
                    return error("all isolated channels are in use");
                }
                self.isolation_slots.clone().acquire_owned().await?
            }
        };
        if self.closed.load(Ordering::Acquire) {
            return error("endpoint closed");
        }
        let hints = MemoryLookup::default();
        hints.set_endpoint_info(hint.clone());
        let events = network_events::subscribe(config.platform_network_changes());
        let endpoint = build_with_until(
            self.endpoint.secret_key().clone(),
            bind,
            hints,
            false,
            config,
            tokio::time::Instant::now() + WITHIN,
        )
        .await?;
        let owner = Arc::new(Outbound {
            _network_events: network_events::attach(&endpoint, events),
            endpoint,
            permit: std::sync::Mutex::new(Some(permit)),
        });
        {
            let mut tracked = self
                .isolated
                .lock()
                .map_err(|_| "isolation registry poisoned")?;
            tracked.retain(|x| x.strong_count() != 0);
            if self.closed.load(Ordering::Acquire) {
                return error("endpoint closed");
            }
            tracked.push(Arc::downgrade(&owner));
        }
        let connection = connect_native(&owner.endpoint, hint, alpn, config).await?;
        Ok((connection, owner))
    }

    fn evict_idle(&self) -> Result<bool> {
        let devices: Vec<_> = self
            .devices
            .lock()
            .map_err(|_| "device registry poisoned")?
            .values()
            .cloned()
            .collect();
        for device in devices {
            if let Ok(mut state) = device.try_lock()
                && state
                    .isolated
                    .as_ref()
                    .is_some_and(|owner| Arc::strong_count(owner) == 1)
            {
                state.isolated.take();
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub async fn close(&self) {
        if let Some(events) = &self._network_events {
            events.stop();
        }
        // Registration rechecks this flag under the same registry lock. A carrier
        // created concurrently is either in this snapshot or closes on drop.
        self.closed.store(true, Ordering::Release);
        let owners: Vec<_> = self
            .isolated
            .lock()
            .map(|v| v.iter().filter_map(Weak::upgrade).collect())
            .unwrap_or_default();
        let _ = tokio::time::timeout(WITHIN, async {
            let mut closing = tokio::task::JoinSet::new();
            let main = self.endpoint.clone();
            closing.spawn(async move {
                main.close().await;
            });
            for owner in owners {
                closing.spawn(async move {
                    owner.endpoint.close().await;
                });
            }
            while closing.join_next().await.is_some() {}
        })
        .await;
        if let Ok(devices) = self.devices.lock() {
            for device in devices.values() {
                if let Ok(mut generation) = device.try_lock() {
                    generation.isolated.take();
                }
            }
        }
    }
}

async fn connect_native(
    endpoint: &Endpoint,
    hint: EndpointAddr,
    alpn: &[u8],
    config: &NetworkConfig,
) -> Result<Connection> {
    if config.automatic() && alpn == ALPN {
        let options =
            iroh::endpoint::ConnectOptions::new().with_additional_alpns(vec![ALPN.to_vec()]);
        Ok(endpoint
            .connect_with_opts(hint, STATUS_PROGRESS_ALPN, options)
            .await?
            .await?)
    } else {
        Ok(endpoint.connect(hint, alpn).await?)
    }
}
async fn build_with_until(
    key: SecretKey,
    bind: Address,
    hints: MemoryLookup,
    accept: bool,
    config: &NetworkConfig,
    deadline: tokio::time::Instant,
) -> Result<Endpoint> {
    config.check_address(bind)?;
    let transport = stream_config(config.automatic());
    let observer = pool_trace::Observer::new(config);
    let mut builder = Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .keylog(false)
        .alpns(if accept {
            vec![STATUS_PROGRESS_ALPN.to_vec(), ALPN.to_vec()]
        } else {
            vec![]
        })
        .clear_address_lookup()
        .relay_mode(RelayMode::Disabled)
        .net_report_config(config.net_report_config())
        .transport_config(transport);
    #[cfg(feature = "carrier")]
    if config.ack_speed_optimization() {
        builder = builder.path_selector(Arc::new(
            iroh::endpoint::transports::AckSpeedSelector::default(),
        ));
    }
    if config.relay_pool() {
        builder = builder
            .hooks(policy::PoolHooks(config.clone()))
            .relay_pool_recovery();
    } else {
        builder = builder.address_lookup(hints);
    }
    if let Some(observer) = &observer {
        builder = builder.hooks(observer.clone());
    }
    if config.system_dns_only() {
        use iroh::dns::{DnsResolver, FallbackMode};
        builder = builder.dns_resolver(
            DnsResolver::builder()
                .with_system_defaults()
                .with_fallback_mode(FallbackMode::Never)
                .build(),
        );
    }
    if !config.native_automatic() {
        builder = builder.clear_ip_transports();
    }
    if let Some(map) = config.relay_map() {
        builder = builder
            .relay_mode(RelayMode::Custom(map))
            .min_relay_protocol_version(iroh::RelayProtocolVersion::V3);
        if let Some(ca) = config.ca() {
            builder = builder.ca_tls_config(ca);
        }
    }
    if let Address::Ip(bind) = bind {
        if !unicast(bind) {
            return error("bind an explicit unicast IP; wildcard bindings are not supported");
        }
        builder = builder.bind_addr(bind)?;
    }
    let endpoint = tokio::time::timeout_at(deadline, builder.bind())
        .await
        .map_err(|_| std::io::Error::other("network ready deadline at transport_bind"))?
        .map_err(|_| std::io::Error::other("network ready failed at transport_bind"))?;
    if let Some(observer) = observer {
        observer.home(&endpoint);
    }
    if config.relay_url().is_some() {
        let sockets = endpoint.bound_sockets();
        let bound_correctly = match bind {
            Address::Relay => sockets.is_empty(),
            Address::NativeAuto => {
                !sockets.is_empty()
                    && sockets
                        .iter()
                        .all(|socket| socket.ip().is_unspecified() && socket.port() != 0)
            }
            Address::Ip(bind) => {
                !sockets.is_empty() && sockets.iter().all(|socket| socket.ip() == bind.ip())
            }
        };
        if !bound_correctly {
            close_failed(endpoint);
            return error("network ready bound an unexpected IP transport");
        }
        // Automatic modes have usable IP sockets already. Optional Relay failure
        // cannot turn native/private direct connectivity into a registration dependency.
        if config.automatic() {
            return Ok(endpoint);
        }
        use iroh::Watcher;
        let mut watch = endpoint.home_relay_status();
        let wait = async {
            loop {
                let observed = watch.get();
                if observed.iter().any(|s| Some(s.url()) != config.relay_url()) {
                    return error("network ready failed: unconfigured relay observed");
                }
                if observed.len() == 1 && observed[0].is_connected() {
                    return Ok(());
                }
                if observed.iter().any(|s| s.is_protocol_incompatible()) {
                    return error(
                        "network ready failed at relay_registration: protocol_incompatible_observed",
                    );
                }
                if observed.iter().any(|s| s.auth_denied_reason().is_some()) {
                    return error(
                        "network ready failed at relay_registration: authentication_denied_observed",
                    );
                }
                watch.updated().await.map_err(|_| {
                    std::io::Error::other("network ready failed: relay observation stopped")
                })?;
            }
        };
        match tokio::time::timeout_at(deadline, wait).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                drop(watch);
                close_failed(endpoint);
                return Err(error);
            }
            Err(_) => {
                let observed = watch.get();
                let state = if observed.iter().any(|s| s.last_error().is_some()) {
                    "relay_failure_observed"
                } else {
                    "no_connected_relay_observed"
                };
                drop(watch);
                close_failed(endpoint);
                return Err(std::io::Error::other(format!(
                    "network ready deadline at relay_registration: {state}; check V3 compatibility and configured relay URLs (cause not determined)"
                ))
                .into());
            }
        }
        drop(watch);
        let addr = endpoint.addr();
        let urls: Vec<_> = addr.relay_urls().collect();
        if urls.len() != 1 || urls.first().copied() != config.relay_url() {
            close_failed(endpoint);
            return error("network ready failed: unconfigured home relay");
        }
    }
    Ok(endpoint)
}

fn stream_config(automatic: bool) -> QuicTransportConfig {
    QuicTransportConfig::builder()
        .max_concurrent_bidi_streams(8u32.into())
        .max_concurrent_uni_streams(0u32.into())
        .stream_receive_window(if automatic { 8192u32 } else { 4096u32 }.into())
        .receive_window(32768u32.into())
        .build()
}

fn close_failed(endpoint: Endpoint) {
    tokio::spawn(async move {
        let _ = tokio::time::timeout(WITHIN, endpoint.close()).await;
    });
}

fn unicast(address: SocketAddr) -> bool {
    !address.ip().is_unspecified()
        && !address.ip().is_multicast()
        && !matches!(address.ip(), std::net::IpAddr::V4(ip) if ip.is_broadcast())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn automatic_direct_does_not_wait_for_an_unavailable_optional_relay() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir()?;
        let config_dir = directory.path().join("config");
        std::fs::create_dir(&config_dir)?;
        std::fs::set_permissions(&config_dir, std::fs::Permissions::from_mode(0o700))?;
        let unused = std::net::TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/", unused.local_addr()?);
        let path = config_dir.join("network.json");
        std::fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({"mode":"auto_direct_relay","relay_url":url}))?,
        )?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        let config = NetworkConfig::load(&path)?;
        assert_eq!(config.mode(), "auto_direct_relay");
        assert!(config.check_address(Address::Relay).is_err());
        automatic_direct_roundtrip(directory.path(), config).await
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn public_automatic_mode_dials_real_ip_without_waiting_for_relay() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let unused = std::net::TcpListener::bind("127.0.0.1:0")?;
        let config =
            NetworkConfig::public_auto_direct_relay(&format!("https://{}/", unused.local_addr()?))?;
        automatic_direct_roundtrip(directory.path(), config).await
    }

    // Reuse the same real iroh handshake, data roundtrip and original 1s gate
    // for provisioned and explicit public automatic policies.
    async fn automatic_direct_roundtrip(
        directory: &std::path::Path,
        config: NetworkConfig,
    ) -> Result<()> {
        let caller_id = PrivateStore::initialize(&directory.join("caller"))?.identity()?;
        let server_id = PrivateStore::initialize(&directory.join("server"))?.identity()?;
        let started = tokio::time::Instant::now();
        let server = Arc::new(
            DirectEndpoint::bind_with(
                &server_id,
                Address::Ip("127.0.0.1:0".parse()?),
                config.clone(),
            )
            .await?,
        );
        let caller =
            DirectEndpoint::bind_with(&caller_id, Address::Ip("127.0.0.1:0".parse()?), config)
                .await?;
        let accepting = server.clone();
        let task = tokio::spawn(async move {
            let connection =
                DirectEndpoint::handshake(accepting.incoming().await.ok_or("closed")?).await?;
            let (mut send, mut recv) = connection.accept_bi().await?;
            send.write_all(&recv.read_to_end(64).await?).await?;
            send.finish()?;
            connection.closed().await;
            Result::Ok(())
        });
        let connection = tokio::time::timeout(
            Duration::from_secs(1),
            caller.connect(server.id(), server.addresses()[0]),
        )
        .await??;
        let (mut send, mut recv) = connection.open_bi().await?;
        send.write_all(b"real direct business").await?;
        send.finish()?;
        assert_eq!(recv.read_to_end(64).await?, b"real direct business");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "optional relay consumed direct deadline"
        );
        connection.check_policy()?;
        assert!(
            connection
                .diagnostics()
                .paths
                .iter()
                .any(|p| p.selected && p.kind == "ip")
        );
        connection.close(0u32.into(), b"finished");
        task.await??;
        caller.close().await;
        server.close().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn changed_hint_uses_a_clean_carrier_while_the_primary_dial_is_still_pending()
    -> Result<()> {
        let directory = tempfile::tempdir()?;
        let caller_id = PrivateStore::initialize(&directory.path().join("caller"))?.identity()?;
        let server_id = PrivateStore::initialize(&directory.path().join("server"))?.identity()?;
        let caller = DirectEndpoint::bind(&caller_id, "127.0.0.1:0".parse()?).await?;
        let server = Arc::new(DirectEndpoint::bind(&server_id, "127.0.0.1:0".parse()?).await?);
        let incoming = server.clone();
        let serving = tokio::spawn(async move {
            let connection =
                DirectEndpoint::handshake(incoming.incoming().await.ok_or("server closed")?)
                    .await?;
            let (mut send, mut recv) = connection.accept_bi().await?;
            let bytes = recv.read_to_end(64).await?;
            send.write_all(&bytes).await?;
            send.finish()?;
            let _ = connection.closed().await;
            Result::Ok(())
        });
        // A real native primary handshake has emitted its Initial at X, whose
        // socket deliberately never responds. No timing-dependent TLS error is
        // required before the application's new Y hint can be used.
        let silent = std::net::UdpSocket::bind("127.0.0.1:0")?;
        silent.set_nonblocking(true)?;
        let old_address = silent.local_addr()?;
        caller.device(server.id())?.lock().await.address = Some(Address::Ip(old_address));
        let primary = caller.endpoint.clone();
        let stale_hint = EndpointAddr::new(server.id()).with_ip_addr(old_address);
        let pending = tokio::spawn(async move { primary.connect(stale_hint, ALPN).await });
        tokio::time::timeout(Duration::from_secs(1), async {
            let mut bytes = [0; 2048];
            loop {
                if silent.recv_from(&mut bytes).is_ok() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await?;
        assert!(
            !pending.is_finished(),
            "primary dial unexpectedly completed before the new hint"
        );
        let main_addresses = caller.addresses();
        let result = caller.connect(server.id(), server.addresses()[0]).await;
        let client = result.expect(
            "new hint waited for the stale primary dial instead of selecting a clean carrier",
        );
        assert!(
            client.transport().isolated,
            "changed hint reused the stale primary route"
        );
        assert!(
            !pending.is_finished(),
            "clean dial required the primary dial to return first"
        );
        assert_eq!(client.remote_id(), server.id());
        let gate = caller.device(server.id())?;
        let state = gate.lock().await;
        assert_eq!(state.address, Some(Address::Ip(server.addresses()[0])));
        assert!(
            state.route_generation >= 1,
            "new endpoint did not advance route generation"
        );
        drop(state);
        let (mut send, mut recv) = client.open_bi().await?;
        send.write_all(b"one authenticated request").await?;
        send.finish()?;
        assert_eq!(recv.read_to_end(64).await?, b"one authenticated request");
        assert!(
            !pending.is_finished(),
            "business response waited for the stale primary dial"
        );
        assert_eq!(caller.addresses(), main_addresses);
        pending.abort();
        let _ = pending.await;
        caller.close().await;
        server.close().await;
        serving.await??;
        Ok(())
    }

    #[cfg(feature = "peer-relay")]
    #[tokio::test]
    async fn peer_relay_reset_advances_route_generation_before_replacement() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let caller = PrivateStore::initialize(&directory.path().join("caller"))?.identity()?;
        let peer = PrivateStore::initialize(&directory.path().join("peer"))?.identity()?;
        let endpoint = DirectEndpoint::bind(&caller, "127.0.0.1:0".parse()?).await?;
        let gate = endpoint.device(peer.id())?;
        {
            let mut state = gate.lock().await;
            state.address = Some(Address::Ip("127.0.0.1:9".parse()?));
            state.route_generation = 4;
            state.changed = false;
        }
        endpoint.reset_peer_relay_route(peer.id()).await?;
        let state = gate.lock().await;
        assert_eq!(state.route_generation, 5);
        assert!(state.changed);
        drop(state);
        endpoint.close().await;
        Ok(())
    }

    #[cfg(feature = "peer-relay")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn peer_relay_reset_uses_a_fresh_isolated_relay_carrier() -> Result<()> {
        use iroh_relay::server::{RelayConfig, RelayUrls, Server, ServerConfig};
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir()?;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))?;
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/", listener.local_addr()?);
        let mut relay_config = RelayConfig::from_http_listener(listener)?;
        relay_config.relay_urls = Some(RelayUrls::new([url.parse()?])?);
        let mut server_config = ServerConfig::default();
        server_config.relay = Some(relay_config);
        let relay = Server::spawn(server_config).await?;
        let profile = directory.path().join("network.json");
        std::fs::write(
            &profile,
            serde_json::to_vec(&serde_json::json!({
                "mode": "relay_only",
                "relay_url": url
            }))?,
        )?;
        std::fs::set_permissions(&profile, std::fs::Permissions::from_mode(0o600))?;
        let config = NetworkConfig::load(&profile)?;
        let caller_id = PrivateStore::initialize(&directory.path().join("caller"))?.identity()?;
        let peer_id = PrivateStore::initialize(&directory.path().join("peer"))?.identity()?;
        let caller = DirectEndpoint::bind_with(&caller_id, Address::Relay, config.clone()).await?;
        let peer = Arc::new(
            DirectEndpoint::bind_with(&peer_id, Address::Relay, config)
                .await?
                .enable_peer_relay(true),
        );
        let accepting = peer.clone();
        let accept_task = tokio::spawn(async move {
            while let Some(incoming) = accepting.incoming().await {
                let connection = DirectEndpoint::handshake(incoming).await?;
                tokio::spawn(async move {
                    let _ = connection.closed().await;
                });
            }
            Result::Ok(())
        });

        let first = caller
            .connect_peer_relay_address(peer.id(), Address::Relay)
            .await?;
        assert!(!first.transport().isolated);
        first.close(0u32.into(), b"replace route");

        caller.reset_peer_relay_route(peer.id()).await?;
        let replacement = caller
            .connect_peer_relay_address(peer.id(), Address::Relay)
            .await?;
        assert!(
            replacement.transport().isolated,
            "stale relay route fell back to the primary endpoint"
        );
        let gate = caller.device(peer.id())?;
        let state = gate.lock().await;
        assert!(!state.changed, "fresh relay carrier remained stale");
        assert!(
            state.isolated.is_some(),
            "fresh relay owner was not retained"
        );
        drop(state);
        replacement.close(0u32.into(), b"test complete");
        caller.close().await;
        peer.close().await;
        accept_task.await??;
        relay.shutdown().await?;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn isolation_capacity_evicts_only_idle_real_tls_channels() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let identity = PrivateStore::initialize(&directory.path().join("main"))?.identity()?;
        let main = DirectEndpoint::bind(&identity, "127.0.0.1:0".parse()?).await?;
        let mut servers = Vec::new();
        let mut hints = Vec::new();
        for index in 0..5 {
            let identity =
                PrivateStore::initialize(&directory.path().join(format!("server{index}")))?
                    .identity()?;
            let server = Arc::new(DirectEndpoint::bind(&identity, "127.0.0.1:0".parse()?).await?);
            hints.push(EndpointAddr::new(server.id()).with_ip_addr(server.addresses()[0]));
            let incoming = server.clone();
            let task = tokio::spawn(async move {
                let connection =
                    DirectEndpoint::handshake(incoming.incoming().await.ok_or("server closed")?)
                        .await?;
                while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                    let bytes = recv.read_to_end(64).await?;
                    send.write_all(&bytes).await?;
                    send.finish()?;
                }
                Result::Ok(())
            });
            servers.push((server, task));
        }
        let mut clients = Vec::new();
        for hint in &hints[..4] {
            // Exercise the real carrier helper directly, without requiring the
            // preferred primary route to fail just to prepare a capacity test.
            let (connection, owner) =
                tokio::time::timeout(WITHIN, main.isolate(hint.clone())).await??;
            main.devices.lock().unwrap().insert(
                hint.id,
                Arc::new(Mutex::new(DeviceState {
                    address: Some(Address::Ip(*hint.ip_addrs().next().unwrap())),
                    route_generation: 0,
                    changed: true,
                    isolated: Some(owner.clone()),
                    reprobe: Default::default(),
                })),
            );
            clients.push(Some(OpenedConnection {
                delivery_progress: std::sync::atomic::AtomicU64::new(0),
                connection,
                _owner: Some(owner),
                transport: TransportInfo {
                    business_reply: None,
                    address_discovery: None,
                    recoveries: 0,
                    probe_attempts: 0,
                    isolated: true,
                    local_addresses: Vec::new(),
                    mode: "direct_private",
                    paths: vec![],
                },
                config: NetworkConfig::default(),
                recovery: None,
            }));
        }
        assert_eq!(main.isolated_channels(), 4);
        assert!(
            tokio::time::timeout(WITHIN, main.isolate(hints[4].clone()))
                .await?
                .is_err()
        );
        clients[0].take();
        let (fifth, owner) = tokio::time::timeout(WITHIN, main.isolate(hints[4].clone())).await??;
        assert_eq!(fifth.remote_id(), hints[4].id);
        assert!(main.isolated_channels() <= 4);
        for client in clients.iter().flatten() {
            let (mut send, mut recv) = client.open_bi().await?;
            send.write_all(b"still alive").await?;
            send.finish()?;
            assert_eq!(
                tokio::time::timeout(WITHIN, recv.read_to_end(64)).await??,
                b"still alive"
            );
        }
        main.close().await;
        assert!(fifth.close_reason().is_some());
        drop(owner);
        for (server, task) in servers {
            server.close().await;
            task.await??;
        }
        Ok(())
    }
}
