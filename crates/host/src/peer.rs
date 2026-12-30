//! Authenticated status and an explicitly authorized gateway to existing local PTYs.
pub use khor_network::p2p::{
    Address, DeviceId, DirectEndpoint, NetworkConfig, RequestAck, Result, RouteEvidence,
    TransportInfo,
};
pub mod catalog;
pub mod peer_relay;
pub mod routing;
pub mod sharing;
#[cfg(all(feature = "ssh-carrier", unix))]
pub mod ssh_carrier;
pub mod terminal;
use khor_network::p2p::{Identity, PrivateStore, VerifiedPeer, error};
use khor_trust::PairedDevices;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet, future::Future, net::SocketAddr, path::Path, sync::Arc, time::Duration,
};
use tokio::{sync::Semaphore, task::JoinSet};

const MAX_PEERS: usize = 128;
const CONNECTIONS: usize = 16;
const ROUTING_IO: usize = 8;
const IDLE: Duration = Duration::from_secs(30);
const REQUEST: Duration = Duration::from_secs(5);
const MAX_FRAME: usize = 1024;
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PairRecord {
    version: u32,
    node: String,
    peers: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    admissions: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    terminals: Vec<terminal::Grant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    forwarding: Option<peer_relay::Record>,
}
impl Default for PairRecord {
    fn default() -> Self {
        Self {
            version: VERSION,
            node: String::new(),
            peers: BTreeSet::new(),
            admissions: Default::default(),
            terminals: Vec::new(),
            forwarding: None,
        }
    }
}
impl PairRecord {
    fn validate(&self, node: DeviceId) -> Result<()> {
        if !matches!(self.version, 1 | 2)
            || self.node != node.to_string()
            || self.peers.len() > MAX_PEERS
        {
            return error("invalid pairing record");
        }
        for id in &self.peers {
            let parsed: DeviceId = id.parse().map_err(|_| "invalid paired identity")?;
            if parsed.to_string() != *id || parsed == node {
                return error("invalid paired identity");
            }
        }
        if self.admissions.iter().any(|(subject, generation)| {
            !self.peers.contains(subject) || !khor_protocol::valid_id(generation)
        }) {
            return error("invalid admission generation");
        }
        if self.terminals.len() > 24 {
            return error("too many terminal grants");
        }
        for grant in &self.terminals {
            grant.validate(&self.peers)?;
        }
        if let Some(forwarding) = &self.forwarding {
            forwarding.validate(node)?;
        }
        Ok(())
    }
    fn allows(self, peer: DeviceId) -> bool {
        PairedDevices::from_ids(self.peers).allows(&peer.to_string())
    }
}

