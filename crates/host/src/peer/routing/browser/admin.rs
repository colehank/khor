//! Same-user view leases on the existing Host; standard HTTP upgrade, no new Endpoint.
use super::*;
use std::{
    fs::File,
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    sync::oneshot,
};

const UPGRADE: &str = "khor-browser-view-v1";
#[cfg(test)]
mod lifecycle_tests;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserOpen {
    pub exit: ExitInfo,
    pub hint: String,
    pub authority: String,
    /// Required when reconnecting an existing selection; None is an explicit new choice.
    pub original_scope: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ready {
    credentials: ProxyCredentials,
    scope: String,
}
fn socket(path: &Path) -> Result<std::fs::Metadata> {
    let m = std::fs::symlink_metadata(path)?;
    let parent = path.parent().ok_or("browser socket parent missing")?;
    khor_protocol::check_private_dir(parent)?;
    if !m.file_type().is_socket()
        || m.mode() & 0o077 != 0
        || m.uid() != std::fs::symlink_metadata(parent)?.uid()
    {
        return error("invalid private browser socket");
    }
    Ok(m)
}
/// Opt-in listener. Ownership stays held until all local leases are cancelled.
pub struct BrowserAdmin {
    host: PeerHost,
    listener: UnixListener,
    path: PathBuf,
    device: u64,
    inode: u64,
    uid: u32,
    _owner: File,
}
impl Drop for BrowserAdmin {
    fn drop(&mut self) {
        if let Ok(m) = std::fs::symlink_metadata(&self.path)
            && m.dev() == self.device
            && m.ino() == self.inode
        {
            let _ = std::fs::remove_file(&self.path);
        }
        // Unlink our socket before releasing ownership. A fork child can hold
        // this same file description until exec despite CLOEXEC, so merely
        // closing the parent's File can otherwise postpone lock release.
        let _ = self._owner.unlock();
    }
}
impl BrowserAdmin {
    pub fn bind(host: PeerHost, directory: &Path) -> Result<Self> {
        khor_protocol::check_private_dir(directory)?;
        if host.routing_endpoint.is_none() {
            return error("browser needs the existing routing Host");
        }
        let owner = khor_protocol::lock(&directory.join("browser-owner.lock"))?;
        let path = directory.join("browser.sock");
        match std::fs::symlink_metadata(&path) {
            Ok(_) => {
                socket(&path)?;
                std::fs::remove_file(&path)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let listener = std::os::unix::net::UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let m = socket(&path)?;
        Ok(Self {
            host,
            listener: UnixListener::from_std(listener)?,
            path,
            device: m.dev(),
            inode: m.ino(),
            uid: m.uid(),
            _owner: owner,
        })
    }
    /// Drop/cancel ends every lease. The ordinary Host may keep serving other clients.
    pub async fn serve(&self) -> Result<()> {
        let slots = Arc::new(Semaphore::new(4));
        let mut jobs = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                _ = jobs.join_next(), if !jobs.is_empty() => {},
                accepted = self.listener.accept() => {
                    let (stream, _) = accepted?;
                    if stream.peer_cred().map_or(true, |m| m.uid() != self.uid) {
                        continue;
                    }
                    let Ok(permit) = slots.clone().try_acquire_owned() else { continue; };
                    let host = self.host.clone();
                    jobs.spawn(async move {
                        let _permit = permit;
                        serve_lease(host, stream).await;
                    });
                },
            }
        }
    }
}
async fn write_record(io: &mut (impl AsyncWrite + Unpin), value: &impl Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    if bytes.len() > 2048 {
        return error("browser control record too large");
    }
    bytes.push(b'\n');
    io.write_all(&bytes).await?;
    Ok(())
}
async fn read_record(io: &mut (impl AsyncRead + Unpin), bytes: &mut Vec<u8>) -> Result<Vec<u8>> {
    loop {
        let mut one = [0];
        if io.read(&mut one).await? == 0 {
            return error("browser control EOF");
        }
        let byte = one[0];
        if byte == b'\n' {
            return Ok(std::mem::take(bytes));
        }
        if bytes.len() == 2048 {
            return error("browser control record too large");
        }
        bytes.push(byte);
    }
}
async fn watch_states(
    io: impl AsyncRead + AsyncWrite + Unpin,
    mut states: tokio::sync::watch::Receiver<ProxyState>,
) {
    let (mut reader, mut writer) = tokio::io::split(io);
    let mut byte = [0];
    loop {
        tokio::select! {
            biased;
            _ = reader.read(&mut byte) => break,
            changed = states.changed() => {
                if changed.is_err() { break; }
                let state = *states.borrow_and_update();
                tokio::select! {
                    biased;
                    _ = reader.read(&mut byte) => break,
                    result = tokio::time::timeout(REQUEST, write_record(&mut writer, &state)) => {
                        if !matches!(result, Ok(Ok(()))) { break; }
                    },
                }
            },
        }
    }
}
async fn serve_lease(host: PeerHost, stream: UnixStream) {
    type Lease = Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>>;
    let (send, receive) = oneshot::channel::<Lease>();
    let send = Arc::new(std::sync::Mutex::new(Some(send)));
    let service = service_fn(move |mut request: Request<Incoming>| {
        let host = host.clone();
        let send = send.clone();
        async move {
            let reply = async {
                if request.method() != hyper::Method::POST
                    || request.uri().path() != "/browser/lease"
                    || request.uri().query().is_some()
                    || request
                        .headers()
                        .get("upgrade")
                        .is_none_or(|v| v != UPGRADE)
                    || request.headers().get_all("upgrade").iter().count() != 1
                {
                    return error("unsupported browser management request");
                }
                let bytes = Limited::new(request.body_mut(), 8192)
                    .collect()
                    .await?
                    .to_bytes();
                let selected: BrowserOpen = serde_json::from_slice(&bytes)?;
                if selected.hint.len() > 512
                    || selected
                        .original_scope
                        .as_ref()
                        .is_some_and(|s| !valid_scope(s))
                {
                    return error("invalid browser selection");
                }
                // Bound the MSRV Send proof before Hyper adds its server/upgrade wrappers.
                let preparing: Pin<
                    Box<dyn std::future::Future<Output = Result<BrowserBinding>> + Send + '_>,
                > = Box::pin(host.prepare_browser_exit(selected.exit, selected.hint.parse()?));
                let binding = preparing.await?;
                let scope = khor_protocol::digest(
                    format!(
                        "browser-origin-v1:{}:{}",
                        binding.selection_scope(),
                        selected.authority.to_ascii_lowercase()
                    )
                    .as_bytes(),
                );
                if selected
                    .original_scope
                    .as_ref()
                    .is_some_and(|old| old != &scope)
                {
                    return error("original browser selection no longer current");
                }
                let proxy = binding.proxy_for_authority(selected.authority).await?;
                let upgraded = hyper::upgrade::on(&mut request);
                let lease: Lease = Box::pin(async move {
                    let mut io = TokioIo::new(upgraded.await?);
                    tokio::time::timeout(
                        REQUEST,
                        write_record(
                            &mut io,
                            &Ready {
                                credentials: ProxyCredentials {
                                    address: proxy.credentials().address,
                                    authority: proxy.credentials().authority.clone(),
                                    username: proxy.credentials().username.clone(),
                                    password: proxy.credentials().password.clone(),
                                },
                                scope,
                            },
                        ),
                    )
                    .await??;
                    watch_states(io, proxy.observe()).await;
                    proxy.close().await;
                    Ok(())
                });
                send.lock()
                    .map_err(|_| "browser lease poisoned")?
                    .take()
                    .ok_or("duplicate browser lease")?
                    .send(lease)
                    .map_err(|_| "browser lease cancelled")?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(
                    Response::builder()
                        .status(StatusCode::SWITCHING_PROTOCOLS)
                        .header("connection", "upgrade")
                        .header("upgrade", UPGRADE)
                        .body(Full::new(Bytes::new()))?,
                )
            }
            .await
            .unwrap_or_else(|_| response(StatusCode::FORBIDDEN, vec![]));
            Ok::<_, Infallible>(reply)
        }
    });
    let complete = {
        let http = hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .max_buf_size(8192)
            .max_headers(16)
            .serve_connection(TokioIo::new(stream), service)
            .with_upgrades();
        matches!(tokio::time::timeout(REQUEST, http).await, Ok(Ok(())))
    };
    if complete && let Ok(lease) = receive.await {
        let _ = lease.await;
    }
}
/// Native containers hold this private lease; closing it revokes the view's proxy credentials.
pub struct BrowserLease {
    io: TokioIo<hyper::upgrade::Upgraded>,
    ready: Ready,
    pending: Vec<u8>,
    _driver: ScopedTask<std::result::Result<(), hyper::Error>>,
}
impl BrowserLease {
    pub fn credentials(&self) -> &ProxyCredentials {
        &self.ready.credentials
    }
    pub fn scope(&self) -> &str {
        &self.ready.scope
    }
    pub async fn changed(&mut self) -> Result<ProxyState> {
        Ok(serde_json::from_slice(
            &read_record(&mut self.io, &mut self.pending).await?,
        )?)
    }
    pub async fn open(directory: &Path, selected: &BrowserOpen) -> Result<Self> {
        tokio::time::timeout(REQUEST, async {
            khor_protocol::check_private_dir(directory)?;
            let path = directory.join("browser.sock");
            let m = socket(&path)?;
            let stream = UnixStream::connect(&path).await?;
            if stream.peer_cred()?.uid() != m.uid() {
                return error("browser management owner changed");
            }
            let (mut sender, driver) =
                hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
            let driver = ScopedTask(tokio::spawn(driver.with_upgrades()));
            let mut reply = sender
                .send_request(
                    Request::post("/browser/lease")
                        .header("host", "local")
                        .header("connection", "upgrade")
                        .header("upgrade", UPGRADE)
                        .body(Full::new(Bytes::from(serde_json::to_vec(selected)?)))?,
                )
                .await?;
            if reply.status() != StatusCode::SWITCHING_PROTOCOLS
                || reply.headers().get("upgrade").is_none_or(|v| v != UPGRADE)
            {
                return error("browser selection denied or unsupported");
            }
            let mut io = TokioIo::new(hyper::upgrade::on(&mut reply).await?);
            let ready: Ready =
                serde_json::from_slice(&read_record(&mut io, &mut Vec::new()).await?)?;
            if !valid_scope(&ready.scope)
                || ready.credentials.authority != selected.authority
                || ready.credentials.address.ip() != std::net::Ipv4Addr::LOCALHOST
                || ready.credentials.address.port() == 0
                || ready.credentials.username != "khor-browser"
                || ready.credentials.password.len() > 256
                || ready.credentials.password.is_empty()
                || selected
                    .original_scope
                    .as_ref()
                    .is_some_and(|s| s != &ready.scope)
            {
                return error("invalid browser lease reply");
            }
            Ok(Self {
                io,
                ready,
                pending: Vec::new(),
                _driver: driver,
            })
        })
        .await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn cancelled_record_keeps_its_partial_bytes_for_the_next_read() {
        let (mut writer, mut reader) = tokio::io::duplex(64);
        let prefix = b"{\"active\":";
        writer.write_all(prefix).await.unwrap();
        let mut pending = Vec::new();
        {
            let mut first = Box::pin(read_record(&mut reader, &mut pending));
            std::future::poll_fn(|cx| {
                assert!(std::future::Future::poll(first.as_mut(), cx).is_pending());
                Poll::Ready(())
            })
            .await;
        }
        assert_eq!(pending, prefix);
        writer.write_all(b"0,\"last\":\"closed\"}\n").await.unwrap();
        let bytes = read_record(&mut reader, &mut pending).await.unwrap();
        let value: ProxyState = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            value,
            ProxyState {
                active: 0,
                last: ProxyEvent::Closed
            }
        );
        assert!(pending.is_empty());
    }
    #[tokio::test]
    async fn a_half_closed_controller_cancels_a_backpressured_state_write() {
        let (mut client, server) = tokio::io::duplex(1);
        let (state, receiver) = tokio::sync::watch::channel(ProxyState {
            active: 0,
            last: ProxyEvent::Listening,
        });
        let worker = tokio::spawn(watch_states(server, receiver));
        state.send_modify(|s| s.last = ProxyEvent::Connected);
        // Receiving one byte proves a real record write began; the rest cannot
        // fit while this client retains its read end without consuming it.
        assert_eq!(client.read_u8().await.unwrap(), b'{');
        client.shutdown().await.unwrap();
        tokio::time::timeout(REQUEST, worker)
            .await
            .unwrap()
            .unwrap();
    }
}
