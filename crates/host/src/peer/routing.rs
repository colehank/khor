//! Explicit execution on the authenticated device. HTTP is carried by native QUIC.
pub(crate) mod discovery;
use super::*;
use bytes::Bytes;
pub use discovery::{WorkspaceEntry, WorkspaceList, WorkspaceListing};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Request, Response, StatusCode, body::Incoming, service::service_fn};
use hyper_util::rt::TokioIo;
use std::{
    convert::Infallible,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
#[cfg(unix)]
pub(super) mod exit_admin;
pub(super) mod exit_fence;
#[cfg(all(test, unix))]
mod lifetime_tests;
mod policy;
pub use policy::{ExitInfo, RouteInfo};
/// Local management capability, never evidence that a revocation reached its peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitAdministrationStatus {
    NotOwner,
    Bound,
    Serving,
    Stopped,
    Unavailable,
}

mod binary;
mod browser;
mod diagnostic;
#[cfg(unix)]
pub use browser::{BrowserAdmin, BrowserChoice, BrowserChoices, BrowserLease, BrowserOpen};
pub use browser::{
    BrowserBinding, BrowserProxy, BrowserStream, ProxyCredentials, ProxyEvent, ProxyState,
};
pub use diagnostic::{BrowserStage, BrowserTiming};
mod journal;
mod selected_terminal;
#[cfg(feature = "tasks")]
pub mod tasks;
mod tunnel;
mod zed;
mod zed_client;
pub use journal::{Fetch, HttpResult, Outcome};
pub use selected_terminal::{SelectedTerminal, SuspendedTerminal};
pub(crate) use zed::ZedRegistry;
pub use zed::{
    ZED_WORKSPACE_VERSION, ZedWorkspaceDiff, ZedWorkspaceDiffReply, ZedWorkspaceDocument,
    ZedWorkspaceOpen, ZedWorkspaceRelease, ZedWorkspaceSave,
};
pub use zed_client::RoutingZedWorkspace;

// Vec<u8> JSON needs at most four bytes per byte, plus bounded identity metadata.
const BODY: usize = 32 * 1024 * 4 + 8192;
type Body = Full<Bytes>;
struct ScopedTask<T>(tokio::task::JoinHandle<T>);
impl<T> Drop for ScopedTask<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}
struct ScopedConnection(khor_network::p2p::Connection);
impl Drop for ScopedConnection {
    fn drop(&mut self) {
        self.0.close(0u32.into(), b"routing finished");
    }
}

struct QuicIo {
    recv: khor_network::p2p::RecvStream,
    send: khor_network::p2p::SendStream,
}
impl AsyncRead for QuicIo {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.recv).poll_read(cx, buf)
    }
}
impl AsyncWrite for QuicIo {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        AsyncWrite::poll_write(Pin::new(&mut self.send), cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.send).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.send).poll_shutdown(cx)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileRead {
    pub resource: String,
    pub generation: String,
    pub offset: u64,
    pub revision: Option<String>,
}

fn response(status: StatusCode, bytes: Vec<u8>) -> Response<Body> {
    Response::builder()
        .status(status)
        .body(Full::new(Bytes::from(bytes)))
        .expect("valid fixed HTTP status")
}

