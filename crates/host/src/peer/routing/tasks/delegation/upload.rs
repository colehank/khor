//! Authorized binary HTTP transfer, separate from fixed control RPC deadlines.
use super::*;
use base64::Engine;
use std::sync::atomic::{AtomicUsize, Ordering};
const HEADER: &str = "x-khor-effect";
const MAX_HEADER: usize = 6144;
const TRANSFER: Duration = Duration::from_secs(20);
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    manifest: Manifest,
    decision: String,
    authority_hint: String,
}
impl Metadata {
    fn validate(&self) -> Result<()> {
        self.manifest.validate()?;
        hint(&self.authority_hint)?;
        if !durable::valid_digest(&self.decision)
            || self.manifest.binding.byte_len > durable::MAX_BODY as u64
        {
            return Err(durable::Error::Invalid.into());
        }
        Ok(())
    }
}
#[cfg(feature = "task-fixture")]
pub(super) struct Admission {
    pub(super) permit: tokio::sync::OwnedSemaphorePermit,
    pub(super) witness: String,
}
struct Progress {
    changed: tokio::sync::Notify,
    last: std::sync::Mutex<tokio::time::Instant>,
    written: AtomicUsize,
    read: AtomicUsize,
    trace: Trace,
}
impl Progress {
    async fn exchange_until<T>(
        &self,
        exchange: impl std::future::Future<Output = Result<T>>,
        total_deadline: tokio::time::Instant,
        idle_deadline: tokio::time::Instant,
    ) -> Result<T> {
        tokio::pin!(exchange);
        let total = tokio::time::sleep_until(total_deadline);
        let idle = tokio::time::sleep_until(idle_deadline);
        tokio::pin!(total, idle);
        loop {
            tokio::select! {
                biased;
                result=&mut exchange=>return result,
                _=&mut total=>return Err(durable::Error::NotReady.into()),
                _=self.changed.notified()=>{let last=*self.last.lock().map_err(|_|"upload progress poisoned")?;idle.as_mut().reset(last+REQUEST);},
                _=&mut idle=>{
                    let last=*self.last.lock().map_err(|_|"upload progress poisoned")?;
                    if tokio::time::Instant::now()<last+REQUEST {idle.as_mut().reset(last+REQUEST);}
                    else {return Err(durable::Error::NotReady.into());}
                },
            }
        }
    }
    fn advance(&self, write: bool, count: usize) {
        if count == 0 {
            return;
        }
        if let Ok(mut last) = self.last.lock() {
            *last = tokio::time::Instant::now();
        }
        let total = if write {
            self.written.fetch_add(count, Ordering::Relaxed) + count
        } else {
            self.read.fetch_add(count, Ordering::Relaxed) + count
        };
        self.trace.bytes(
            if write {
                "upload.transport_accepted"
            } else {
                "upload.response_read"
            },
            total,
        );
        self.changed.notify_one();
    }
}
struct ProgressIo {
    io: QuicIo,
    progress: Arc<Progress>,
}
impl AsyncRead for ProgressIo {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.io).poll_read(cx, buf);
        if matches!(result, Poll::Ready(Ok(()))) {
            self.progress.advance(false, buf.filled().len() - before);
        }
        result
    }
}
impl AsyncWrite for ProgressIo {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let result = Pin::new(&mut self.io).poll_write(cx, buf);
        if let Poll::Ready(Ok(count)) = &result {
            self.progress.advance(true, *count);
        }
        result
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}
impl RoutingClient {
    pub(super) async fn effect_upload(&self, offer: &EffectOffer) -> TaskReply {
        let tag = Some(offer.manifest.id.clone());
        let result = async {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&offer.bytes_base64)
                .map_err(|_| durable::Error::Invalid)?;
            if bytes.len() != offer.manifest.binding.byte_len as usize
                || durable::digest(&bytes) != offer.manifest.binding.content_digest
            {
                return Err(durable::Error::Invalid.into());
            }
            self.effect_body(offer, Full::new(Bytes::from(bytes))).await
        }
        .await;
        match result {
            Ok(reply) if reply.request == tag => reply,
            Err(error) if error.downcast_ref::<Denied>().is_some() => TaskReply {
                state: "denied".into(),
                request: tag,
                value: None,
                error: Some(durable::Error::NotVisible),
            },
            _ => TaskReply::unknown(tag),
        }
    }
    pub(super) async fn effect_body<B>(&self, offer: &EffectOffer, body: B) -> Result<TaskReply>
    where
        B: hyper::body::Body<Data = Bytes, Error = Infallible> + Send + Unpin + 'static,
    {
        let metadata = Metadata {
            manifest: offer.manifest.clone(),
            decision: offer.decision.clone(),
            authority_hint: offer.authority_hint.clone(),
        };
        metadata.validate()?;
        let encoded =
            base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&metadata)?);
        if encoded.len() > MAX_HEADER {
            return Err(durable::Error::Invalid.into());
        }
        self.connection.check_policy()?;
        self.host.authorize(self.connection.remote_id()).await?;
        let _permit = self.host.routing_io.clone().acquire_owned().await?;
        let (send, recv) = tokio::time::timeout(REQUEST, self.connection.open_bi()).await??;
        let progress = Arc::new(Progress {
            changed: tokio::sync::Notify::new(),
            last: std::sync::Mutex::new(tokio::time::Instant::now()),
            written: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            trace: Trace::new(&metadata.manifest, "upload.send.start"),
        });
        let (mut sender, driver) =
            hyper::client::conn::http1::handshake(TokioIo::new(ProgressIo {
                io: QuicIo { send, recv },
                progress: progress.clone(),
            }))
            .await?;
        let _driver = ScopedTask(tokio::spawn(driver));
        let request = Request::post("/tasks/effect")
            .header("host", self.connection.remote_id().to_string())
            .header("connection", "close")
            .header("content-type", "application/octet-stream")
            .header("content-length", metadata.manifest.binding.byte_len)
            .header(HEADER, encoded)
            .body(body)?;
        let exchange = async {
            let reply = sender.send_request(request).await?;
            if reply.status() != StatusCode::OK {
                return Err(Box::new(Denied) as Box<dyn std::error::Error + Send + Sync>);
            }
            let bytes = Limited::new(reply.into_body(), BODY)
                .collect()
                .await?
                .to_bytes();
            self.connection.check_policy()?;
            self.host.authorize(self.connection.remote_id()).await?;
            Ok::<TaskReply, Box<dyn std::error::Error + Send + Sync>>(serde_json::from_slice(
                &bytes,
            )?)
        };
        let now = tokio::time::Instant::now();
        progress
            .exchange_until(exchange, now + TRANSFER, now + REQUEST)
            .await
    }
}
#[cfg(feature = "task-fixture")]
impl super::super::execution::Worker {
    async fn upload_scope(&self, peer: DeviceId, manifest: Manifest) -> Result<String> {
        self.blocking(move |store, host| {
            let principal = host.task_principal(Some(peer))?;
            Ok(store.delegated_executor_admission(&principal, &manifest, host.task_now()?)?)
        })
        .await
    }
}
impl PeerHost {
    #[cfg(not(feature = "task-fixture"))]
    pub(in crate::peer) async fn effect_http(
        &self,
        peer: DeviceId,
        request: Request<Incoming>,
        bulk: Arc<tokio::sync::Notify>,
    ) -> Result<Response<Body>> {
        let _ = (peer, request, bulk);
        Err(durable::Error::Unsupported.into())
    }
    #[cfg(feature = "task-fixture")]
    pub(in crate::peer) async fn effect_http(
        &self,
        peer: DeviceId,
        request: Request<Incoming>,
        bulk: Arc<tokio::sync::Notify>,
    ) -> Result<Response<Body>> {
        if request.headers().get_all(HEADER).iter().count() != 1
            || request.headers().get_all("content-length").iter().count() != 1
            || request.headers().contains_key("transfer-encoding")
            || request.headers().contains_key("content-encoding")
            || request
                .headers()
                .get("content-type")
                .and_then(|s| s.to_str().ok())
                != Some("application/octet-stream")
        {
            return Err(durable::Error::Invalid.into());
        }
        let encoded = request
            .headers()
            .get(HEADER)
            .ok_or(durable::Error::Invalid)?
            .to_str()?;
        if encoded.len() > MAX_HEADER {
            return Err(durable::Error::Invalid.into());
        }
        let metadata: Metadata = serde_json::from_slice(
            &base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|_| durable::Error::Invalid)?,
        )?;
        metadata.validate()?;
        let length: usize = request
            .headers()
            .get("content-length")
            .ok_or(durable::Error::Invalid)?
            .to_str()?
            .parse()?;
        if length > durable::MAX_BODY
            || length != metadata.manifest.binding.byte_len as usize
            || metadata.manifest.binding.task.node != peer.to_string()
        {
            return Err(durable::Error::Invalid.into());
        }
        let (service, worker) = self.delegation_worker()?;
        let witness = worker.upload_scope(peer, metadata.manifest.clone()).await?;
        let permit = service
            .execution
            .clone()
            .try_acquire_owned()
            .map_err(|_| durable::Error::Busy)?;
        // No body buffer or transfer deadline is granted before exact authorization.
        bulk.notify_one();
        let trace = Trace::new(&metadata.manifest, "upload.headers_authorized");
        let deadline = tokio::time::Instant::now() + TRANSFER;
        let mut idle = tokio::time::Instant::now() + REQUEST;
        let mut body = request.into_body();
        let mut bytes = Vec::with_capacity(length);
        loop {
            if tokio::time::Instant::now() >= std::cmp::min(deadline, idle) {
                return Err(durable::Error::NotReady.into());
            }
            if worker.upload_scope(peer, metadata.manifest.clone()).await? != witness {
                return Err(durable::Error::NotVisible.into());
            }
            let next = tokio::time::timeout_at(std::cmp::min(deadline, idle), body.frame());
            tokio::pin!(next);
            let frame = loop {
                tokio::select! {
                    value=&mut next=>break value?,
                    _=tokio::time::sleep(CHECK)=>if worker.upload_scope(peer,metadata.manifest.clone()).await?!=witness {return Err(durable::Error::NotVisible.into());},
                }
            };
            let Some(frame) = frame else {
                break;
            };
            let data = frame?.into_data().map_err(|_| durable::Error::Invalid)?;
            if bytes.len() + data.len() > length {
                return Err(durable::Error::Invalid.into());
            }
            if worker.upload_scope(peer, metadata.manifest.clone()).await? != witness {
                return Err(durable::Error::NotVisible.into());
            }
            if !data.is_empty() {
                bytes.extend_from_slice(&data);
                idle = tokio::time::Instant::now() + REQUEST;
                trace.bytes("upload.body_read", bytes.len());
            }
        }
        if bytes.len() != length
            || durable::digest(&bytes) != metadata.manifest.binding.content_digest
        {
            return Err(durable::Error::Invalid.into());
        }
        if worker.upload_scope(peer, metadata.manifest.clone()).await? != witness {
            return Err(durable::Error::NotVisible.into());
        }
        trace.at("upload.body_verified");
        let tag = Some(metadata.manifest.id.clone());
        let offer = EffectOffer {
            manifest: metadata.manifest,
            decision: metadata.decision,
            authority_hint: metadata.authority_hint,
            bytes_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
        };
        let result = self
            .start_effect_admitted(Some(peer), offer, Some(Admission { permit, witness }))
            .await;
        Ok(response(
            StatusCode::OK,
            serde_json::to_vec(&TaskReply::from_result(tag, result))?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn simultaneous_idle_and_progress_uses_the_recorded_progress_time() {
        let progress = Progress {
            changed: tokio::sync::Notify::new(),
            last: std::sync::Mutex::new(tokio::time::Instant::now() - REQUEST),
            written: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            trace: Trace {
                start: std::time::Instant::now(),
                operation: durable::digest(b"deadline race"),
            },
        };
        let expired = tokio::time::Instant::now() - Duration::from_secs(1);
        // The actual sender loop sees both the old timer and a fresh event.
        progress.advance(true, 1);
        let complete = async {
            tokio::task::yield_now().await;
            Ok(7)
        };
        assert_eq!(
            progress
                .exchange_until(complete, tokio::time::Instant::now() + TRANSFER, expired)
                .await
                .unwrap(),
            7
        );
        // A stale notification cannot renew a genuinely expired timestamp.
        *progress.last.lock().unwrap() = tokio::time::Instant::now() - REQUEST;
        progress.changed.notify_one();
        assert!(
            progress
                .exchange_until(
                    std::future::pending::<Result<()>>(),
                    tokio::time::Instant::now() + TRANSFER,
                    expired
                )
                .await
                .is_err()
        );
        // Fresh progress never overrides the absolute deadline.
        progress.advance(false, 1);
        assert!(
            progress
                .exchange_until(std::future::pending::<Result<()>>(), expired, expired)
                .await
                .is_err()
        );
    }
}
