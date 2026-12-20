//! A per-view authenticated loopback HTTP CONNECT adapter. No environment proxy or DNS.
use super::*;
use base64::Engine;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{oneshot, watch},
};

#[derive(Serialize, Deserialize)]
pub struct ProxyCredentials {
    pub address: SocketAddr,
    pub authority: String,
    pub username: String,
    pub password: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyEvent {
    Listening,
    Connected,
    Closed,
    TimedOut,
    AccessBlocked,
    Unconfirmed,
}
/// Observed flows, not a promise of current provider reachability or authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyState {
    pub active: u8,
    pub last: ProxyEvent,
}
struct ActiveFlow {
    state: watch::Sender<ProxyState>,
    outcome: ProxyEvent,
}
impl ActiveFlow {
    fn new(state: watch::Sender<ProxyState>) -> Self {
        state.send_modify(|s| {
            s.active += 1;
            s.last = ProxyEvent::Connected;
        });
        Self {
            state,
            outcome: ProxyEvent::Unconfirmed,
        }
    }
}
impl Drop for ActiveFlow {
    fn drop(&mut self) {
        self.state.send_modify(|s| {
            s.active -= 1;
            s.last = self.outcome;
        });
    }
}
/// Owned by one view; credentials are not URLs, argv, logs or persistent records.
pub struct BrowserProxy {
    credentials: ProxyCredentials,
    state: watch::Receiver<ProxyState>,
    alive: Arc<AtomicBool>,
    server: Option<tokio::task::JoinHandle<()>>,
    stop: Option<oneshot::Sender<()>>,
}
impl Drop for BrowserProxy {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}
impl BrowserProxy {
    pub async fn close(mut self) {
        self.alive.store(false, Ordering::Release);
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(server) = self.server.take() {
            let _ = server.await;
        }
    }