impl PeerHost {
    /// Explicit owner execution. Does not start another gateway or obtain remote rights.
    pub async fn local_fetch(
        &self,
        endpoint: Arc<DirectEndpoint>,
        request: Fetch,
        receipt: bool,
    ) -> Result<Outcome> {
        if request.route.node != self.id.to_string() {
            return error("local execution requires the selected local identity");
        }
        let mut host = self.clone();
        host.attach_local_routing(endpoint)?;
        if receipt {
            let actor = host.id;
            self.routing_blocking(move || host.fetch_receipt(actor, &request))
                .await
        } else {
            host.execute_fetch(host.id, request).await
        }
    }
    async fn routing_blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let permit = self
            .routing_checks
            .clone()
            .try_acquire_owned()
            .map_err(|_| "routing policy capacity")?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            work()
        })
        .await?
    }
    pub fn with_routing(mut self, endpoint: Arc<DirectEndpoint>) -> Result<Self> {
        if endpoint.id() != self.id || !endpoint.policy_matches(&self.network) {
            return error("routing endpoint identity or policy mismatch");
        }
        self.routing_endpoint = Some(endpoint);
        self.start_routing_service()?;
        Ok(self)
    }

    async fn route_http(
        &self,
        peer: DeviceId,
        request: Request<Incoming>,
        upgrade: tunnel::Upgrade,
        _bulk: Arc<tokio::sync::Notify>,
    ) -> Result<Response<Body>> {
        #[cfg(feature = "tasks")]
        if matches!(request.uri().path(), "/tasks" | "/tasks/effect") {
            return self.task_http(peer, request, _bulk).await;
        }
        self.authorize(peer).await?;
        if request.method() == hyper::Method::CONNECT {
            return self.connect_http(peer, request, upgrade).await;
        }
        let compact = match request.headers().get("x-khor-binary-encoding") {
            None => false,
            Some(value)
                if value == "base64"
                    && request
                        .headers()
                        .get_all("x-khor-binary-encoding")
                        .iter()
                        .count()
                        == 1 =>
            {
                true
            }
            _ => return error("unsupported binary encoding"),
        };
        if request.method() != hyper::Method::POST || request.uri().query().is_some() {
            return error("unsupported routing operation");
        }
        let path = request.uri().path().to_owned();
        let body_limit = if path.starts_with("/zed/workspace/") {
            zed::MAX_CONTENT + 16 * 1024
        } else {
            8192
        };
        let bytes = Limited::new(request.into_body(), body_limit)
            .collect()
            .await?
            .to_bytes();
        if path == "/browser/permit" {
            let selected: ExitInfo = serde_json::from_slice(&bytes)?;
            return Ok(response(
                StatusCode::OK,
                self.browser_permit(peer, selected).await?,
            ));
        }
        if path == "/routes" {
            let host = self.clone();
            let routes = self
                .routing_blocking(move || host.execution_routes(peer))
                .await?;
            return Ok(response(StatusCode::OK, serde_json::to_vec(&routes)?));
        }
        if path == "/zed/workspace/list" {
            let request: WorkspaceList = serde_json::from_slice(&bytes)?;
            let host = self.clone();
            let reply = self
                .routing_blocking(move || host.workspace_list(peer, request))
                .await?;
            return Ok(response(StatusCode::OK, serde_json::to_vec(&reply)?));
        }
        if path == "/zed/workspace/open"
            || path == "/zed/workspace/save"
            || path == "/zed/workspace/diff"
            || path == "/zed/workspace/check"
            || path == "/zed/workspace/release"
        {
            let reply = match path.as_str() {
                "/zed/workspace/open" => {
                    let request: ZedWorkspaceOpen = serde_json::from_slice(&bytes)?;
                    let host = self.clone();
                    let reply = self
                        .routing_blocking(move || host.zed_open(peer, request))
                        .await?;
                    serde_json::to_vec(&reply)?
                }
                "/zed/workspace/save" => {
                    let request: ZedWorkspaceSave = serde_json::from_slice(&bytes)?;
                    let host = self.clone();
                    let reply = self
                        .routing_blocking(move || host.zed_save(peer, request))
                        .await?;
                    serde_json::to_vec(&reply)?
                }
                "/zed/workspace/diff" => {
                    let request: ZedWorkspaceDiff = serde_json::from_slice(&bytes)?;
                    let host = self.clone();
                    let reply = self
                        .routing_blocking(move || host.zed_diff(peer, request))
                        .await?;
                    serde_json::to_vec(&reply)?
                }
                "/zed/workspace/check" => {
                    let request: ZedWorkspaceDiff = serde_json::from_slice(&bytes)?;
                    let host = self.clone();
                    self.routing_blocking(move || host.zed_check(peer, request))
                        .await?;
                    Vec::new()
                }
                "/zed/workspace/release" => {
                    let request: ZedWorkspaceRelease = serde_json::from_slice(&bytes)?;
                    let host = self.clone();
                    self.routing_blocking(move || host.zed_release(peer, request))
                        .await?;
                    Vec::new()
                }
                _ => unreachable!("Zed workspace route matched above"),
            };
            return Ok(response(StatusCode::OK, reply));
        }
        if path == "/fetch" || path == "/receipt" {
            let request: Fetch = serde_json::from_slice(&bytes)?;
            let outcome = if path == "/fetch" {
                self.execute_fetch(peer, request).await?
            } else {
                let host = self.clone();
                self.routing_blocking(move || host.fetch_receipt(peer, &request))
                    .await?
            };
            let outcome = if self.authorize(peer).await.is_err() {
                Fetch {
                    route: outcome.route.clone(),
                    request: outcome.request,
                    path: "/".into(),
                }
                .outcome(peer, "unknown")
            } else {
                outcome
            };
            return Ok(response(
                StatusCode::OK,
                if compact {
                    binary::encode_outcome(&outcome)?
                } else {
                    serde_json::to_vec(&outcome)?
                },
            ));
        }
        if path != "/file/read" {
            return error("unsupported routing operation");
        }
        let request: FileRead = serde_json::from_slice(&bytes)?;
        let host = self.clone();
        let permit = self
            .routing_files
            .clone()
            .try_acquire_owned()
            .map_err(|_| "file read capacity")?;
        let chunk = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            host.read_selected_file(
                peer,
                &request.resource,
                &request.generation,
                request.offset,
                request.revision.as_deref(),
            )
        })
        .await??;
        self.authorize(peer).await?;
        Ok(response(
            StatusCode::OK,
            if compact {
                binary::encode_file(&chunk)?
            } else {
                serde_json::to_vec(&chunk)?
            },
        ))
    }

    /// Same bounded HTTP adapter for each native QUIC stream.
    pub(super) async fn routing_http_io<I>(&self, peer: DeviceId, io: I)
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let host = self.clone();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let upgrade = Arc::new(std::sync::Mutex::new(Some(sender)));
        let bulk = Arc::new(tokio::sync::Notify::new());
        let upload = bulk.clone();
        let start = tokio::time::Instant::now();
        let service = service_fn(move |request| {
            let host = host.clone();
            let upgrade = upgrade.clone();
            let upload = upload.clone();
            async move {
                // Erase the business future as well as fixing its allocation:
                // Hyper's Send proof must not recursively expand the concrete
                // route/CONNECT stack for each feature combination.
                let business: Pin<
                    Box<dyn std::future::Future<Output = Result<Response<Body>>> + Send + '_>,
                > = Box::pin(host.route_http(peer, request, upgrade, upload));
                let reply = match business.await {
                    Ok(reply) => reply,
                    Err(_) => response(StatusCode::FORBIDDEN, br#"{"state":"denied"}"#.to_vec()),
                };
                Ok::<_, Infallible>(reply)
            }
        });
        let complete = {
            let http = hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .half_close(true)
                .max_buf_size(8192)
                .max_headers(16)
                .serve_connection(TokioIo::new(io), service)
                .with_upgrades();
            tokio::pin!(http);
            // Only the exact authorized effect receiver can send this signal.
            // All other requests retain the original total five-second cutoff.
            let control = tokio::time::sleep_until(start + REQUEST);
            tokio::pin!(control);
            tokio::select! {
                biased;
                result=&mut http=>result.is_ok(),
                _=bulk.notified()=>matches!(tokio::time::timeout_at(start+Duration::from_secs(25),&mut http).await,Ok(Ok(()))),
                _=&mut control=>false,
            }
        };
        if complete && let Ok(forward) = receiver.await {
            let _ = tokio::time::timeout(Duration::from_secs(30), forward).await;
        }
    }

    pub(super) async fn serve_routing_connection(
        &self,
        connection: &khor_network::p2p::Connection,
        peer: DeviceId,
    ) -> Result<()> {
        if self.routing_endpoint.is_none() {
            return error("routing is not enabled");
        }
        self.authorize(peer).await?;
        // Each authenticated connection owns its document leases. The global
        // admission limit remains shared across all peers and connections.
        let mut session = self.clone();
        session.zed_workspaces = Arc::default();
        let mut jobs = tokio::task::JoinSet::new();
        loop {
            // Bound retained task handles as well as active global permits.
            // Reap even when the next stream is refused or arrives immediately.
            while jobs.try_join_next().is_some() {}
            let incoming = tokio::time::timeout(IDLE, connection.accept_bi());
            tokio::pin!(incoming);
            let (send, recv) = loop {
                tokio::select! {
                    _ = jobs.join_next(), if !jobs.is_empty() => {},
                    accepted = &mut incoming => break accepted??,
                }
            };
            // Completed jobs must not reset this same original idle deadline.
            while jobs.try_join_next().is_some() {}
            if jobs.len() >= ROUTING_IO {
                continue;
            }
            let Ok(permit) = self.routing_io.clone().try_acquire_owned() else {
                continue;
            };
            self.network.check_connection(connection)?;
            let host = session.clone();
            jobs.spawn(async move {
                let _permit = permit;
                host.routing_http_io(peer, QuicIo { recv, send }).await;
            });
            while jobs.try_join_next().is_some() {}
        }
    }

    pub async fn routing_connect_address(
        &self,
        endpoint: &DirectEndpoint,
        peer: DeviceId,
        address: Address,
    ) -> Result<RoutingClient> {
        if endpoint.id() != self.id || !endpoint.policy_matches(&self.network) {
            return error("routing endpoint identity or policy mismatch");
        }
        self.authorize(peer).await?;
        let connection =
            tokio::time::timeout(REQUEST, endpoint.connect_routing_address(peer, address))
                .await??;
        Ok(RoutingClient {
            host: self.clone(),
            connection,
            selection: None,
            file_revision: None,
        })
    }
}

