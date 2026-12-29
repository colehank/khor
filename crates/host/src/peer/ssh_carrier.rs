//! Explicit OpenSSH byte carrier into the existing terminal Gateway. Unix only.
use super::*;
use khor_network::p2p::carrier::{Attachment, CarrierEndpoint};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};
use tokio::io::{AsyncRead, AsyncWrite};
mod admin;
mod client;
pub use client::SshTerminal;
mod openssh;
mod owned;
mod stdio;
mod wire;
pub use admin::Admin;
use owned::Owned;

const LIFETIME: Duration = Duration::from_secs(300);
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub device: String,
    pub session: String,
    pub generation: String,
}
impl Target {
    fn validate(&self) -> Result<DeviceId> {
        let device: DeviceId = self.device.parse()?;
        if device.to_string() != self.device
            || !khor_protocol::valid_id(&self.session)
            || !khor_protocol::valid_id(&self.generation)
        {
            return error("invalid SSH carrier target");
        }
        Ok(device)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    version: u32,
    source: String,
    target: Target,
    within_ms: u64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ready {
    version: u32,
}
pub(super) struct Bound {
    source: DeviceId,
    target: Target,
    pub(super) until: Instant,
    live: Arc<AtomicBool>,
}
struct Active(Arc<AtomicBool>);
impl Drop for Active {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl PeerHost {
    pub fn with_ssh_carrier(mut self) -> Result<Self> {
        if self.terminal.is_none() {
            return error("SSH carrier requires the existing terminal Gateway");
        }
        let directory = admin::prepare_default_directory()?;
        self.ssh_service = Some(Arc::new(Admin::bind(self.clone(), &directory)?));
        Ok(self)
    }
    pub(in crate::peer) fn check_ssh_scope(
        &self,
        peer: DeviceId,
        scope: &terminal::Scope,
    ) -> Result<()> {
        if let Some(bound) = &self.ssh_scope
            && (!bound.live.load(Ordering::Acquire)
                || Instant::now() >= bound.until
                || peer != bound.source
                || scope.session != bound.target.session
                || scope.generation != bound.target.generation)
        {
            return error("SSH terminal scope ended or changed");
        }
        Ok(())
    }
    async fn authorize_ssh_target(&self, source: DeviceId, target: &Target) -> Result<()> {
        if target.validate()? != self.id || source == self.id || self.terminal.is_none() {
            return error("SSH terminal target unavailable");
        }
        self.authorize(source).await?;
        let store = self.store.clone();
        let node = self.id;
        let target = target.clone();
        self.record_io(move || {
            let record: PairRecord = store
                .read_record()?
                .ok_or("SSH terminal authorization unavailable")?;
            record.validate(node)?;
            let granted = record.terminals.iter().any(|grant| {
                grant.subject == source.to_string()
                    && grant.session == target.session
                    && grant.generation == target.generation
            });
            if !record.allows(source) || !granted {
                return error("SSH terminal scope is not granted");
            }
            Ok(())
        })
        .await
    }
    async fn serve_ssh_stream<R, W>(&self, mut reader: R, mut writer: W) -> Result<()>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let setup = Instant::now() + REQUEST;
        let mut owned = None;
        let result = async {
            let hello: Hello =
                tokio::time::timeout_at(setup.into(), wire::read(&mut reader)).await??;
            let source: DeviceId = hello.source.parse()?;
            if hello.version != 1
                || source.to_string() != hello.source
                || hello.within_ms == 0
                || hello.within_ms > LIFETIME.as_millis() as u64
            {
                return error("unsupported SSH carrier admission");
            }
            let until = Instant::now() + Duration::from_millis(hello.within_ms);
            let setup = setup.min(until);
            tokio::time::timeout_at(
                setup.into(),
                self.authorize_ssh_target(source, &hello.target),
            )
            .await??;
            let store = self.store.clone();
            let slot = tokio::time::timeout_at(
                setup.into(),
                self.record_io(move || store.peer_relay_slot()),
            )
            .await??;
            let identity = tokio::time::timeout_at(setup.into(), self.identity()).await??;
            let endpoint = Arc::new(
                tokio::time::timeout_at(setup.into(), CarrierEndpoint::bind_ssh(&identity))
                    .await??,
            );
            owned = Some(Owned::new(endpoint.clone(), slot));
            if endpoint.id() != self.id {
                return error("SSH local identity changed during setup");
            }
            tokio::time::timeout_at(
                setup.into(),
                wire::write(&mut writer, &Ready { version: 1 }),
            )
            .await??;
            owned.as_mut().unwrap().attachment = Some(endpoint.links().attach(
                source,
                None,
                reader,
                writer,
                until.saturating_duration_since(Instant::now()),
            )?);
            let incoming = tokio::time::timeout_at(setup.into(), endpoint.incoming())
                .await?
                .ok_or("SSH carrier ended before TLS")?;
            let connection =
                tokio::time::timeout_at(setup.into(), DirectEndpoint::handshake(incoming))
                    .await??;
            if Instant::now() >= setup {
                return error("SSH setup deadline expired before acceptance");
            }
            if connection.remote_id() != source {
                return error("SSH source TLS identity mismatch");
            }
            let live = Arc::new(AtomicBool::new(true));
            let _active = Active(live.clone());
            let mut host = self.clone().with_network(NetworkConfig::default());
            host.ssh_scope = Some(Arc::new(Bound {
                source,
                target: hello.target,
                until,
                live,
            }));
            let owner = owned.as_mut().unwrap();
            owner.arm(until)?;
            tokio::select! {
                result=host.serve_terminal_connection(&connection,source)=>result,
                _=owner.closed()=>error("SSH carrier IO ended"),
                _=tokio::time::sleep_until(until.into())=>error("SSH carrier lease expired"),
            }
        }
        .await;
        if let Some(owned) = owned {
            let retired = owned.close().await;
            result.and(retired)
        } else {
            result
        }
    }
}

/// The fixed installed service; its destination is the existing private Unix Gateway.
pub async fn stdio() -> Result<()> {
    let (input, output) = stdio::streams()?;
    Admin::stdio(input, output).await
}

/// JSON controllers use the same safe fixed stdin/stdout adapters. No TTY is changed.
pub fn command_stdio() -> Result<(
    impl AsyncRead + Unpin + Send,
    impl AsyncWrite + Unpin + Send,
)> {
    stdio::streams()
}

#[cfg(test)]
mod component;