    pub fn credentials(&self) -> &ProxyCredentials {
        &self.credentials
    }
    pub fn state(&self) -> ProxyState {
        *self.state.borrow()
    }
    pub fn observe(&self) -> watch::Receiver<ProxyState> {
        self.state.clone()
    }
}
impl BrowserBinding {
    pub async fn proxy(&self) -> Result<BrowserProxy> {
        self.proxy_for_authority(self.exit.target.to_string()).await
    }
    /// An explicit view origin mapped to the already granted IP:port. Never resolves DNS.
    pub async fn proxy_for_authority(&self, authority: String) -> Result<BrowserProxy> {
        let parsed = authority.parse::<hyper::http::uri::Authority>()?;
        if authority.len() > 512
            || !authority.is_ascii()
            || authority.contains('@')
            || parsed.host().is_empty()
            || parsed.port_u16() != Some(self.exit.target.port())
        {
            return error("invalid browser origin authority");
        }
        self.current().await?;
        let quota = self
            .host
            .browser_views
            .clone()
            .try_acquire_owned()
            .map_err(|_| "browser view capacity")?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let credentials = ProxyCredentials {
            address: listener.local_addr()?,
            authority: authority.clone(),
            username: "khor-browser".into(),
            password: khor_protocol::token()?,
        };
        let secret = base64::engine::general_purpose::STANDARD
            .encode(format!("{}:{}", credentials.username, credentials.password));
        let (state, receiver) = watch::channel(ProxyState {
            active: 0,
            last: ProxyEvent::Listening,
        });
        let alive = Arc::new(AtomicBool::new(true));
        let live = alive.clone();
        let binding = self.clone();
        let (stop, done) = oneshot::channel();
        let server = tokio::spawn(async move {
            let _quota = quota;
            tokio::pin!(done);
            let slots = Arc::new(Semaphore::new(8));
            let mut jobs = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    biased;
                    _=&mut done=>break,
                    _=jobs.join_next(),if !jobs.is_empty()=>{},
                    accepted=listener.accept()=>{
                        let Ok((stream,_))=accepted else {break;};
                        let Ok(permit)=slots.clone().try_acquire_owned() else {continue;};
                        let binding=binding.clone();let authority=authority.clone();let secret=secret.clone();let state=state.clone();let alive=live.clone();
                        jobs.spawn(async move {let _permit=permit;serve(stream,binding,authority,secret,state,alive).await;});
                    },
                }
            }
            jobs.abort_all();
            while jobs.join_next().await.is_some() {}
        });
        Ok(BrowserProxy {
            credentials,
            state: receiver,
            alive,
            server: Some(server),
            stop: Some(stop),
        })
    }
}
fn authenticated(request: &Request<Incoming>, secret: &str) -> bool {
    if request
        .headers()
        .get_all("proxy-authorization")
        .iter()
        .count()
        != 1
    {
        return false;
    }
    request
        .headers()
        .get("proxy-authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .is_some_and(|(scheme, value)| scheme.eq_ignore_ascii_case("basic") && value == secret)
}
fn denied() -> Response<Body> {
    let mut reply = response(StatusCode::PROXY_AUTHENTICATION_REQUIRED, vec![]);
    reply.headers_mut().insert(
        "proxy-authenticate",
        hyper::header::HeaderValue::from_static("Basic realm=\"Khor browser view\""),
    );
    reply
}
async fn serve(
    stream: TcpStream,
    binding: BrowserBinding,
    authority: String,
    secret: String,
    state: watch::Sender<ProxyState>,
    alive: Arc<AtomicBool>,
) {
    type Forward = Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>>;
    let (sender, receiver) = oneshot::channel::<Forward>();
    let forward = Arc::new(std::sync::Mutex::new(Some(sender)));
    let service = service_fn(move |mut request: Request<Incoming>| {
        let binding = binding.clone();
        let secret = secret.clone();
        let authority = authority.clone();
        let state = state.clone();
        let alive = alive.clone();
        let forward = forward.clone();
        async move {
            let reply = async {
                if !alive.load(Ordering::Acquire) {
                    return Ok(response(StatusCode::GONE, vec![]));
                }
                if !authenticated(&request, &secret) {
                    return Ok(denied());
                }
                use hyper::body::Body as _;
                if request.method() != hyper::Method::CONNECT
                    || request.body().size_hint().upper() != Some(0)
                    || request.uri().scheme().is_some()
                    || request.uri().path_and_query().is_some()
                    || request
                        .uri()
                        .authority()
                        .is_none_or(|value| !value.as_str().eq_ignore_ascii_case(&authority))
                {
                    return Ok(response(StatusCode::FORBIDDEN, vec![]));
                }
                // Keep Hyper's Send proof from expanding the concrete native
                // dial stack again through every server/upgrade wrapper (MSRV 1.95).
                let connecting: Pin<
                    Box<dyn std::future::Future<Output = Result<BrowserStream>> + Send + '_>,
                > = Box::pin(binding.connect());
                let mut remote = match connecting.await {
                    Ok(remote) => remote,
                    Err(_) => {
                        state.send_modify(|s| s.last = ProxyEvent::Unconfirmed);
                        return Ok(response(StatusCode::BAD_GATEWAY, vec![]));
                    }
                };
                if !alive.load(Ordering::Acquire) {
                    return Ok(response(StatusCode::GONE, vec![]));
                }
                let upgraded = hyper::upgrade::on(&mut request);
                let copying: Forward = Box::pin(async move {
                    let mut client = TokioIo::new(upgraded.await?);
                    let mut active = ActiveFlow::new(state);
                    let result = tokio::time::timeout(
                        Duration::from_secs(30),
                        tokio::io::copy_bidirectional_with_sizes(
                            &mut client,
                            &mut remote,
                            16 * 1024,
                            16 * 1024,
                        ),
                    )
                    .await;
                    active.outcome = if remote.access_blocked() {
                        ProxyEvent::AccessBlocked
                    } else {
                        match result {
                            Ok(Ok(_)) => ProxyEvent::Closed,
                            Ok(Err(_)) => ProxyEvent::Unconfirmed,
                            Err(_) => ProxyEvent::TimedOut,
                        }
                    };
                    match result {
                        Ok(result) => {
                            result?;
                        }
                        Err(_) => return error("browser stream absolute deadline"),
                    }
                    Ok(())
                });
                forward
                    .lock()
                    .map_err(|_| "proxy upgrade poisoned")?
                    .take()
                    .ok_or("duplicate proxy upgrade")?
                    .send(copying)
                    .map_err(|_| "proxy upgrade cancelled")?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(response(StatusCode::OK, vec![]))
            }
            .await
            .unwrap_or_else(|_| response(StatusCode::BAD_GATEWAY, vec![]));
            Ok::<_, Infallible>(reply)
        }
    });
    let complete = {
        let http = hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .half_close(true)
            .max_buf_size(8192)
            .max_headers(16)
            .serve_connection(TokioIo::new(stream), service)
            .with_upgrades();
        matches!(tokio::time::timeout(REQUEST, http).await, Ok(Ok(())))
    };
    if complete && let Ok(copying) = receiver.await {
        let _ = copying.await;
    }
}
