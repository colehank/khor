//! Standard HTTP CONNECT upgrade. No public listener, proxy environment, or DNS fallback.
use super::*;
use hyper::body::Body as _;
use std::future::Future;
use tokio::{net::TcpStream, sync::oneshot};

pub(super) type Forward = Pin<Box<dyn Future<Output = Result<()>> + Send>>;
pub(super) type Upgrade = Arc<std::sync::Mutex<Option<oneshot::Sender<Forward>>>>;

fn header<'a>(request: &'a Request<Incoming>, name: &str) -> Result<&'a str> {
    if request.headers().get_all(name).iter().count() != 1 {
        return error("missing or duplicate CONNECT binding");
    }
    Ok(request
        .headers()
        .get(name)
        .ok_or("missing CONNECT binding")?
        .to_str()?)
}

impl PeerHost {
    pub(super) async fn connect_http(
        &self,
        executor: DeviceId,
        mut request: Request<Incoming>,
        upgrade: Upgrade,
    ) -> Result<Response<Body>> {
        self.authorize(executor).await?;
        if request.method() != hyper::Method::CONNECT
            || request.body().size_hint().upper() != Some(0)
            || header(&request, "x-khor-operation")? != "connect"
        {
            return error("invalid CONNECT operation");
        }
        let actor: DeviceId = header(&request, "x-khor-actor")?.parse()?;
        let selected = ExitInfo {
            node: self.id.to_string(),
            resource: header(&request, "x-khor-resource")?.into(),
            generation: header(&request, "x-khor-generation")?.into(),
            target: request
                .uri()
                .authority()
                .ok_or("CONNECT needs an authority")?
                .as_str()
                .parse()?,
        };
        if request.uri().scheme().is_some() || request.uri().path_and_query().is_some() {
            return error("CONNECT must use authority form");
        }
        let host = self.clone();
        let check = selected.clone();
        let (ticket, flow) = self
            .routing_blocking(move || host.reserve_exit(executor, actor, &check))
            .await?;
        if (request.headers().contains_key("x-khor-browser")
            || request.headers().contains_key("x-khor-browser-scope"))
            && (header(&request, "x-khor-browser")? != "1"
                || actor != executor
                || header(&request, "x-khor-browser-scope")? != browser::fingerprint(&ticket)?)
        {
            return error("original browser exit authority changed");
        }
        let permit = self
            .routing_flows
            .clone()
            .try_acquire_owned()
            .map_err(|_| "exit flow capacity")?;
        let tcp = tokio::time::timeout(REQUEST, TcpStream::connect(selected.target)).await??;
        let host = self.clone();
        let check = selected.clone();
        let current = self
            .routing_blocking(move || host.exit_ticket(executor, actor, &check))
            .await?;
        if current != ticket {
            return error("exit authority changed while connecting");
        }
        flow.check()?;
        let on_upgrade = hyper::upgrade::on(&mut request);
        let host = self.clone();
        let forward = Box::pin(async move {
            let _permit = permit;
            let upgraded = on_upgrade.await?;
            let parts = upgraded
                .downcast::<TokioIo<QuicIo>>()
                .map_err(|_| "CONNECT original native IO unavailable")?;
            let native = flow.attach(parts.io.into_inner(), parts.read_buf)?;
            let mut tunnel = Metered::new(native);
            let mut tcp = Metered::new(flow.fence(tcp));
            let copying = tokio::io::copy_bidirectional_with_sizes(
                &mut tunnel,
                &mut tcp,
                16 * 1024,
                16 * 1024,
            );
            tokio::pin!(copying);
            let deadline = tokio::time::sleep(Duration::from_secs(30));
            tokio::pin!(deadline);
            loop {
                tokio::select! {
                    result = &mut copying => { result?; return Ok(()); },
                    _ = &mut deadline => return error("fixed exit lifetime reached"),
                    _ = tokio::time::sleep(Duration::from_millis(100)) => {
                        let host = host.clone(); let selected = selected.clone();
                        let current = host.clone().routing_blocking(move || host.exit_ticket(executor,actor,&selected)).await?;
                        if current != ticket { return error("delegated exit revoked"); }
                    }
                }
            }
        });
        upgrade
            .lock()
            .map_err(|_| "upgrade poisoned")?
            .take()
            .ok_or("duplicate upgrade")?
            .send(forward)
            .map_err(|_| "upgrade receiver closed")?;
        Ok(response(StatusCode::OK, vec![]))
    }

