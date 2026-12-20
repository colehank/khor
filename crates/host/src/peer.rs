//! Authenticated status and an explicitly authorized gateway to existing local PTYs.
pub use khor_network::p2p::{Address, DeviceId, NetworkConfig, Result};
pub mod catalog;
pub mod routing;
pub mod sharing;
pub mod terminal;
use khor_network::p2p::{DirectEndpoint, Identity, PrivateStore, VerifiedPeer, error};
use khor_trust::PairedDevices;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet, future::Future, net::SocketAddr, path::Path, sync::Arc, time::Duration,
};
use tokio::{sync::Semaphore, task::JoinSet};

const MAX_PEERS: usize = 128;
const CONNECTIONS: usize = 16;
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
}
impl Default for PairRecord {
    fn default() -> Self {
        Self {
            version: VERSION,
            node: String::new(),
            peers: BTreeSet::new(),
            admissions: Default::default(),
            terminals: Vec::new(),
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
    browser_views: Arc<Semaphore>,
    routing_checks: Arc<Semaphore>,
    routing_endpoint: Option<Arc<DirectEndpoint>>,
    routing_epoch: Arc<std::sync::Mutex<Option<String>>>,
    routing_owner: Option<Arc<std::fs::File>>,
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
            routing_io: Arc::new(Semaphore::new(8)),
            routing_files: Arc::new(Semaphore::new(4)),
            routing_flows: Arc::new(Semaphore::new(4)),
            browser_views: Arc::new(Semaphore::new(4)),
            routing_checks: Arc::new(Semaphore::new(4)),
            routing_endpoint: None,
            routing_epoch: Arc::new(std::sync::Mutex::new(None)),
            routing_owner: None,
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
    pub fn set_pair(&self, peer: DeviceId, allow: bool) -> Result<()> {
        if peer == self.id {
            return error("cannot pair this device with itself");
        }
        let record: PairRecord = self.store.read_record()?.unwrap_or_default();
        let sessions: BTreeSet<_> = record
            .terminals
            .iter()
            .filter(|g| g.subject == peer.to_string())
            .map(|g| g.session.clone())
            .collect();
        let _locks: Vec<_> = if allow {
            Vec::new()
        } else {
            sessions
                .iter()
                .map(|s| self.store.session_lock(s))
                .collect::<Result<_>>()?
        };
        self.store.update_record::<PairRecord>(|record| {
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
                record.terminals.retain(|g| g.subject != peer.to_string());
                record.peers.remove(&peer.to_string());
                record.admissions.remove(&peer.to_string());
            }
            record.validate(self.id)
        })
    }
    async fn identity(&self) -> Result<Identity> {
        let store = self.store.clone();
        let permit = self.io.clone().acquire_owned().await?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            store.identity()
        })
        .await?
    }
    async fn authorize(&self, peer: DeviceId) -> Result<()> {
        let store = self.store.clone();
        let node = self.id;
        // A timed-out NFS job keeps its own slot until the real call returns.
        let permit = self.io.clone().acquire_owned().await?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if store.identity()?.id() != node {
                return error("identity changed; restart explicitly");
            }
            let record: PairRecord = store.read_record()?.ok_or("device is not paired")?;
            record.validate(node)?;
            if !record.allows(peer) {
                return error("device is not paired");
            }
            Ok(())
        })
        .await?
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
                connection,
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
        #[cfg(feature = "tasks")]
        self.start_task_admin(&mut tasks)?;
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
        for _ in 0..128 {
            self.network.check_connection(connection)?;
            let (mut send, mut recv) = tokio::time::timeout(IDLE, connection.accept_bi()).await??;
            tokio::time::timeout(REQUEST, async {
                let bytes = recv.read_to_end(MAX_FRAME).await?;
                let request: StatusRequest = serde_json::from_slice(&bytes)?;
                if request.version == VERSION && request.operation == "catalog" {
                    let reply = self.catalog_for(peer.id()).await?;
                    send.write_all(&serde_json::to_vec(&reply)?).await?;
                    send.finish()?;
                    return Result::Ok(());
                }
                if request.version != VERSION || request.operation != "status" {
                    return error("unsupported request");
                }
                // Re-read current policy on every operation, including this same connection.
                // This decision is the operation's authorization point. Status has no side effects.
                self.authorize(peer.id()).await?;
                let reply = StatusReply {
                    version: VERSION,
                    node: self.id.to_string(),
                    subject: peer.id().to_string(),
                    operation: "status".into(),
                };
                send.write_all(&serde_json::to_vec(&reply)?).await?;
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

pub struct PeerClient {
    host: PeerHost,
    connection: khor_network::p2p::OpenedConnection,
}
impl PeerClient {
    pub fn diagnostics(&self) -> khor_network::p2p::TransportInfo {
        self.connection.diagnostics()
    }
    pub fn transport(&self) -> khor_network::p2p::TransportInfo {
        self.connection.transport()
    }
    pub async fn status(&self) -> Result<StatusReply> {
        tokio::time::timeout(REQUEST, async {
            self.connection.check_policy()?;
            let peer = VerifiedPeer::of(&self.connection).id();
            self.host.authorize(peer).await?;
            let (mut send, mut recv) = self.connection.open_bi().await?;
            send.write_all(&serde_json::to_vec(&StatusRequest {
                version: VERSION,
                operation: "status".into(),
            })?)
            .await?;
            send.finish()?;
            let bytes = recv.read_to_end(MAX_FRAME).await?;
            let reply: StatusReply = serde_json::from_slice(&bytes)?;
            if reply.version != VERSION
                || reply.node != peer.to_string()
                || reply.subject != self.host.id.to_string()
                || reply.operation != "status"
            {
                return error("reply identity or version mismatch");
            }
            Ok(reply)
        })
        .await?
    }
    pub fn close(&self) {
        self.connection.close(0u32.into(), b"finished");
    }
}
