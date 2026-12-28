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
    ) -> Result<Self> {
        #[cfg(feature = "peer-relay")]
        if let Some(value) = _plan {
            return Ok(Self::Fallback(Box::new(client.with_single_peer_fallback(
                _endpoint,
                serde_json::from_value(value)?,
            )?)));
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
    pub async fn keep_alive(&mut self) -> Result<bool> {
        match self {
            Self::Native(c) => c.keep_alive().await,
            #[cfg(feature = "peer-relay")]
            Self::Fallback(c) => c.keep_alive().await,
        }
    }
    pub async fn act(&mut self, action: Action, foreground: bool) -> Result<Reply> {
        match self {
            Self::Native(c) => {
                if foreground {
                    c.act_foreground(action).await
                } else {
                    c.act(action).await
                }
            }
            #[cfg(feature = "peer-relay")]
            Self::Fallback(c) => c.act_foreground(action).await,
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
