//! A pinned, explicitly granted fixed exit. No listeners, WebView or second Endpoint.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(unix)]
mod admin;
#[cfg(unix)]
pub use admin::{BrowserAdmin, BrowserLease, BrowserOpen};
#[cfg(unix)]
mod choices;
#[cfg(unix)]
pub use choices::{BrowserChoice, BrowserChoices};
mod proxy;
pub use proxy::{BrowserProxy, ProxyCredentials, ProxyEvent, ProxyState};

const VERSION: &str = "x-khor-browser";
const SCOPE: &str = "x-khor-browser-scope";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Permit {
    version: u32,
    scope: String,
}
fn valid_scope(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub(super) fn fingerprint(ticket: &str) -> Result<String> {
    Ok(khor_protocol::digest(&serde_json::to_vec(&(
        "browser-connect-v1",
        ticket,
    ))?))
}
/// A current authorization snapshot for correlation, never a bearer credential.
#[derive(Clone)]
pub struct BrowserBinding {
    host: PeerHost,
    exit: ExitInfo,
    hint: Address,
    admission: String,
    scope: String,
}
/// Dropping the view's stream cancels its driver, monitor and this connection only.
pub struct BrowserStream {
    io: TokioIo<hyper::upgrade::Upgraded>,
    revoked: Arc<AtomicBool>,
    _connection: ScopedConnection,
    _owner: khor_network::p2p::OpenedConnection,
    _driver: ScopedTask<std::result::Result<(), hyper::Error>>,
    _monitor: ScopedTask<()>,
    _permit: tokio::sync::OwnedSemaphorePermit,
}
impl BrowserStream {
    /// The accessor could no longer confirm its original policy. This is not
    /// proof that the provider withdrew a grant or that a request did not run.
    pub fn access_blocked(&self) -> bool {
        self.revoked.load(Ordering::Acquire)
    }
}
impl AsyncRead for BrowserStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.access_blocked() {
            return Poll::Ready(Err(std::io::ErrorKind::PermissionDenied.into()));
        }
        Pin::new(&mut self.io).poll_read(cx, buf)
    }
}
impl AsyncWrite for BrowserStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        if self.access_blocked() {
            return Poll::Ready(Err(std::io::ErrorKind::PermissionDenied.into()));
        }
        Pin::new(&mut self.io).poll_write(cx, bytes)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}