#[derive(Clone)]
pub struct PeerHost {
    store: PrivateStore,
    id: DeviceId,
    network: NetworkConfig,
    io: Arc<Semaphore>,
    catalog_io: Arc<Semaphore>,
    catalog_root: Option<std::path::PathBuf>,
    catalog_clock: (std::time::SystemTime, std::time::Instant),
    catalog_gateway: Arc<std::sync::Mutex<Option<String>>>,
    catalog_highwater: Arc<std::sync::Mutex<u64>>,
    terminal: Option<Arc<terminal::Gateway>>,
    sharing: Option<Arc<sharing::Gateway>>,
    routing_io: Arc<Semaphore>,
    routing_files: Arc<Semaphore>,
    routing_flows: Arc<Semaphore>,
    routing_exits: Arc<routing::exit_fence::Registry>,
    browser_views: Arc<Semaphore>,
    routing_checks: Arc<Semaphore>,
    routing_endpoint: Option<Arc<DirectEndpoint>>,
    routing_epoch: Arc<std::sync::Mutex<Option<String>>>,
    routing_owner: Option<Arc<std::fs::File>>,
    #[cfg(unix)]
    routing_exit_admin: Option<Arc<routing::exit_admin::Admin>>,
    /// Versioned execution-device workspaces exposed through the authenticated
    /// routing endpoint. Handles are restored from the durable catalog
    /// publication when a catalog is configured.
    zed_workspaces: Arc<std::sync::Mutex<routing::ZedRegistry>>,
    zed_slots: Arc<Semaphore>,
    #[cfg(feature = "peer-relay")]
    forwarding: Option<Arc<peer_relay::Gateway>>,
    #[cfg(feature = "peer-relay")]
    forward_context: Option<Arc<peer_relay::Proof>>,
    #[cfg(feature = "peer-relay")]
    read_candidate_leases: bool,
    #[cfg(feature = "peer-relay")]
    carrier_admission: Option<Arc<peer_relay::ClientAdmission>>,
    #[cfg(all(feature = "ssh-carrier", unix))]
    ssh_service: Option<Arc<ssh_carrier::Admin>>,
    #[cfg(all(feature = "ssh-carrier", unix))]
    ssh_scope: Option<Arc<ssh_carrier::Bound>>,
    #[cfg(feature = "tasks")]
    tasks: Option<Arc<routing::tasks::Service>>,
}
impl PeerHost {
    pub fn initialize(path: &Path) -> Result<Self> {
        Self::from_store(PrivateStore::initialize(path)?)
    }
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_store(PrivateStore::open(path)?)
    }
    fn from_store(store: PrivateStore) -> Result<Self> {
        let id = store.identity()?.id();
        Ok(Self {
            store,
            id,
            network: NetworkConfig::default(),
            io: Arc::new(Semaphore::new(4)),
            catalog_io: Arc::new(Semaphore::new(1)),
            catalog_root: None,
            catalog_gateway: Arc::new(std::sync::Mutex::new(None)),
            catalog_highwater: Arc::new(std::sync::Mutex::new(0)),
            catalog_clock: (std::time::SystemTime::now(), std::time::Instant::now()),
            terminal: None,
            sharing: None,
            routing_io: Arc::new(Semaphore::new(ROUTING_IO)),
            routing_files: Arc::new(Semaphore::new(4)),
            routing_flows: Arc::new(Semaphore::new(4)),
            routing_exits: Arc::default(),
            browser_views: Arc::new(Semaphore::new(4)),
            routing_checks: Arc::new(Semaphore::new(4)),
            routing_endpoint: None,
            routing_epoch: Arc::new(std::sync::Mutex::new(None)),
            routing_owner: None,
            #[cfg(unix)]
            routing_exit_admin: None,
            zed_workspaces: Arc::new(std::sync::Mutex::new(routing::ZedRegistry::default())),
            zed_slots: routing::ZedRegistry::lease_capacity(),
            #[cfg(feature = "peer-relay")]
            forwarding: None,
            #[cfg(feature = "peer-relay")]
            forward_context: None,
            #[cfg(feature = "peer-relay")]
            read_candidate_leases: false,
            #[cfg(feature = "peer-relay")]
            carrier_admission: None,
            #[cfg(all(feature = "ssh-carrier", unix))]
            ssh_service: None,
            #[cfg(all(feature = "ssh-carrier", unix))]
            ssh_scope: None,
            #[cfg(feature = "tasks")]
            tasks: None,
        })
    }
    pub fn with_network(mut self, network: NetworkConfig) -> Self {
        self.network = network;
        self
    }
    pub fn id(&self) -> DeviceId {
        self.id
    }
    /// Local administration only. Never expose admission generations or grants.
    pub fn paired_ids(&self) -> Result<Vec<String>> {
        if self.store.identity()?.id() != self.id {
            return error("device identity changed");
        }
        let Some(record) = self.store.read_record::<PairRecord>()? else {
            return Ok(Vec::new());
        };
        record.validate(self.id)?;
        Ok(record.peers.into_iter().collect())
    }

    /// An operator explicitly requests a one-shot status check before accepting
    /// a public ID. This has no persistent effect. The target must have admitted
    /// this identity. No client or caller-selected operation escapes this check.
    pub async fn verify_pair_candidate(
        &self,
        peer: DeviceId,
        bind: Address,
        hint: Address,
    ) -> Result<()> {
        if peer == self.id {
            return error("cannot pair this device with itself");
        }
        let endpoint = self.bind_address(bind).await?;
        let deadline = tokio::time::Instant::now() + REQUEST;
        let result = tokio::time::timeout_at(deadline, async {
            let connection = endpoint.connect_address(peer, hint).await?;
            if connection.remote_id() != peer {
                return error("candidate identity mismatch");
            }
            let query = serde_json::to_vec(&StatusRequest {
                version: VERSION,
                operation: "status".into(),
            })?;
            let verify = || async {
                if self.identity().await?.id() != self.id {
                    return error("device identity changed");
                }
                Ok(())
            };
            let result = connection
                .exchange_until(&query, MAX_FRAME, deadline, false, false, verify)
                .await;
            connection.close(0u32.into(), b"candidate verification complete");
            let khor_network::p2p::Exchange::Reply(bytes) = result? else {
                return error("candidate status unavailable");
            };
            verified_status(&bytes, peer, self.id)?;
            verify().await
        })
        .await;
        endpoint.close().await;
        result?
    }

    pub fn set_pair(&self, peer: DeviceId, allow: bool) -> Result<()> {
        if peer == self.id {
            return error("cannot pair this device with itself");
        }
        let existing: Option<PairRecord> = self.store.read_record()?;
        if let Some(record) = &existing {
            record.validate(self.id)?;
        }
        let record = existing.unwrap_or_default();
        let mut sessions: BTreeSet<_> = record
            .terminals
            .iter()
            .filter(|g| g.subject == peer.to_string())
            .map(|g| g.session.clone())
            .collect();
        sessions.extend(
            record
                .forwarding
                .iter()
                .flat_map(|r| &r.grants)
                .filter_map(|g| g.locked_session(self.id, peer).map(str::to_owned)),
        );
        let _locks: Vec<_> = if allow {
            Vec::new()
        } else {
            sessions
                .iter()
                .map(|s| self.store.session_lock(s))
                .collect::<Result<_>>()?
        };
        // Pairing changes are low-frequency administrator actions. A routing
        // flow may briefly hold the same record lock, so wait for bounded
        // contention instead of surfacing a transient `WouldBlock` to the UI.
        self.store.update_record_retry::<PairRecord>(|record| {
            if record.node.is_empty() {
                record.node = self.id.to_string();
            }
            record.validate(self.id)?;
            record.version = 2;
            if allow {
                record.peers.insert(peer.to_string());
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    record.admissions.entry(peer.to_string())
                {
                    entry.insert(khor_protocol::token()?);
                }
            } else {
                if record
                    .terminals
                    .iter()
                    .any(|g| g.subject == peer.to_string() && !sessions.contains(&g.session))
                {
                    return error("terminal policy changed; retry revocation");
                }
                if record
                    .forwarding
                    .iter()
                    .flat_map(|r| &r.grants)
                    .filter_map(|g| g.locked_session(self.id, peer))
                    .any(|session| !sessions.contains(session))
                {
                    return error("forwarding policy changed; retry revocation");
                }
                record.terminals.retain(|g| g.subject != peer.to_string());
                if let Some(forwarding) = &mut record.forwarding {
                    forwarding.grants.retain(|grant| !grant.involves(peer));
                }
                record.peers.remove(&peer.to_string());
                record.admissions.remove(&peer.to_string());
            }
            record.validate(self.id)
        })
    }
    // An explicitly enabled forwarding gateway has a bounded disk executor.
    // Other entry points retain the existing general-purpose IO admission.
    async fn record_io<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        #[cfg(feature = "peer-relay")]
        if let Some(gateway) = &self.forwarding {
            return gateway.checks.run(work).await;
        }
        let permit = self.io.clone().acquire_owned().await?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            work()
        })
        .await?
    }
    async fn identity(&self) -> Result<Identity> {
        let store = self.store.clone();
        self.record_io(move || store.identity()).await
    }
    async fn authorize(&self, peer: DeviceId) -> Result<()> {
        self.authorize_observed(peer, khor_protocol::input_trace::Operation::Other)
            .await
    }
    async fn authorize_observed(
        &self,
        peer: DeviceId,
        _operation: khor_protocol::input_trace::Operation,
    ) -> Result<()> {
        let store = self.store.clone();
        let node = self.id;
        #[cfg(feature = "peer-relay")]
        let admission = self.carrier_admission.clone();
        // A timed-out NFS job keeps its own slot until the real call returns.
        khor_protocol::qa_input_trace!(_operation, AuthorityQueued);
        let result = self
            .record_io(move || {
                khor_protocol::qa_input_trace!(_operation, AuthorityWorkBegin);
                let result: Result<()> = (|| {
                    khor_protocol::qa_input_trace!(_operation, AuthorityIdentityBegin);
                    let identity = store.identity();
                    khor_protocol::qa_input_trace!(_operation, AuthorityIdentityEnd);
                    if identity?.id() != node {
                        return error("identity changed; restart explicitly");
                    }
                    khor_protocol::qa_input_trace!(_operation, AuthorityRecordBegin);
                    let record = store.read_record::<PairRecord>();
                    khor_protocol::qa_input_trace!(_operation, AuthorityRecordEnd);
                    let record = record?.ok_or("device is not paired")?;
                    record.validate(node)?;
                    #[cfg(feature = "peer-relay")]
                    if let Some(admission) = admission {
                        admission.check(&record)?;
                    }
                    if !record.allows(peer) {
                        return error("device is not paired");
                    }
                    Ok(())
                })();
                khor_protocol::qa_input_trace!(_operation, AuthorityWorkEnd);
                result
            })
            .await;
        khor_protocol::qa_input_trace!(_operation, AuthorityReturned);
        result
    }
    pub async fn bind(&self, bind: SocketAddr) -> Result<DirectEndpoint> {
        self.bind_address(Address::Ip(bind)).await
    }
    pub async fn bind_address(&self, bind: Address) -> Result<DirectEndpoint> {
        let deadline = tokio::time::Instant::now() + REQUEST;
        let identity = tokio::time::timeout_at(deadline, self.identity())
            .await
            .map_err(|_| std::io::Error::other("network ready deadline at identity_read"))??;
        if identity.id() != self.id {
            return error("identity changed");
        }
        let endpoint =
            DirectEndpoint::bind_until(&identity, bind, self.network.clone(), deadline).await?;
        #[cfg(feature = "peer-relay")]
        if let Some(gateway) = &self.forwarding {
            *gateway
                .dialer
                .lock()
                .map_err(|_| "forwarding dialer poisoned")? = Some(endpoint.peer_relay_dialer());
            return Ok(endpoint.enable_peer_relay(self.terminal.is_some()));
        }
        Ok(if self.sharing.is_some() {
            endpoint.enable_sharing()
        } else if self.terminal.is_some() {
            endpoint.enable_terminal()
        } else {
            endpoint
        })
    }
    pub async fn connect(
        &self,
        endpoint: &DirectEndpoint,
        peer: DeviceId,
        address: SocketAddr,
    ) -> Result<PeerClient> {
        self.connect_address(endpoint, peer, Address::Ip(address))
            .await
    }
    pub async fn connect_address(
        &self,
        endpoint: &DirectEndpoint,
        peer: DeviceId,
        address: Address,
    ) -> Result<PeerClient> {
        if endpoint.id() != self.id || !endpoint.policy_matches(&self.network) {
            return error("endpoint identity or network policy mismatch");
        }
        tokio::time::timeout(REQUEST, async {
            self.authorize(peer).await?;
            let connection = endpoint.connect_address(peer, address).await?;
            Ok(PeerClient {
                host: self.clone(),
                connection: std::sync::Mutex::new(Arc::new(connection)),
                closed: std::sync::atomic::AtomicBool::new(false),
            })
        })
        .await
        .map_err(|_| std::io::Error::other("network deadline at peer_connect"))?
    }
    /// Handshakes and requests have independent bounded slots and deadlines.
    pub async fn serve(
        &self,
        endpoint: &DirectEndpoint,
        shutdown: impl Future<Output = ()>,
    ) -> Result<()> {
        if cfg!(windows) {
            return error("Windows peer is client-only");
        }
        if endpoint.id() != self.id || !endpoint.policy_matches(&self.network) {
            return error("endpoint identity or network policy mismatch");
        }
        let catalog_prepared = self
            .catalog_gateway
            .lock()
            .map_err(|_| "catalog gateway poisoned")?
            .is_some();
        let _catalog_owner = if catalog_prepared {
            None
        } else {
            self.prepare_catalog_service()?
        };
        let slots = Arc::new(Semaphore::new(CONNECTIONS));
        // Guest views cannot retain all established service slots.
        let guests = Arc::new(Semaphore::new(CONNECTIONS - 4));
        let routed = guests.clone();
        let mut tasks = JoinSet::new();
        #[cfg(unix)]
        self.start_exit_admin(&mut tasks)?;
        #[cfg(all(feature = "tasks", unix))]
        self.start_task_admin(&mut tasks)?;
        #[cfg(all(feature = "ssh-carrier", unix))]
        if let Some(admin) = &self.ssh_service {
            admin.clone().start(&mut tasks).await?;
        }
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                _ = &mut shutdown => break,
                _ = tasks.join_next(), if !tasks.is_empty() => {},
                incoming = endpoint.incoming() => {
                    let Some(incoming) = incoming else { break; };
                    let Ok(permit) = slots.clone().try_acquire_owned() else { incoming.refuse(); continue; };
                    let host = self.clone();
                    let guests = guests.clone();
                    let routed = routed.clone();
                    tasks.spawn(async move {
                        let _permit = permit;
                        if let Ok(connection) = DirectEndpoint::handshake(incoming).await {
                            let _routed = if connection.alpn() == khor_network::p2p::ROUTING_ALPN {
                                let Ok(permit) = routed.try_acquire_owned() else { connection.close(1u32.into(),b"routing capacity reached"); return; };
                                Some(permit)
                            } else { None };
                            let _guest = if connection.alpn() == khor_network::p2p::SHARING_ALPN {
                                let Ok(permit) = guests.try_acquire_owned() else { connection.close(1u32.into(),b"guest capacity reached"); return; };
                                Some(permit)
                            } else { None };
                            #[cfg(feature = "peer-relay")]
                            if connection.alpn()==khor_network::p2p::PEER_RELAY_ALPN {
                                let _ = host.serve_peer_relay_connection(&connection).await;
                                connection.close(0u32.into(), b"forwarding ended");
                                return;
                            }
                            let result = if connection.alpn()==khor_network::p2p::TERMINAL_ALPN {Ok(host.serve_connection(&connection).await)}else{tokio::time::timeout(Duration::from_secs(300), host.serve_connection(&connection)).await};
                            let reason = if matches!(result, Ok(Ok(()))) { b"finished".as_slice() } else { b"access denied or invalid request".as_slice() };
                            connection.close(1u32.into(), reason);
                        }
                    });
                }
            }
        }
        endpoint.close().await;
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
        #[cfg(feature = "tasks")]
        self.stop_task_jobs()?;
        Ok(())
    }
    async fn serve_connection(&self, connection: &khor_network::p2p::Connection) -> Result<()> {
        self.network.check_connection(connection)?;
        let peer = VerifiedPeer::of(connection);
        #[cfg(feature = "peer-relay")]
        if connection.alpn() == khor_network::p2p::PEER_RELAY_ALPN {
            return error("forwarding requires its endpoint-aware service dispatcher");
        }
        if connection.alpn() == khor_network::p2p::ROUTING_ALPN {
            return self.serve_routing_connection(connection, peer.id()).await;
        }
        if connection.alpn() == khor_network::p2p::SHARING_ALPN {
            return self.serve_sharing_connection(connection, peer.id()).await;
        }
        if connection.alpn() == khor_network::p2p::TERMINAL_ALPN {
            return self.serve_terminal_connection(connection, peer.id()).await;
        }
        tokio::time::timeout(REQUEST, self.authorize(peer.id())).await??;
        for sequence in 0..128 {
            self.network.check_connection(connection)?;
            let (mut send, mut recv) = tokio::time::timeout(IDLE, connection.accept_bi()).await??;
            tokio::time::timeout(REQUEST, async {
                let bytes = recv.read_to_end(MAX_FRAME).await?;
                let request: StatusRequest = serde_json::from_slice(&bytes)?;
                if request.version == VERSION
                    && matches!(request.operation.as_str(), "catalog" | "catalog/progress/1")
                {
                    let framed = request.operation == "catalog/progress/1";
                    let reply =
                        progress_while(&mut send, framed, self.catalog_for(peer.id())).await??;
                    let bytes = serde_json::to_vec(&reply)?;
                    if bytes.len() > 512 * 1024 {
                        return error("catalog reply oversized");
                    }
                    if framed {
                        send.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
                    }
                    send.write_all(&bytes).await?;
                    send.finish()?;
                    if sequence == 127 && send.stopped().await?.is_some() {
                        return error("catalog reply stopped");
                    }
                    return Result::Ok(());
                }
                if request.version != VERSION
                    || !matches!(request.operation.as_str(), "status" | "status/progress/1")
                {
                    return error("unsupported request");
                }
                // Re-read current policy on every operation, including this same connection.
                // This decision is the operation's authorization point. Status has no side effects.
                let framed = request.operation == "status/progress/1";
                progress_while(&mut send, framed, self.authorize(peer.id())).await??;
                let reply = StatusReply {
                    version: VERSION,
                    node: self.id.to_string(),
                    subject: peer.id().to_string(),
                    operation: "status".into(),
                };
                let bytes = serde_json::to_vec(&reply)?;
                if framed {
                    send.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
                }
                send.write_all(&bytes).await?;
                send.finish()?;
                if send.stopped().await?.is_some() {
                    return error("reply stopped by peer");
                }
                Result::Ok(())
            })
            .await??;
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusRequest {
    version: u32,
    operation: String,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusReply {
    pub version: u32,
    pub node: String,
    pub subject: String,
    pub operation: String,
}

fn verified_status(bytes: &[u8], node: DeviceId, subject: DeviceId) -> Result<StatusReply> {
    let reply: StatusReply = serde_json::from_slice(bytes)?;
    if reply.version != VERSION
        || reply.node != node.to_string()
        || reply.subject != subject.to_string()
        || reply.operation != "status"
    {
        return error("reply identity or version mismatch");
    }
    Ok(reply)
}

pub struct PeerClient {
    host: PeerHost,
    connection: std::sync::Mutex<Arc<khor_network::p2p::OpenedConnection>>,
    closed: std::sync::atomic::AtomicBool,
}
impl PeerClient {
    fn current(&self) -> Arc<khor_network::p2p::OpenedConnection> {
        self.connection
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    pub fn failure_context(&self) -> Option<khor_network::p2p::RecoverySnapshot> {
        self.current().recovery_snapshot()
    }
    pub fn diagnostics(&self) -> khor_network::p2p::TransportInfo {
        self.current().diagnostics()
    }
    pub fn route_evidence(&self) -> khor_network::p2p::RouteEvidence {
        self.current().route_evidence()
    }
    pub fn transport(&self) -> khor_network::p2p::TransportInfo {
        self.current().transport()
    }
    async fn allowed(&self, peer: DeviceId) -> Result<()> {
        if self.closed.load(std::sync::atomic::Ordering::Acquire) {
            return error("status client closed");
        }
        self.host.authorize(peer).await
    }
    async fn read_operation(&self, operation: &str, limit: usize) -> Result<Vec<u8>> {
        let deadline = tokio::time::Instant::now() + REQUEST;
        tokio::time::timeout_at(deadline, async {
            let original = self.current();
            let peer = original.remote_id();
            self.allowed(peer).await?;
            let framed = original.automatic_recovery()
                && original.alpn() == khor_network::p2p::STATUS_PROGRESS_ALPN;
            let bytes = serde_json::to_vec(&StatusRequest {
                version: VERSION,
                operation: if framed {
                    format!("{operation}/progress/1")
                } else {
                    operation.into()
                },
            })?;
            let first = original
                .exchange_until(&bytes, limit, deadline, framed, framed, || {
                    self.allowed(peer)
                })
                .await?;
            let bytes = match first {
                khor_network::p2p::Exchange::Reply(bytes) => bytes,
                khor_network::p2p::Exchange::Unresponsive => {
                    self.allowed(peer).await?;
                    let next = Arc::new(original.redial_until(deadline).await?);
                    self.allowed(peer).await?;
                    let current = {
                        let mut current = self.connection.lock().unwrap_or_else(|e| e.into_inner());
                        if self.closed.load(std::sync::atomic::Ordering::Acquire) {
                            next.close(0u32.into(), b"client closed");
                            return error("status client closed");
                        }
                        if Arc::ptr_eq(&current, &original) {
                            *current = next;
                        } else {
                            next.close(0u32.into(), b"another recovery already committed");
                        }
                        current.clone()
                    };
                    let framed = current.alpn() == khor_network::p2p::STATUS_PROGRESS_ALPN;
                    let bytes = serde_json::to_vec(&StatusRequest {
                        version: VERSION,
                        operation: if framed {
                            format!("{operation}/progress/1")
                        } else {
                            operation.into()
                        },
                    })?;
                    match current
                        .exchange_until(&bytes, limit, deadline, false, framed, || {
                            self.allowed(peer)
                        })
                        .await?
                    {
                        khor_network::p2p::Exchange::Reply(bytes) => bytes,
                        khor_network::p2p::Exchange::Unresponsive => {
                            return error("status recovery exhausted");
                        }
                    }
                }
            };
            self.allowed(peer).await?;
            Ok(bytes)
        })
        .await?
    }
    pub async fn status(&self) -> Result<StatusReply> {
        let peer = self.current().remote_id();
        let bytes = self.read_operation("status", MAX_FRAME).await?;
        verified_status(&bytes, peer, self.host.id)
    }
    pub fn close(&self) {
        self.closed
            .store(true, std::sync::atomic::Ordering::Release);
        self.current().close(0u32.into(), b"finished");
    }
}

/// Progress belongs to the same business stream. It never extends a deadline.
/// At most 25 four-byte empty frames (100 bytes), and only for slow operations.
async fn progress_while<T>(
    send: &mut khor_network::p2p::SendStream,
    enabled: bool,
    operation: impl Future<Output = T>,
) -> Result<T> {
    if !enabled {
        return Ok(operation.await);
    }
    tokio::pin!(operation);
    let mut ticks = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_millis(200),
        Duration::from_millis(200),
    );
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut count = 0;
    loop {
        tokio::select! {biased;
            value=&mut operation=>return Ok(value),
            _=ticks.tick(),if count<25=>{send.write_all(&[0;4]).await?;count+=1;}
        }
    }
}
