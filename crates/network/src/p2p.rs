//! Explicit-IP, authenticated iroh transport. No public discovery, relays or port mapping.
mod store;
use iroh::{
    Endpoint, EndpointAddr, RelayMode, SecretKey,
    address_lookup::memory::MemoryLookup,
    endpoint::{QuicTransportConfig, presets},
};
pub use iroh::{
    EndpointId as DeviceId,
    endpoint::{Connection, Incoming, RecvStream, SendStream},
};
use std::{
    net::SocketAddr,
    ops::Deref,
    sync::{Arc, Weak},
    time::Duration,
};
pub use store::{Identity, PrivateStore};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};

use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
};

pub const SHARING_ALPN: &[u8] = b"khor/sharing/1";
pub const TERMINAL_ALPN: &[u8] = b"khor/terminal/1";
pub const ALPN: &[u8] = b"khor/status/1";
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
    pub isolated: bool,
    pub local_addresses: Vec<SocketAddr>,
}

pub struct OpenedConnection {
    connection: Connection,
    // Keep this generation alive while a caller still uses its connection.
    _owner: Option<Arc<Outbound>>,
    transport: TransportInfo,
}
impl Deref for OpenedConnection {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.connection
    }
}
impl OpenedConnection {
    pub fn transport(&self) -> TransportInfo {
        self.transport.clone()
    }
}

#[derive(Default)]
struct DeviceState {
    address: Option<SocketAddr>,
    changed: bool,
    isolated: Option<Arc<Outbound>>,
}
type DeviceGate = Arc<Mutex<DeviceState>>;
struct Outbound {
    endpoint: Endpoint,
    permit: Option<OwnedSemaphorePermit>,
}
impl Drop for Outbound {
    fn drop(&mut self) {
        // Closing endpoints retain their slot until bounded shutdown completes.
        let endpoint = self.endpoint.clone();
        let permit = self.permit.take();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _permit = permit;
                let _ = tokio::time::timeout(WITHIN, endpoint.close()).await;
            });
        }
    }
}