    pub(super) async fn execute_fetch(&self, actor: DeviceId, request: Fetch) -> Result<Outcome> {
        self.execute_fetch_checked(actor, request, None).await
    }
    #[cfg(feature = "tasks")]
    pub(super) async fn execute_task_fetch(
        &self,
        actor: DeviceId,
        request: Fetch,
        ticket: (policy::Route, policy::Access),
    ) -> Result<Outcome> {
        self.execute_fetch_checked(actor, request, Some(ticket))
            .await
    }
    async fn execute_fetch_checked(
        &self,
        actor: DeviceId,
        request: Fetch,
        expected: Option<(policy::Route, policy::Access)>,
    ) -> Result<Outcome> {
        request.validate()?;
        let host = self.clone();
        let original = request.clone();
        let ticket = self
            .routing_blocking(move || {
                host.route_ticket(actor, &original.route.resource, &original.route.generation)
            })
            .await?;
        if ticket.0.info != request.route {
            return error("selected execution or exit changed");
        }
        if expected
            .as_ref()
            .is_some_and(|expected| *expected != ticket)
        {
            return error("original task authority changed");
        }
        let permit = self
            .routing_flows
            .clone()
            .try_acquire_owned()
            .map_err(|_| "execution flow capacity")?;
        let host = self.clone();
        let original = request.clone();
        let (_, fresh) = match self
            .routing_blocking(move || host.reserve_fetch(actor, &original))
            .await
        {
            Ok(value) => value,
            _ => return Ok(request.outcome(actor, "unknown")),
        };
        if !fresh {
            let host = self.clone();
            let original = request.clone();
            return Ok(self
                .routing_blocking(move || host.fetch_receipt(actor, &original))
                .await
                .unwrap_or_else(|_| request.outcome(actor, "unknown")));
        }
        // From here on every failure is unknown; no business request is retried.
        let result = self.fetch_once(actor, &request, &ticket).await;
        let _permit = permit;
        match result {
            Ok(result) => {
                let host = self.clone();
                let original = request.clone();
                match self
                    .routing_blocking(move || {
                        host.complete_fetch(actor, &original, result, &ticket)
                    })
                    .await
                {
                    Ok(outcome) => Ok(outcome),
                    _ => Ok(request.outcome(actor, "unknown")),
                }
            }
            Err(_) => Ok(request.outcome(actor, "unknown")),
        }
    }

    async fn fetch_once(
        &self,
        actor: DeviceId,
        request: &Fetch,
        expected: &(policy::Route, policy::Access),
    ) -> Result<HttpResult> {
        let host = self.clone();
        let original = request.clone();
        let ticket = self
            .routing_blocking(move || {
                host.route_ticket(actor, &original.route.resource, &original.route.generation)
            })
            .await?;
        if ticket.0.info != request.route || ticket != *expected {
            return error("original route changed");
        }
        let endpoint = self
            .routing_endpoint
            .as_ref()
            .ok_or("routing endpoint unavailable")?;
        let provider: DeviceId = request.route.exit.node.parse()?;
        self.authorize(provider).await?;
        let connection = endpoint
            .connect_routing_address(provider, ticket.0.address.parse()?)
            .await?;
        let _connection = ScopedConnection((*connection).clone());
        let (send, recv) = connection.open_bi().await?;
        let (mut sender, driver) =
            hyper::client::conn::http1::handshake(TokioIo::new(QuicIo { recv, send })).await?;
        let _driver = ScopedTask(tokio::spawn(driver.with_upgrades()));
        let connect = Request::builder()
            .method(hyper::Method::CONNECT)
            .uri(request.route.exit.target.to_string())
            .header("host", request.route.exit.target.to_string())
            .header("x-khor-actor", actor.to_string())
            .header("x-khor-operation", "connect")
            .header("x-khor-resource", &request.route.exit.resource)
            .header("x-khor-generation", &request.route.exit.generation)
            .body(Full::new(Bytes::new()))?;
        let mut reply = sender.send_request(connect).await?;
        if reply.status() != StatusCode::OK {
            return error("explicit delegated exit denied");
        }
        let upgraded = hyper::upgrade::on(&mut reply).await?;
        let (mut sender, driver) = hyper::client::conn::http1::handshake(upgraded).await?;
        let _http_driver = ScopedTask(tokio::spawn(driver));
        let host = self.clone();
        let original = request.clone();
        if self
            .routing_blocking(move || {
                host.route_ticket(actor, &original.route.resource, &original.route.generation)
            })
            .await?
            != ticket
        {
            return error("execution authority changed");
        }
        let get = Request::get(&request.path)
            .header("host", request.route.exit.target.to_string())
            .header("connection", "close")
            .body(Full::new(Bytes::new()))?;
        let response = async {
            let reply = sender.send_request(get).await?;
            let status = reply.status().as_u16();
            let bytes = Limited::new(reply.into_body(), 32 * 1024)
                .collect()
                .await?
                .to_bytes()
                .to_vec();
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(HttpResult { status, bytes })
        };
        tokio::pin!(response);
        loop {
            tokio::select! {
                result = &mut response => {
                    let result = result?;
                    let host = self.clone(); let original = request.clone();
                    if self.routing_blocking(move || host.route_ticket(actor,&original.route.resource,&original.route.generation)).await? != ticket { return error("execution authority changed"); }
                    return Ok(result);
                },
                _ = tokio::time::sleep(Duration::from_millis(100)) => {
                    connection.check_policy()?;
                    self.authorize(provider).await?;
                    let host = self.clone(); let original = request.clone();
                    if self.routing_blocking(move || host.route_ticket(actor,&original.route.resource,&original.route.generation)).await? != ticket { return error("execution route revoked"); }
                }
            }
        }
    }
}

/// Hard read budgets in each direction, in addition to lifetime/concurrency limits.
struct Metered<T> {
    inner: T,
    remaining: usize,
}
impl<T> Metered<T> {
    fn new(inner: T) -> Self {
        Self {
            inner,
            remaining: 1024 * 1024,
        }
    }
}
impl<T: AsyncRead + Unpin> AsyncRead for Metered<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        if self.remaining == 0 {
            return Poll::Ready(Err(std::io::Error::other("exit byte limit")));
        }
        let limit = self.remaining.min(buf.remaining());
        let mut limited = ReadBuf::new(&mut buf.initialize_unfilled()[..limit]);
        let result = Pin::new(&mut self.inner).poll_read(cx, &mut limited);
        let count = limited.filled().len();
        self.remaining -= count;
        buf.advance(count);
        result
    }
}
impl<T: AsyncWrite + Unpin> AsyncWrite for Metered<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