impl PeerHost {
    async fn browser_admission(&self, peer: DeviceId) -> Result<String> {
        let host = self.clone();
        self.routing_blocking(move || host.admission(peer)).await
    }
    /// Uses the already attached identity Endpoint. The selected provider may not be self.
    pub async fn prepare_browser_exit(
        &self,
        exit: ExitInfo,
        hint: Address,
    ) -> Result<BrowserBinding> {
        if !policy::valid_exit(&exit) || exit.node == self.id.to_string() {
            return error("invalid independent browser exit");
        }
        let mut timing = BrowserTiming::new(BrowserStage::Permit);
        let peer: DeviceId = exit.node.parse()?;
        timing.step(BrowserStage::Authorize);
        self.authorize(peer).await?;
        timing.step(BrowserStage::Admission);
        let admission = self.browser_admission(peer).await?;
        let endpoint = self
            .routing_endpoint
            .as_ref()
            .ok_or("browser needs an existing routing Endpoint")?;
        timing.step(BrowserStage::Dial);
        let client = self.routing_connect_address(endpoint, peer, hint).await?;
        timing.step(BrowserStage::PermitReply);
        // This read-only request does not dial the published TCP destination.
        let bytes = client
            .request("/browser/permit", serde_json::to_vec(&exit)?)
            .await?;
        let permit: Permit = serde_json::from_slice(&bytes)?;
        if permit.version != 1
            || !valid_scope(&permit.scope)
            || self.browser_admission(peer).await? != admission
        {
            return error("browser authority changed or unsupported");
        }
        timing.complete();
        Ok(BrowserBinding {
            host: self.clone(),
            exit,
            hint,
            admission,
            scope: permit.scope,
        })
    }
    pub(super) async fn browser_permit(
        &self,
        peer: DeviceId,
        selected: ExitInfo,
    ) -> Result<Vec<u8>> {
        if !policy::valid_exit(&selected) || selected.node != self.id.to_string() {
            return error("invalid browser exit binding");
        }
        let host = self.clone();
        let scope = self
            .routing_blocking(move || fingerprint(&host.exit_ticket(peer, peer, &selected)?))
            .await?;
        self.authorize(peer).await?;
        Ok(serde_json::to_vec(&Permit { version: 1, scope })?)
    }
}
impl BrowserBinding {
    fn check_authority(&self, authority: &str) -> Result<()> {
        let parsed = authority.parse::<hyper::http::uri::Authority>()?;
        if authority.len() > 512
            || !authority.is_ascii()
            || authority.contains('@')
            || parsed.host().is_empty()
            || parsed.port_u16() != Some(self.exit.target.port())
        {
            return error("invalid browser origin authority");
        }
        Ok(())
    }
    #[cfg(unix)]
    fn origin_scope(&self, authority: &str) -> Result<String> {
        self.check_authority(authority)?;
        Ok(khor_protocol::digest(
            format!(
                "browser-origin-v1:{}:{}",
                self.selection_scope(),
                authority.to_ascii_lowercase()
            )
            .as_bytes(),
        ))
    }
    fn selection_scope(&self) -> String {
        khor_protocol::digest(
            format!("browser-selection-v1:{}:{}", self.scope, self.admission).as_bytes(),
        )
    }
    pub fn exit(&self) -> &ExitInfo {
        &self.exit
    }
    pub fn page_exit(&self) -> khor_workbench::browser::Exit {
        khor_workbench::browser::Exit::Borrowed {
            target: khor_workbench::routing::Target::new(
                self.exit.node.clone(),
                self.exit.resource.clone(),
                "connect".into(),
                self.exit.generation.clone(),
            ),
            scope: self.selection_scope(),
        }
    }
    async fn current(&self) -> Result<DeviceId> {
        let peer: DeviceId = self.exit.node.parse()?;
        if self.host.browser_admission(peer).await? != self.admission {
            return error("original browser pairing no longer current");
        }
        Ok(peer)
    }
    /// Each caller explicitly starts a new connection; application bytes are never replayed.
    pub async fn connect(&self) -> Result<BrowserStream> {
        tokio::time::timeout(REQUEST, async {
            let mut timing = BrowserTiming::new(BrowserStage::ProxyConnect);
            let peer = self.current().await?;
            self.host.authorize(peer).await?;
            let permit = self
                .host
                .routing_flows
                .clone()
                .try_acquire_owned()
                .map_err(|_| "browser flow capacity")?;
            let endpoint = self
                .host
                .routing_endpoint
                .as_ref()
                .ok_or("browser routing Endpoint unavailable")?;
            timing.step(BrowserStage::Dial);
            let connection = endpoint.connect_routing_address(peer, self.hint).await?;
            timing.step(BrowserStage::OpenStream);
            let guard = ScopedConnection((*connection).clone());
            let (send, recv) = connection.open_bi().await?;
            let (mut sender, driver) =
                hyper::client::conn::http1::handshake(TokioIo::new(QuicIo { send, recv })).await?;
            let driver = ScopedTask(tokio::spawn(driver.with_upgrades()));
            let connect = Request::builder()
                .method(hyper::Method::CONNECT)
                .uri(self.exit.target.to_string())
                .header("host", self.exit.target.to_string())
                .header("x-khor-actor", self.host.id.to_string())
                .header("x-khor-operation", "connect")
                .header("x-khor-resource", &self.exit.resource)
                .header("x-khor-generation", &self.exit.generation)
                .header(VERSION, "1")
                .header(SCOPE, &self.scope)
                .body(Full::new(Bytes::new()))?;
            timing.step(BrowserStage::ConnectReply);
            let mut reply = sender.send_request(connect).await?;
            timing.complete();
            if reply.status() != StatusCode::OK {
                return error("browser exit denied or authority changed");
            }
            let upgraded = hyper::upgrade::on(&mut reply).await?;
            connection.check_policy()?;
            self.host.authorize(peer).await?;
            self.current().await?;
            let raw = (*connection).clone();
            let monitor_connection = raw.clone();
            let host = self.host.clone();
            let admission = self.admission.clone();
            let revoked = Arc::new(AtomicBool::new(false));
            let observe = revoked.clone();
            let monitor = ScopedTask(tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    if host.network.check_connection(&monitor_connection).is_err()
                        || host.authorize(peer).await.is_err()
                        || host
                            .browser_admission(peer)
                            .await
                            .map_or(true, |now| now != admission)
                    {
                        observe.store(true, Ordering::Release);
                        monitor_connection.close(1u32.into(), b"browser authority changed");
                        return;
                    }
                    if monitor_connection.close_reason().is_some() {
                        return;
                    }
                }
            }));
            Ok(BrowserStream {
                io: TokioIo::new(upgraded),
                revoked,
                _connection: guard,
                _owner: connection,
                _driver: driver,
                _monitor: monitor,
                _permit: permit,
            })
        })
        .await?
    }
}