pub struct DirectEndpoint {
    endpoint: Endpoint,
    hints: MemoryLookup,
    devices: std::sync::Mutex<BTreeMap<DeviceId, DeviceGate>>,
    closed: AtomicBool,
    isolation_slots: Arc<Semaphore>,
    isolated: std::sync::Mutex<Vec<Weak<Outbound>>>,
}
impl DirectEndpoint {
    pub async fn bind(identity: &Identity, bind: SocketAddr) -> Result<Self> {
        let hints = MemoryLookup::default();
        let endpoint = build(identity.key(), bind, hints.clone(), true).await?;
        Ok(Self {
            endpoint,
            hints,
            devices: Default::default(),
            closed: AtomicBool::new(false),
            isolation_slots: Arc::new(Semaphore::new(4)),
            isolated: Default::default(),
        })
    }
    pub async fn bind_terminal(identity: &Identity, bind: SocketAddr) -> Result<Self> {
        let endpoint = Self::bind(identity, bind).await?;
        endpoint
            .endpoint
            .set_alpns(vec![ALPN.to_vec(), TERMINAL_ALPN.to_vec()]);
        Ok(endpoint)
    }
    pub async fn bind_sharing(identity: &Identity, bind: SocketAddr) -> Result<Self> {
        let endpoint = Self::bind(identity, bind).await?;
        endpoint.endpoint.set_alpns(vec![
            ALPN.to_vec(),
            TERMINAL_ALPN.to_vec(),
            SHARING_ALPN.to_vec(),
        ]);
        Ok(endpoint)
    }
    pub async fn connect_sharing(
        &self,
        peer: DeviceId,
        address: SocketAddr,
    ) -> Result<OpenedConnection> {
        self.connect_for(peer, address, SHARING_ALPN).await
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
        self.connect_for(peer, address, ALPN).await
    }
    pub async fn connect_terminal(
        &self,
        peer: DeviceId,
        address: SocketAddr,
    ) -> Result<OpenedConnection> {
        self.connect_for(peer, address, TERMINAL_ALPN).await
    }
    async fn connect_for(
        &self,
        peer: DeviceId,
        address: SocketAddr,
        alpn: &'static [u8],
    ) -> Result<OpenedConnection> {
        if address.port() == 0 || !unicast(address) {
            return error("invalid peer IP hint");
        }
        tokio::time::timeout(WITHIN, async {
            // Only this device's dials serialize. Another slow peer cannot consume
            // a healthy device's setup budget or replace its cached generation.
            let device = {
                let mut devices = self
                    .devices
                    .lock()
                    .map_err(|_| "device registry poisoned")?;
                if !devices.contains_key(&peer) && devices.len() == 128 {
                    return error("device dial capacity reached");
                }
                devices
                    .entry(peer)
                    .or_insert_with(|| Arc::new(Mutex::new(DeviceState::default())))
                    .clone()
            };
            let mut generation = device.lock().await;
            if self.closed.load(Ordering::Acquire) || self.endpoint.is_closed() {
                return error("endpoint closed");
            }
            if generation.address != Some(address) {
                generation.changed = generation.address.is_some();
                generation.address = Some(address);
                generation.isolated.take(); // A live Client keeps its own lease.
            }
            let hint = EndpointAddr::new(peer).with_ip_addr(address);
            self.hints.set_endpoint_info(hint.clone());
            let owner = generation.isolated.clone();
            let connection = match &owner {
                Some(owner) => owner.endpoint.connect(hint.clone(), alpn).await,
                None => self.endpoint.connect(hint.clone(), alpn).await,
            };
            let (connection, owner) = match connection {
                Ok(connection) => (connection, owner),
                Err(_) if generation.changed && owner.is_none() => {
                    // Public iroh 1.7 cannot clear the stale initial route per dial.
                    // One clean outbound carrier, before any authenticated connection
                    // or application request, avoids racing a different identity at X.
                    let (connection, owner) = self.isolate_for(hint, alpn).await?;
                    generation.isolated = Some(owner.clone());
                    (connection, Some(owner))
                }
                Err(error) => return Err(error.into()),
            };
            if self.closed.load(Ordering::Acquire) {
                connection.close(1u32.into(), b"endpoint closed");
                return error("endpoint closed");
            }
            if connection.remote_id() != peer {
                return error("unexpected authenticated peer");
            }
            let transport = TransportInfo {
                isolated: owner.is_some(),
                local_addresses: owner
                    .as_ref()
                    .map_or_else(|| self.addresses(), |owner| owner.endpoint.bound_sockets()),
            };
            Ok(OpenedConnection {
                connection,
                _owner: owner,
                transport,
            })
        })
        .await?
    }
    #[cfg(test)]
    async fn isolate(&self, hint: EndpointAddr) -> Result<(Connection, Arc<Outbound>)> {
        self.isolate_for(hint, ALPN).await
    }
    async fn isolate_for(
        &self,
        hint: EndpointAddr,
        alpn: &'static [u8],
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
        let mut bind = self.addresses().first().copied().ok_or("endpoint closed")?;
        bind.set_port(0);
        let hints = MemoryLookup::default();
        hints.set_endpoint_info(hint.clone());
        let endpoint = build(self.endpoint.secret_key().clone(), bind, hints, false).await?;
        let owner = Arc::new(Outbound {
            endpoint,
            permit: Some(permit),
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
        let connection = owner.endpoint.connect(hint, alpn).await?;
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

async fn build(
    key: SecretKey,
    bind: SocketAddr,
    hints: MemoryLookup,
    accept: bool,
) -> Result<Endpoint> {
    if !unicast(bind) {
        return error("bind an explicit unicast IP; wildcard bindings are not supported in P2.1");
    }
    let transport = QuicTransportConfig::builder()
        .max_concurrent_bidi_streams(8u32.into())
        .max_concurrent_uni_streams(0u32.into())
        .stream_receive_window(4096u32.into())
        .receive_window(32768u32.into())
        .build();
    Ok(Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .alpns(if accept {
            vec![ALPN.to_vec()]
        } else {
            Vec::new()
        })
        .relay_mode(RelayMode::Disabled)
        .address_lookup(hints)
        .clear_ip_transports()
        .bind_addr(bind)?
        .transport_config(transport)
        .bind()
        .await?)
}
fn unicast(address: SocketAddr) -> bool {
    !address.ip().is_unspecified()
        && !address.ip().is_multicast()
        && !matches!(address.ip(), std::net::IpAddr::V4(ip) if ip.is_broadcast())
}

#[cfg(test)]
mod tests {
    use super::*;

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
                    address: Some(*hint.ip_addrs().next().unwrap()),
                    changed: true,
                    isolated: Some(owner.clone()),
                })),
            );
            clients.push(Some(OpenedConnection {
                connection,
                _owner: Some(owner),
                transport: TransportInfo {
                    isolated: true,
                    local_addresses: Vec::new(),
                },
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
