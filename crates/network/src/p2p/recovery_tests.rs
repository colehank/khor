//! Deterministic races over real QUIC streams, without transport fault guesses.
use super::*;
use iroh_relay::server::{RelayConfig, RelayUrls, Server, ServerConfig};
use std::sync::atomic::AtomicU64;
use tokio::sync::Notify;

#[test]
fn failure_classes_follow_native_types_without_peer_reason_text() {
    use iroh::endpoint::{ConnectionError, ReadError, ReadToEndError};
    let error = ReadToEndError::Read(ReadError::ConnectionLost(ConnectionError::LocallyClosed));
    assert_eq!(
        super::recovery::classify_error_for_test(&error),
        "quic_local_closed"
    );
    let error = std::io::Error::other("untrusted private peer reason");
    assert_eq!(
        super::recovery::classify_error_for_test(&error),
        "local_policy_or_protocol_error"
    );
}

#[test]
fn transport_failure_classifier_excludes_business_errors() {
    use iroh::endpoint::{ConnectionError, ReadError, ReadToEndError};
    let error = ReadToEndError::Read(ReadError::ConnectionLost(ConnectionError::LocallyClosed));
    assert!(super::recovery::is_transport_failure(&error));
    assert!(!super::recovery::is_transport_failure(
        &ReadToEndError::TooLong
    ));
    assert!(!super::recovery::is_transport_failure(
        &std::io::Error::other("terminal response identity mismatch")
    ));
    assert!(super::recovery::is_transport_failure(
        &std::io::Error::other("connection violated auto_direct_relay allowed routes")
    ));
}

struct Fixture {
    _directory: tempfile::TempDir,
    relay: Server,
    caller: DirectEndpoint,
    serving: Arc<DirectEndpoint>,
    task: tokio::task::JoinHandle<()>,
    held: Arc<Notify>,
    delivered: Arc<Notify>,
    dispatches: Arc<AtomicU64>,
}

impl Fixture {
    async fn start() -> Result<(Self, OpenedConnection)> {
        Self::start_mode("auto_direct_relay").await
    }
    async fn start_mode(mode: &str) -> Result<(Self, OpenedConnection)> {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir()?;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))?;
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/", listener.local_addr()?);
        let mut relay = RelayConfig::from_http_listener(listener)?;
        relay.relay_urls = Some(RelayUrls::new([url.parse()?])?);
        let mut config = ServerConfig::default();
        config.relay = Some(relay);
        let relay = Server::spawn(config).await?;
        let profile = directory.path().join("network.json");
        std::fs::write(
            &profile,
            serde_json::to_vec(&serde_json::json!({
                "mode":mode, "relay_url":url
            }))?,
        )?;
        std::fs::set_permissions(&profile, std::fs::Permissions::from_mode(0o600))?;
        let config = NetworkConfig::load(&profile)?;
        let a = PrivateStore::initialize(&directory.path().join("a"))?.identity()?;
        let b = PrivateStore::initialize(&directory.path().join("b"))?.identity()?;
        let bind = if mode == "relay_only" {
            Address::Relay
        } else {
            Address::Ip("127.0.0.1:0".parse()?)
        };
        let caller = DirectEndpoint::bind_with(&a, bind, config.clone()).await?;
        let serving = Arc::new(DirectEndpoint::bind_with(&b, bind, config).await?);
        let held = Arc::new(Notify::new());
        let delivered = Arc::new(Notify::new());
        let dispatches = Arc::new(AtomicU64::new(0));
        let task = {
            let serving = serving.clone();
            let held = held.clone();
            let delivered = delivered.clone();
            let dispatches = dispatches.clone();
            tokio::spawn(async move {
                let mut connections = tokio::task::JoinSet::new();
                while let Some(incoming) = serving.incoming().await {
                    while connections.try_join_next().is_some() {}
                    assert!(connections.len() < 8, "bounded test connections");
                    let held = held.clone();
                    let delivered = delivered.clone();
                    let dispatches = dispatches.clone();
                    connections.spawn(async move {
                        let Ok(connection) = DirectEndpoint::handshake(incoming).await else {
                            return;
                        };
                        let mut streams = tokio::task::JoinSet::new();
                        while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                            while streams.try_join_next().is_some() {}
                            assert!(streams.len() < 8, "bounded test streams");
                            let held = held.clone();
                            let delivered = delivered.clone();
                            let dispatches = dispatches.clone();
                            streams.spawn(async move {
                                let result: Result<()> = async {
                                    let bytes = recv.read_to_end(128).await?;
                                    if bytes == b"held" {
                                        dispatches.fetch_add(1, Ordering::Release);
                                        held.notified().await;
                                    }
                                    send.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
                                    send.write_all(&bytes).await?;
                                    send.finish()?;
                                    if bytes == b"held" {
                                        assert!(
                                            tokio::time::timeout(
                                                Duration::from_secs(1),
                                                send.stopped()
                                            )
                                            .await??
                                            .is_none()
                                        );
                                        delivered.notify_one();
                                    }
                                    Ok(())
                                }
                                .await;
                                let _ = result; // Cancellation deliberately resets held streams.
                            });
                        }
                        streams.abort_all();
                        while streams.join_next().await.is_some() {}
                    });
                }
                connections.abort_all();
                while connections.join_next().await.is_some() {}
            })
        };
        let hint = if mode == "relay_only" {
            Address::Relay
        } else {
            Address::Ip(serving.addresses()[0])
        };
        let connection = caller.connect_address(serving.id(), hint).await?;
        let fixture = Self {
            _directory: directory,
            relay,
            caller,
            serving,
            task,
            held,
            delivered,
            dispatches,
        };
        Ok((fixture, connection))
    }

    async fn close(self, connection: &OpenedConnection) -> Result<()> {
        connection.close(0u32.into(), b"test complete");
        self.caller.close().await;
        self.serving.close().await;
        self.task.await?;
        self.relay.shutdown().await?;
        Ok(())
    }
}

