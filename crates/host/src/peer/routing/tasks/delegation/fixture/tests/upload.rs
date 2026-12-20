//! Real authenticated streaming HTTP, including a transfer longer than the control cutoff.
use super::*;
use std::future::Future;
struct SlowBody {
    bytes: Bytes,
    offset: usize,
    delay: Pin<Box<tokio::time::Sleep>>,
    period: Duration,
    piece: usize,
    frames: Arc<AtomicUsize>,
}
impl hyper::body::Body for SlowBody {
    type Data = Bytes;
    type Error = Infallible;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<std::result::Result<hyper::body::Frame<Bytes>, Infallible>>> {
        if self.offset == self.bytes.len() {
            return Poll::Ready(None);
        }
        if self.delay.as_mut().poll(cx).is_pending() {
            return Poll::Pending;
        }
        let end = (self.offset + self.piece).min(self.bytes.len());
        let bytes = self.bytes.slice(self.offset..end);
        self.offset = end;
        let next = tokio::time::Instant::now() + self.period;
        self.delay.as_mut().reset(next);
        self.frames.fetch_add(1, Ordering::SeqCst);
        Poll::Ready(Some(Ok(hyper::body::Frame::data(bytes))))
    }
    fn size_hint(&self) -> hyper::body::SizeHint {
        hyper::body::SizeHint::with_exact((self.bytes.len() - self.offset) as u64)
    }
    fn is_end_stream(&self) -> bool {
        self.offset == self.bytes.len()
    }
}
fn offer(lab: &Lab) -> EffectOffer {
    use base64::Engine;
    EffectOffer {
        manifest: lab.origin.manifest.clone(),
        decision: lab.origin.decision.clone(),
        authority_hint: lab.be.addresses()[0].to_string(),
        bytes_base64: base64::engine::general_purpose::STANDARD.encode(&lab.bytes),
    }
}
async fn stream(period: Duration, authorized: bool) -> (Duration, usize, bool) {
    stream_piece(period, authorized, 4096).await
}
async fn stream_piece(period: Duration, authorized: bool, piece: usize) -> (Duration, usize, bool) {
    let lab = Lab::new_bytes(vec![255; 32768]).await;
    if !authorized {
        lab.c
            .tasks
            .as_ref()
            .unwrap()
            .store
            .revoke_executor(&lab.c.task_owner(), &lab.origin.manifest.id)
            .unwrap();
    }
    let endpoint = lab.ce.clone();
    let host = lab.c.clone();
    let (stop, finished) = oneshot::channel();
    let server = tokio::spawn(async move {
        host.serve(&endpoint, async {
            let _ = finished.await;
        })
        .await
        .unwrap();
    });
    let client = lab
        .b
        .delegation_client(lab.c.id, &lab.ce.addresses()[0].to_string())
        .await
        .unwrap();
    let frames = Arc::new(AtomicUsize::new(0));
    let body = SlowBody {
        bytes: Bytes::copy_from_slice(&lab.bytes),
        offset: 0,
        delay: Box::pin(tokio::time::sleep(period)),
        period,
        piece,
        frames: frames.clone(),
    };
    let start = tokio::time::Instant::now();
    let result = client.effect_body(&offer(&lab), body).await;
    let elapsed = start.elapsed();
    if authorized && period < REQUEST && piece == 4096 {
        let reply = result.as_ref().unwrap();
        assert_eq!(reply.state, "confirmed");
        assert_eq!(reply.value.as_ref().unwrap()["applied"], false); // Existing original op; no new publish.
    }
    let successful = result.is_ok();
    let produced = frames.load(Ordering::SeqCst);
    drop(client);
    let _ = stop.send(());
    lab.ce.close().await;
    server.await.unwrap();
    lab.be.close().await;
    (elapsed, produced, successful)
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn authorized_stream_keeps_progress_beyond_the_control_deadline() {
    let (elapsed, frames, ok) = stream(Duration::from_millis(800), true).await;
    assert!(ok && frames == 8);
    assert!(
        elapsed > REQUEST && elapsed < Duration::from_secs(20),
        "{elapsed:?}"
    );
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ungranted_stream_is_rejected_before_any_body_frame_is_produced() {
    let (elapsed, frames, ok) = stream(Duration::from_secs(1), false).await;
    assert!(!ok && frames == 0);
    assert!(elapsed < REQUEST, "{elapsed:?}");
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stalled_authorized_stream_does_not_receive_the_total_transfer_budget() {
    let (elapsed, frames, ok) = stream(Duration::from_secs(10), true).await;
    assert!(!ok && frames == 0);
    assert!(
        elapsed >= Duration::from_secs(4) && elapsed < Duration::from_secs(9),
        "{elapsed:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn regular_progress_cannot_remove_the_total_transfer_limit() {
    let (elapsed, frames, ok) = stream_piece(Duration::from_millis(800), true, 1024).await;
    assert!(!ok && frames > 0 && frames < 32);
    assert!(
        elapsed >= Duration::from_secs(19) && elapsed < Duration::from_secs(23),
        "{elapsed:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn withdrawal_during_a_real_upload_releases_the_slot_without_acceptance() {
    let lab = Lab::new_bytes(vec![255; 32768]).await;
    let mut binding = lab.origin.manifest.binding.clone();
    binding.operation = durable::digest(b"withdraw mid upload");
    let manifest = Manifest::new(binding).unwrap();
    let store = &lab.c.tasks.as_ref().unwrap().store;
    let principal = lab.c.task_principal(Some(lab.b.id)).unwrap();
    let now = lab.c.task_now().unwrap();
    store
        .grant_executor(&lab.c.task_owner(), &principal, &manifest, now, now + 300)
        .unwrap();
    let endpoint = lab.ce.clone();
    let host = lab.c.clone();
    let (stop, finished) = oneshot::channel();
    let server = tokio::spawn(async move {
        host.serve(&endpoint, async {
            let _ = finished.await;
        })
        .await
        .unwrap();
    });
    let client = lab
        .b
        .delegation_client(lab.c.id, &lab.ce.addresses()[0].to_string())
        .await
        .unwrap();
    let (mut send, mut recv) = client.connection.open_bi().await.unwrap();
    use base64::Engine;
    let metadata=base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&serde_json::json!({"manifest":manifest,"decision":lab.origin.decision,"authority_hint":lab.be.addresses()[0].to_string()})).unwrap());
    let header = format!(
        "POST /tasks/effect HTTP/1.1\r\nHost: fixture\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nContent-Length: 32768\r\nx-khor-effect: {metadata}\r\n\r\n"
    );
    send.write_all(header.as_bytes()).await.unwrap();
    // More than the native stream window: completion requires actual receiver
    // credit rather than merely producing an HTTP body frame in local memory.
    send.write_all(&lab.bytes[..16384]).await.unwrap();
    assert_eq!(
        lab.c.tasks.as_ref().unwrap().execution.available_permits(),
        3
    );
    store
        .revoke_executor(&lab.c.task_owner(), &manifest.id)
        .unwrap();
    assert!(matches!(
        store.grant_executor(&lab.c.task_owner(), &principal, &manifest, now, now + 300),
        Err(durable::Error::NotVisible)
    ));
    let _ = tokio::time::timeout(REQUEST, recv.read_to_end(8192))
        .await
        .unwrap();
    assert!(matches!(
        store.delegated_effect_owner_origin(&lab.c.task_owner(), &manifest),
        Err(durable::Error::NotReady)
    ));
    assert_eq!(
        lab.c.tasks.as_ref().unwrap().execution.available_permits(),
        4
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), lab.listener.accept())
            .await
            .is_err()
    );
    drop(client);
    let _ = stop.send(());
    lab.ce.close().await;
    server.await.unwrap();
    lab.be.close().await;
}

struct SlowReadIo {
    io: QuicIo,
    delay: Pin<Box<tokio::time::Sleep>>,
}
impl AsyncRead for SlowReadIo {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.delay.as_mut().poll(cx).is_pending() {
            return Poll::Pending;
        }
        let mut bytes = [0; 4096];
        let limit = out.remaining().min(bytes.len());
        let mut buffer = ReadBuf::new(&mut bytes[..limit]);
        match Pin::new(&mut self.io).poll_read(cx, &mut buffer) {
            Poll::Ready(Ok(())) => {
                out.put_slice(buffer.filled());
                if !buffer.filled().is_empty() {
                    self.delay
                        .as_mut()
                        .reset(tokio::time::Instant::now() + Duration::from_millis(800));
                }
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}
impl AsyncWrite for SlowReadIo {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.io).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn immediate_full_body_and_slow_native_receiver_use_real_transport_progress() {
    let lab = Lab::new_bytes(vec![255; 32768]).await;
    let endpoint = lab.ce.clone();
    let host = lab.c.clone();
    let server = tokio::spawn(async move {
        let connection = DirectEndpoint::handshake(endpoint.incoming().await.unwrap())
            .await
            .unwrap();
        let peer = connection.remote_id();
        host.authorize(peer).await.unwrap();
        host.network.check_connection(&connection).unwrap();
        let (send, recv) = connection.accept_bi().await.unwrap();
        let _permit = host.routing_io.clone().try_acquire_owned().unwrap();
        host.routing_http_io(
            peer,
            SlowReadIo {
                io: QuicIo { send, recv },
                delay: Box::pin(tokio::time::sleep(Duration::ZERO)),
            },
        )
        .await;
        let _ = tokio::time::timeout(REQUEST, connection.closed()).await;
    });
    let client = lab
        .b
        .delegation_client(lab.c.id, &lab.ce.addresses()[0].to_string())
        .await
        .unwrap();
    let start = tokio::time::Instant::now();
    let reply = client.effect_upload(&offer(&lab)).await;
    let elapsed = start.elapsed();
    assert_eq!(reply.state, "confirmed", "{reply:?}");
    assert_eq!(reply.value.as_ref().unwrap()["applied"], false);
    assert!(
        elapsed > REQUEST && elapsed < Duration::from_secs(20),
        "{elapsed:?}"
    );
    drop(client);
    server.await.unwrap();
    lab.ce.close().await;
    lab.be.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_binary_lengths_are_rejected_before_body_or_execution_admission() {
    let lab = Lab::new_bytes(vec![255; 32768]).await;
    let endpoint = lab.ce.clone();
    let host = lab.c.clone();
    let (stop, finished) = oneshot::channel();
    let server = tokio::spawn(async move {
        host.serve(&endpoint, async {
            let _ = finished.await;
        })
        .await
        .unwrap();
    });
    let client = lab
        .b
        .delegation_client(lab.c.id, &lab.ce.addresses()[0].to_string())
        .await
        .unwrap();
    use base64::Engine;
    let metadata=base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&serde_json::json!({"manifest":lab.origin.manifest,"decision":lab.origin.decision,"authority_hint":lab.be.addresses()[0].to_string()})).unwrap());
    for length in [0, 32767, 32769] {
        let (mut send, mut recv) = client.connection.open_bi().await.unwrap();
        let request = format!(
            "POST /tasks/effect HTTP/1.1\r\nHost: fixture\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nContent-Length: {length}\r\nx-khor-effect: {metadata}\r\n\r\n"
        );
        send.write_all(request.as_bytes()).await.unwrap();
        let reply = tokio::time::timeout(REQUEST, recv.read_to_end(8192))
            .await
            .unwrap()
            .unwrap();
        assert!(reply.starts_with(b"HTTP/1.1 403"), "{reply:?}");
        assert_eq!(
            lab.c.tasks.as_ref().unwrap().execution.available_permits(),
            4
        );
    }
    drop(client);
    let _ = stop.send(());
    lab.ce.close().await;
    server.await.unwrap();
    lab.be.close().await;
}