pub struct RoutingClient {
    host: PeerHost,
    connection: khor_network::p2p::OpenedConnection,
    selection: Option<khor_workbench::routing::Selection>,
    file_revision: Option<String>,
}
impl Drop for RoutingClient {
    fn drop(&mut self) {
        self.close();
    }
}
impl RoutingClient {
    pub async fn routes(&self) -> Result<Vec<RouteInfo>> {
        let bytes = self.request("/routes", vec![]).await?;
        let routes: Vec<RouteInfo> = serde_json::from_slice(&bytes)?;
        let mut seen = BTreeSet::new();
        if routes.len() > 16
            || routes.iter().any(|r| {
                !policy::valid_route(r)
                    || r.node != self.connection.remote_id().to_string()
                    || !seen.insert(&r.resource)
            })
        {
            return error("invalid execution routes");
        }
        Ok(routes)
    }
    /// Open a file in a registered execution-device Zed workspace. The
    /// returned lease is required for subsequent save/diff/release calls.
    pub async fn zed_open(&self, request: ZedWorkspaceOpen) -> Result<ZedWorkspaceDocument> {
        if request.version != ZED_WORKSPACE_VERSION
            || request.node != self.connection.remote_id().to_string()
        {
            return error("invalid Zed workspace open target");
        }
        let bytes = self
            .request("/zed/workspace/open", serde_json::to_vec(&request)?)
            .await?;
        let reply: ZedWorkspaceDocument = serde_json::from_slice(&bytes)?;
        validate_zed_document(
            &reply,
            &request.node,
            &request.resource,
            &request.generation,
            None,
        )?;
        Ok(reply)
    }
    /// Save through the execution-device workspace. The server performs the
    /// revision check immediately before writing and returns its confirmation.
    pub async fn zed_save(&self, request: ZedWorkspaceSave) -> Result<ZedWorkspaceDocument> {
        if request.version != ZED_WORKSPACE_VERSION
            || request.node != self.connection.remote_id().to_string()
            || request.expected_revision.is_empty()
            || request.lease.is_empty()
        {
            return error("invalid Zed workspace save request");
        }
        let bytes = self
            .request("/zed/workspace/save", serde_json::to_vec(&request)?)
            .await?;
        let reply: ZedWorkspaceDocument = serde_json::from_slice(&bytes)?;
        validate_zed_document(
            &reply,
            &request.node,
            &request.resource,
            &request.generation,
            Some(&request.lease),
        )?;
        if reply.content != request.content {
            return error("Zed workspace save confirmation mismatch");
        }
        Ok(reply)
    }
    /// Compute Git diff in the execution-device repository.
    pub async fn zed_diff(&self, request: ZedWorkspaceDiff) -> Result<ZedWorkspaceDiffReply> {
        if request.version != ZED_WORKSPACE_VERSION
            || request.node != self.connection.remote_id().to_string()
            || request.lease.is_empty()
        {
            return error("invalid Zed workspace diff request");
        }
        let bytes = self
            .request("/zed/workspace/diff", serde_json::to_vec(&request)?)
            .await?;
        let reply: ZedWorkspaceDiffReply = serde_json::from_slice(&bytes)?;
        if reply.version != ZED_WORKSPACE_VERSION
            || reply.node != request.node
            || reply.resource != request.resource
            || reply.generation != request.generation
            || reply.patch.len() > zed::MAX_CONTENT
        {
            return error("invalid Zed workspace diff reply");
        }
        Ok(reply)
    }
    /// Await explicit owner confirmation of lease release. The server also
    /// drops outstanding leases when the authenticated connection ends.
    pub async fn zed_release(&self, request: ZedWorkspaceRelease) -> Result<()> {
        if request.version != ZED_WORKSPACE_VERSION
            || request.node != self.connection.remote_id().to_string()
            || request.lease.is_empty()
        {
            return error("invalid Zed workspace release request");
        }
        self.request("/zed/workspace/release", serde_json::to_vec(&request)?)
            .await
            .map(|_| ())
    }
    pub async fn fetch(&mut self, request: Fetch, receipt: bool) -> Result<Outcome> {
        request.validate()?;
        let target = |node: String, resource: String, generation: String, capability: &str| {
            khor_workbench::routing::Target {
                scope: khor_resource_graph::Scope {
                    node,
                    resource,
                    capability: capability.into(),
                },
                generation,
            }
        };
        let selection = khor_workbench::routing::Selection::new(
            self.host.id.to_string(),
            target(
                request.route.node.clone(),
                request.route.resource.clone(),
                request.route.generation.clone(),
                "http_get",
            ),
            Some(target(
                request.route.exit.node.clone(),
                request.route.exit.resource.clone(),
                request.route.exit.generation.clone(),
                "connect",
            )),
        )
        .ok_or("invalid routing selection")?;
        self.restore_selection(selection)?;
        let outcome = self.outcome_exchange(&request, receipt).await?;
        if !receipt
            && outcome.state == "unknown"
            && let Ok(confirmed) = self.outcome_exchange(&request, true).await
            && confirmed.state == "complete"
        {
            return Ok(confirmed);
        }
        Ok(outcome)
    }
    async fn outcome_exchange(&self, request: &Fetch, receipt: bool) -> Result<Outcome> {
        let reply = self
            .request(
                if receipt { "/receipt" } else { "/fetch" },
                serde_json::to_vec(&request)?,
            )
            .await;
        let bytes = match reply {
            Ok(bytes) => bytes,
            Err(error) => {
                if error.downcast_ref::<Denied>().is_some() {
                    return Ok(request.outcome(self.host.id, "denied"));
                }
                return Ok(request.outcome(self.host.id, "unknown"));
            }
        };
        let outcome: Outcome = match binary::decode_outcome(&bytes) {
            Ok(outcome) => outcome,
            Err(_) => return Ok(request.outcome(self.host.id, "unknown")),
        };
        if outcome.actor != self.host.id.to_string()
            || outcome.route != request.route
            || outcome.request != request.request
            || !matches!(
                outcome.state.as_str(),
                "unknown" | "complete" | "retired" | "not_observed"
            )
            || (outcome.state == "complete") != outcome.response.is_some()
            || outcome
                .response
                .as_ref()
                .is_some_and(|r| r.bytes.len() > 32 * 1024 || !(100..=599).contains(&r.status))
        {
            return Ok(request.outcome(self.host.id, "unknown"));
        }
        Ok(outcome)
    }
    pub fn selection(&self) -> Option<&khor_workbench::routing::Selection> {
        self.selection.as_ref()
    }
    /// Restore only the same authenticated accessor and target after reconnecting.
    pub fn restore_selection(
        &mut self,
        selection: khor_workbench::routing::Selection,
    ) -> Result<()> {
        if selection.actor != self.host.id.to_string()
            || selection.execution.scope.node != self.connection.remote_id().to_string()
        {
            return error("reconnected identity does not match original selection");
        }
        if self.selection.as_ref().is_some_and(|old| *old != selection) {
            return error("selection already pinned");
        }
        self.selection = Some(selection);
        Ok(())
    }
    pub async fn file(&mut self, request: FileRead) -> Result<catalog::sources::FileChunk> {
        let target = khor_workbench::routing::Target {
            scope: khor_resource_graph::Scope {
                node: self.connection.remote_id().to_string(),
                resource: request.resource.clone(),
                capability: "read".into(),
            },
            generation: request.generation.clone(),
        };
        let selection =
            khor_workbench::routing::Selection::new(self.host.id.to_string(), target, None)
                .ok_or("invalid file selection")?;
        self.restore_selection(selection)?;
        let expected_revision = request
            .revision
            .clone()
            .or_else(|| self.file_revision.clone());
        if request
            .revision
            .as_ref()
            .zip(self.file_revision.as_ref())
            .is_some_and(|(a, b)| a != b)
        {
            return error("selected file revision changed");
        }
        let request = FileRead {
            revision: expected_revision.clone(),
            ..request
        };
        let resource = request.resource.clone();
        let generation = request.generation.clone();
        let offset = request.offset;
        let reply = self
            .request("/file/read", serde_json::to_vec(&request)?)
            .await?;
        let chunk = binary::decode_file(&reply)?;
        if chunk.node != self.connection.remote_id().to_string()
            || chunk.resource != resource
            || chunk.generation != generation
            || chunk.offset != offset
            || chunk.bytes.len() > 16 * 1024
            || chunk.offset > chunk.length
            || chunk.bytes.len() as u64 > chunk.length - chunk.offset
            || chunk.eof != (chunk.offset + chunk.bytes.len() as u64 == chunk.length)
            || (!chunk.eof && chunk.bytes.is_empty())
            || chunk.revision.is_empty()
            || chunk.revision.len() > 192
            || expected_revision
                .as_ref()
                .is_some_and(|r| *r != chunk.revision)
        {
            return error("file reply does not match selection");
        }
        self.file_revision = Some(chunk.revision.clone());
        Ok(chunk)
    }

