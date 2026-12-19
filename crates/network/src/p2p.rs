//! Explicit-IP, authenticated iroh transport. No public discovery, relays or port mapping.
mod store;
use iroh::{
    Endpoint, EndpointAddr, RelayMode,
    address_lookup::memory::MemoryLookup,
    endpoint::{QuicTransportConfig, presets},
};
pub use iroh::{
    EndpointId as DeviceId,
    endpoint::{Connection, Incoming, RecvStream, SendStream},
};
use std::{net::SocketAddr, time::Duration};
pub use store::{Identity, PrivateStore};

pub const ALPN: &[u8] = b"khor/status/1";
pub const WITHIN: Duration = Duration::from_secs(5);
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub fn error<T>(message: &str) -> Result<T> {
    Err(std::io::Error::other(message).into())
}

/// Only a fully completed iroh TLS connection can produce this principal.
#[derive(Clone, Copy)]
pub struct VerifiedPeer(DeviceId);
impl VerifiedPeer {
    pub fn of(connection: &Connection) -> Self {
        Self(connection.remote_id())
    }
    pub fn id(self) -> DeviceId {
        self.0
    }
}

pub struct DirectEndpoint {
    endpoint: Endpoint,
    hints: MemoryLookup,
}
impl DirectEndpoint {
    pub async fn bind(identity: &Identity, bind: SocketAddr) -> Result<Self> {
        if !unicast(bind) {
            return error(
                "bind an explicit unicast IP; wildcard bindings are not supported in P2.1",
            );
        }
        let transport = QuicTransportConfig::builder()
            .max_concurrent_bidi_streams(8u32.into())
            .max_concurrent_uni_streams(0u32.into())
            .stream_receive_window(4096u32.into())
            .receive_window(32768u32.into())
            .build();
        let hints = MemoryLookup::default();
        let endpoint = Endpoint::builder(presets::Minimal)
            .secret_key(identity.key())
            .alpns(vec![ALPN.to_vec()])
            .relay_mode(RelayMode::Disabled)
            .address_lookup(hints.clone())
            .clear_ip_transports()
            .bind_addr(bind)?
            .transport_config(transport)
            .bind()
            .await?;
        Ok(Self { endpoint, hints })
    }
    pub fn id(&self) -> DeviceId {
        self.endpoint.id()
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
    pub async fn connect(&self, peer: DeviceId, address: SocketAddr) -> Result<Connection> {
        if address.port() == 0 || !unicast(address) {
            return error("invalid peer IP hint");
        }
        // Upstream in-memory discovery replaces this identity's hint, rather than
        // accumulating stale application hints or inventing a discovery protocol.
        self.hints
            .set_endpoint_info(EndpointAddr::new(peer).with_ip_addr(address));
        let connection = tokio::time::timeout(WITHIN, self.endpoint.connect(peer, ALPN)).await??;
        if connection.remote_id() != peer {
            return error("unexpected authenticated peer");
        }
        Ok(connection)
    }
    pub async fn close(&self) {
        self.endpoint.close().await;
    }
}

fn unicast(address: SocketAddr) -> bool {
    !address.ip().is_unspecified()
        && !address.ip().is_multicast()
        && !matches!(address.ip(), std::net::IpAddr::V4(ip) if ip.is_broadcast())
}