#[cfg(feature = "p2p")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn route_evidence_is_identity_free_and_reports_generation_and_egress() -> Result<()> {
    let (fixture, connection) = Fixture::start().await?;
    let evidence = connection.route_evidence();
    assert!(evidence.route_generation.is_some());
    assert_eq!(evidence.route_state, "fresh");
    assert_eq!(evidence.selected_executor, "primary_endpoint");
    assert_eq!(evidence.selected_egress, "direct");
    assert_eq!(evidence.fresh_redial_ms, None);
    let json = serde_json::to_string(&evidence)?;
    assert!(!json.contains("127.0.0.1"));
    assert!(!json.contains("PathId"));
    fixture.close(&connection).await
}

async fn ready_reply_is_checked_again(inner: bool, monitor: bool) -> Result<()> {
    let (fixture, connection) = Fixture::start().await?;
    let live = AtomicBool::new(true);
    let checks = AtomicU64::new(0);
    let release_permission = Notify::new();
    let exchange = connection.exchange_until(
        b"held",
        128,
        tokio::time::Instant::now() + WITHIN,
        monitor,
        true,
        || async {
            let invocation = checks.fetch_add(1, Ordering::AcqRel) + 1;
            if inner && invocation == 2 {
                release_permission.notified().await;
            }
            if live.load(Ordering::Acquire) {
                Ok(())
            } else {
                error("test permission revoked")
            }
        },
    );
    tokio::pin!(exchange);
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            std::future::poll_fn(|cx| {
                assert!(std::future::Future::poll(exchange.as_mut(), cx).is_pending());
                std::task::Poll::Ready(())
            })
            .await;
            if if inner {
                checks.load(Ordering::Acquire) >= 2
            } else {
                fixture.dispatches.load(Ordering::Acquire) == 1
            } {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    // Stop polling the operation. Actual send ACK proves the response is ready.
    fixture.held.notify_one();
    tokio::time::timeout(Duration::from_secs(1), fixture.delivered.notified()).await?;
    if !inner {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    live.store(false, Ordering::Release);
    release_permission.notify_one();
    assert!(
        exchange.await.is_err(),
        "ready response bypassed current permission"
    );
    assert_eq!(fixture.dispatches.load(Ordering::Acquire), 1);
    assert_eq!(checks.load(Ordering::Acquire), if inner { 3 } else { 1 });
    fixture.close(&connection).await
}

#[tokio::test]
async fn ready_reply_cannot_bypass_revocation() -> Result<()> {
    ready_reply_is_checked_again(false, true).await
}

#[tokio::test]
async fn unmonitored_reply_cannot_bypass_revocation() -> Result<()> {
    ready_reply_is_checked_again(false, false).await
}

#[tokio::test]
async fn reply_ready_while_permission_waits_cannot_bypass_revocation() -> Result<()> {
    ready_reply_is_checked_again(true, true).await
}

#[tokio::test]
async fn same_connection_healthy_stream_prevents_path_failure_guess() -> Result<()> {
    let (fixture, connection) = Fixture::start().await?;
    let original = connection.stable_id();
    let path = connection
        .paths()
        .iter()
        .find(|p| p.is_ip())
        .ok_or("IP path missing")?
        .id();
    let held = connection.exchange_until(
        b"held",
        128,
        tokio::time::Instant::now() + WITHIN,
        true,
        true,
        || async { Ok(()) },
    );
    tokio::pin!(held);
    let mut deliveries = 0;
    loop {
        tokio::select! {
            result = &mut held => { assert!(result.is_err(), "held request fabricated a reply"); break; }
            _ = tokio::time::sleep(Duration::from_millis(500)) => {
                let result = connection.exchange_until(b"healthy", 128,
                    tokio::time::Instant::now() + WITHIN, true, true, || async { Ok(()) }).await?;
                assert!(matches!(result, Exchange::Reply(ref bytes) if bytes == b"healthy"));
                deliveries += 1;
            }
        }
    }
    assert!(deliveries >= 4);
    assert_eq!(fixture.dispatches.load(Ordering::Acquire), 1);
    assert_eq!(connection.stable_id(), original);
    assert!(
        connection.paths().iter().any(|p| p.id() == path),
        "healthy concurrent carrier was removed"
    );
    fixture.close(&connection).await
}

#[tokio::test]
async fn strict_relay_activity_has_no_direct_probe_or_ip_socket() -> Result<()> {
    let (fixture, connection) = Fixture::start_mode("relay_only").await?;
    assert!(fixture.caller.addresses().is_empty());
    // Relay-only connections still receive stale-route recovery, but the
    // recovery probe remains strict and cannot invent a direct IP route.
    assert!(connection.recovery.is_some());
    let before = connection.stats().frame_tx.reach_out;
    for _ in 0..32 {
        connection.reprobe_after_activity(tokio::time::Instant::now() + WITHIN);
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(connection.stats().frame_tx.reach_out, before);
    fixture.close(&connection).await
}

#[tokio::test]
async fn relay_redial_retires_the_old_route_and_uses_a_fresh_carrier() -> Result<()> {
    let (fixture, connection) = Fixture::start_mode("relay_only").await?;
    let peer = connection.remote_id();
    let before = fixture.caller.device(peer)?.lock().await.route_generation;

    let replacement = connection
        .redial_until(tokio::time::Instant::now() + WITHIN)
        .await?;
    let gate = fixture.caller.device(peer)?;
    let state = gate.lock().await;
    assert!(
        state.route_generation > before,
        "redial did not invalidate the route generation"
    );
    assert!(!state.changed, "fresh relay carrier remained marked stale");
    assert!(
        replacement._owner.is_some(),
        "redial reused the primary endpoint"
    );
    assert!(replacement.paths().iter().any(|path| {
        path.is_selected() && matches!(path.remote_addr(), iroh::TransportAddr::Relay(_))
    }));
    drop(state);
    let evidence = replacement.route_evidence();
    assert_eq!(evidence.route_state, "fresh");
    assert_eq!(evidence.selected_egress, "configured_relay");
    assert!(evidence.route_generation.unwrap_or_default() > before);
    assert!(evidence.fresh_redial_ms.is_some());
    fixture.close(&replacement).await
}

#[tokio::test]
async fn redial_is_blocked_after_local_endpoint_revocation() -> Result<()> {
    let (fixture, connection) = Fixture::start_mode("relay_only").await?;
    connection
        .recovery
        .as_ref()
        .ok_or("recovery missing")?
        .closed
        .store(true, Ordering::Release);
    let error = match connection
        .redial_until(tokio::time::Instant::now() + WITHIN)
        .await
    {
        Ok(_) => return error("revoked endpoint was allowed to redial"),
        Err(error) => error,
    };
    assert!(error.to_string().contains("endpoint closed"));
    fixture.close(&connection).await
}

#[tokio::test]
async fn redial_reports_an_offline_peer_without_reusing_the_old_carrier() -> Result<()> {
    let (fixture, connection) = Fixture::start_mode("relay_only").await?;
    fixture.serving.close().await;
    let error = match connection
        .redial_until(tokio::time::Instant::now() + WITHIN)
        .await
    {
        Ok(_) => return error("offline peer unexpectedly redialed"),
        Err(error) => error,
    };
    assert!(!error.to_string().is_empty());
    fixture.close(&connection).await
}

#[tokio::test]
async fn activity_request_cannot_change_a_healthy_ip_or_wrong_peer_or_expired_handle() -> Result<()>
{
    let (fixture, connection) = Fixture::start().await?;
    assert!(
        connection
            .paths()
            .iter()
            .any(|p| p.is_selected() && matches!(p.remote_addr(), iroh::TransportAddr::Ip(_)))
    );
    connection.reprobe_after_activity(tokio::time::Instant::now() + WITHIN);
    let path = connection
        .paths()
        .iter()
        .find(|p| p.is_selected())
        .unwrap()
        .id();
    assert!(
        !fixture
            .caller
            .endpoint
            .reprobe_direct_after_activity(
                fixture.caller.id(),
                connection.weak_handle(),
                path,
                WITHIN
            )
            .await
    );
    assert!(
        !fixture
            .caller
            .endpoint
            .reprobe_direct_after_activity(
                connection.remote_id(),
                connection.weak_handle(),
                path,
                Duration::ZERO
            )
            .await
    );
    assert!(
        !fixture
            .caller
            .endpoint
            .reprobe_direct_after_activity(
                connection.remote_id(),
                connection.weak_handle(),
                path,
                WITHIN
            )
            .await
    );
    assert_eq!(
        connection
            .recovery
            .as_ref()
            .unwrap()
            .active_requests
            .load(Ordering::Acquire),
        0
    );
    connection.close(0u32.into(), b"closed before activity");
    assert!(
        !fixture
            .caller
            .endpoint
            .reprobe_direct_after_activity(
                connection.remote_id(),
                connection.weak_handle(),
                path,
                WITHIN
            )
            .await
    );
    fixture.close(&connection).await
}