    async fn request(&self, path: &str, bytes: Vec<u8>) -> Result<Vec<u8>> {
        tokio::time::timeout(REQUEST, async {
            self.connection.check_policy()?;
            self.host.authorize(self.connection.remote_id()).await?;
            let mut timing = BrowserTiming::new(BrowserStage::RoutingSlot);
            let _permit = self.host.routing_io.clone().acquire_owned().await?;
            timing.step(BrowserStage::OpenStream);
            let (send, recv) = self.connection.open_bi().await?;
            let (mut sender, driver) =
                hyper::client::conn::http1::handshake(TokioIo::new(QuicIo { recv, send })).await?;
            let _driver = ScopedTask(tokio::spawn(driver));
            async {
                let request = Request::post(path)
                    .header("x-khor-binary-encoding", "base64")
                    .header("host", self.connection.remote_id().to_string())
                    .header("connection", "close")
                    .body(Full::new(Bytes::from(bytes)))?;
                timing.step(BrowserStage::RoutingReply);
                let reply = sender.send_request(request).await?;
                if path == "/file/read" && reply.status() == StatusCode::FORBIDDEN {
                    self.connection.check_policy()?;
                    self.host.authorize(self.connection.remote_id()).await?;
                    return Err(
                        Box::new(FileReadDenied) as Box<dyn std::error::Error + Send + Sync>
                    );
                }
                if reply.status() != StatusCode::OK {
                    return Err(Box::new(Denied) as Box<dyn std::error::Error + Send + Sync>);
                }
                let bytes = Limited::new(reply.into_body(), BODY)
                    .collect()
                    .await?
                    .to_bytes();
                self.connection.check_policy()?;
                self.host.authorize(self.connection.remote_id()).await?;
                timing.complete();
                Ok(bytes.to_vec())
            }
            .await
        })
        .await?
    }
    pub fn close(&self) {
        self.connection.close(0u32.into(), b"finished");
    }
}

fn validate_zed_document(
    reply: &ZedWorkspaceDocument,
    node: &str,
    resource: &str,
    generation: &str,
    lease: Option<&str>,
) -> Result<()> {
    if reply.version != ZED_WORKSPACE_VERSION
        || reply.node != node
        || reply.resource != resource
        || reply.generation != generation
        || !khor_protocol::valid_id(&reply.lease)
        || lease.is_some_and(|expected| expected != reply.lease)
        || reply.revision.is_empty()
        || reply.content.len() > zed::MAX_CONTENT
    {
        return error("invalid Zed workspace document reply");
    }
    Ok(())
}

/// The authenticated executor refused this file operation. The service
/// deliberately does not disclose whether a file or a grant exists. This
/// status does not imply revocation of a separate terminal capability.
#[derive(Debug)]
pub struct FileReadDenied;
impl std::fmt::Display for FileReadDenied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "selected file read denied")
    }
}
impl std::error::Error for FileReadDenied {}

#[derive(Debug)]
struct Denied;
impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "selected operation denied")
    }
}
impl std::error::Error for Denied {}
