//! One owned foreground controller; idle renewal never starts a fallback.
#[cfg(feature = "peer-relay")]
use khor_host::peer::terminal;
use khor_host::peer::{DirectEndpoint, TransportInfo};
use khor_host::peer::{
    Result,
    terminal::{Action, Reply, TerminalClient},
};
use std::sync::Arc;

// Keep the default native controller on the stack. Only the explicitly
// enabled, larger fallback controller allocates an additional owner.
#[allow(clippy::large_enum_variant)]
pub enum Client {
    Native(TerminalClient),
    #[cfg(feature = "peer-relay")]
    Fallback(Box<terminal::FallbackTerminal>),
}
impl Client {
    pub fn new(
        client: TerminalClient,
        _endpoint: Arc<DirectEndpoint>,
        _plan: Option<serde_json::Value>,
        _read_choice: bool,
    ) -> Result<Self> {
        #[cfg(feature = "peer-relay")]
        if let Some(value) = _plan {
            let fallback =
                client.with_single_peer_fallback(_endpoint, serde_json::from_value(value)?)?;
            return Ok(Self::Fallback(Box::new(if _read_choice {
                fallback.with_foreground_read_choice()
            } else {
                fallback
            })));
        }
        Ok(Self::Native(client))
    }
    pub fn diagnostics(&self) -> TransportInfo {
        match self {
            Self::Native(c) => c.diagnostics(),
            #[cfg(feature = "peer-relay")]
            Self::Fallback(c) => c.diagnostics(),
        }
    }
    pub fn route_evidence(&self) -> khor_host::peer::RouteEvidence {
        match self {
            Self::Native(c) => c.route_evidence(),
            #[cfg(feature = "peer-relay")]
            Self::Fallback(c) => c.route_evidence(),
        }
    }
    pub fn failure_context(&self) -> Option<serde_json::Value> {
        match self {
            Self::Native(c) => c.failure_context(),
            #[cfg(feature = "peer-relay")]
            Self::Fallback(c) => c.failure_context(),
        }
    }
    pub fn supports_renewal(&self) -> bool {
        match self {
            Self::Native(c) => c.supports_renewal(),
            #[cfg(feature = "peer-relay")]
            Self::Fallback(c) => c.supports_renewal(),
        }
    }
    pub fn keep_alive_at(&self) -> Option<tokio::time::Instant> {
        match self {
            Self::Native(c) => c.keep_alive_at(),
            #[cfg(feature = "peer-relay")]
            Self::Fallback(c) => c.keep_alive_at(),
        }
    }
    pub async fn keep_alive_with_ack(&mut self, ack: &khor_host::peer::RequestAck) -> Result<bool> {
        match self {
            Self::Native(c) => c.keep_alive_with_ack(ack).await,
            #[cfg(feature = "peer-relay")]
            Self::Fallback(c) => c.keep_alive_with_ack(ack).await,
        }
    }
    pub async fn act_before(
        &mut self,
        action: Action,
        foreground: bool,
        deadline: std::time::Instant,
    ) -> Result<Reply> {
        match self {
            Self::Native(c) => c.act_before(action, foreground, deadline).await,
            #[cfg(feature = "peer-relay")]
            Self::Fallback(c) => c.act_before(action, deadline).await,
        }
    }
    pub async fn close(self) -> Result<()> {
        match self {
            Self::Native(c) => {
                c.close();
                Ok(())
            }
            #[cfg(feature = "peer-relay")]
            Self::Fallback(c) => (*c).close().await,
        }
    }
}
