//! Deterministic races over real QUIC streams, without transport fault guesses.
#[cfg(target_os = "linux")]
mod single_relay_cause;

use super::*;
#[cfg(feature = "carrier")]
mod ack_observation;
mod dual_pool;
mod dual_stack;
use iroh_relay::server::{
    Access, AccessControl, ClientRequest, RelayConfig, RelayUrls, Server, ServerConfig,
};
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

#[derive(Debug, Default)]
struct Registrations(AtomicU64);
impl AccessControl for Registrations {
    async fn on_connect(&self, _request: &ClientRequest) -> Access {
        self.0.fetch_add(1, Ordering::Release);
        Access::Allow
    }
    fn on_disconnect(&self, _id: DeviceId, _connection: iroh_relay::server::ConnectionId) {}
}

struct Fixture {
    _directory: tempfile::TempDir,
    relay: Server,
    extra_relays: Vec<Server>,
    registrations: Arc<Registrations>,
    caller: DirectEndpoint,
    serving: Arc<DirectEndpoint>,
    task: tokio::task::JoinHandle<()>,
    held: Arc<Notify>,
    delivered: Arc<Notify>,
    dispatches: Arc<AtomicU64>,
    received: Arc<AtomicU64>,
    server_connection: Arc<std::sync::Mutex<Option<iroh::endpoint::Connection>>>,
}

impl Fixture {
    async fn start() -> Result<(Self, OpenedConnection)> {
        Self::start_mode("auto_direct_relay").await
    }
    async fn start_mode(mode: &str) -> Result<(Self, OpenedConnection)> {
        Self::start_with(mode, false).await
    }
    async fn start_with(mode: &str, strict_server: bool) -> Result<(Self, OpenedConnection)> {
        Self::start_events(mode, strict_server, false).await
    }
    async fn start_events(
        mode: &str,
        strict_server: bool,
        events: bool,
    ) -> Result<(Self, OpenedConnection)> {
        Self::start_events_pool(mode, strict_server, events, false).await
    }
    async fn start_events_pool(
        mode: &str,
        strict_server: bool,
        events: bool,
        pool: bool,
    ) -> Result<(Self, OpenedConnection)> {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()?;
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/", listener.local_addr()?);
        let mut relay = RelayConfig::from_http_listener(listener)?;
        relay.relay_urls = Some(RelayUrls::new([url.parse()?])?);
        let registrations = Arc::new(Registrations::default());
        relay.access = registrations.clone();
        let mut config = ServerConfig::default();
        config.relay = Some(relay);
        let relay = Server::spawn(config).await?;
        let mut extra_relays = Vec::new();
        let mut urls = vec![url.clone()];
        if pool {
            let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
            let second = format!("http://{}/", listener.local_addr()?);
            let mut relay_config = RelayConfig::from_http_listener(listener)?;
            relay_config.relay_urls = Some(RelayUrls::new([second.parse()?])?);
            relay_config.access = registrations.clone();
            let mut config = ServerConfig::default();
            config.relay = Some(relay_config);
            extra_relays.push(Server::spawn(config).await?);
            urls.push(second);
        }
        let profile = directory.path().join("network.json");
        let load = |mode| -> Result<NetworkConfig> {
            std::fs::write(
                &profile,
                serde_json::to_vec(&serde_json::json!({
                    "mode":mode, "relay_url":url,
                }))?,
            )?;
            std::fs::set_permissions(&profile, std::fs::Permissions::from_mode(0o600))?;
            NetworkConfig::load(&profile)
        };
        let config = if pool {
            std::fs::write(
                &profile,
                serde_json::to_vec(&serde_json::json!({
                    "mode":"infrastructure_v1", "enabled":true,
                    "source":{"kind":"self_hosted_auto_pool", "selection":"automatic",
                        "relays":urls.iter().map(|url|serde_json::json!({"relay_url":url})).collect::<Vec<_>>()}
                }))?,
            )?;
            std::fs::set_permissions(&profile, std::fs::Permissions::from_mode(0o600))?;
            let config = NetworkConfig::load(&profile)?;
            assert!(config.relay_pool() && config.relay_map().is_some_and(|map| map.len() == 2));
            config
        } else if mode == "native_auto_direct_relay" {
            NetworkConfig::native_auto_fixture(&url)?
        } else {
            load(mode)?
        };
        let config = if events {
            config.with_platform_network_changes()
        } else {
            config
        };
        let a = PrivateStore::initialize(&directory.path().join("a"))?.identity()?;
        let b = PrivateStore::initialize(&directory.path().join("b"))?.identity()?;
        let bind = if mode == "native_auto_direct_relay" {
            Address::NativeAuto
        } else if mode == "relay_only" {
            Address::Relay
        } else {
            Address::Ip("127.0.0.1:0".parse()?)
        };
        let caller = DirectEndpoint::bind_with(&a, bind, config.clone()).await?;
        let serving = Arc::new(if strict_server {
            let policy = load("relay_only")?;
            let policy = if events {
                policy.with_platform_network_changes()
            } else {
                policy
            };
            DirectEndpoint::bind_with(&b, Address::Relay, policy).await?
        } else {
            DirectEndpoint::bind_with(&b, bind, config).await?
        });
        if mode == "native_auto_direct_relay" {
            serving.endpoint.set_alpns(vec![
                ALPN.to_vec(),
                STATUS_PROGRESS_ALPN.to_vec(),
                TERMINAL_ALPN.to_vec(),
            ]);
        }
        let server_connection = Arc::new(std::sync::Mutex::new(None));
        let held = Arc::new(Notify::new());
        let delivered = Arc::new(Notify::new());
        let dispatches = Arc::new(AtomicU64::new(0));
        let received = Arc::new(AtomicU64::new(0));
        let dual_trace =
            mode == "native_auto_direct_relay" && std::env::var_os("KHOR_G6_DUAL_CASE").is_some();
        let task = {
            let serving = serving.clone();
            let server_connection = server_connection.clone();
            let held = held.clone();
            let delivered = delivered.clone();
            let dispatches = dispatches.clone();
            let received = received.clone();
            tokio::spawn(async move {
                let mut connections = tokio::task::JoinSet::new();
                while let Some(incoming) = serving.incoming().await {
                    while connections.try_join_next().is_some() {}
                    assert!(connections.len() < 8, "bounded test connections");
                    let held = held.clone();
                    let delivered = delivered.clone();
                    let dispatches = dispatches.clone();
                    let received = received.clone();
                    let server_connection = server_connection.clone();
                    connections.spawn(async move {
                        let Ok(connection) = DirectEndpoint::handshake(incoming).await else {
                            return;
                        };
                        if dual_trace {
                            let mut original = server_connection
                                .lock()
                                .unwrap_or_else(|poison| poison.into_inner());
                            // Keep the first accepted native handle. A later
                            // connection must never stand in for the original.
                            if original.is_none() {
                                *original = Some(connection.clone());
                            }
                        }
                        let mut streams = tokio::task::JoinSet::new();
                        while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                            while streams.try_join_next().is_some() {}
                            assert!(streams.len() < 8, "bounded test streams");
                            let held = held.clone();
                            let delivered = delivered.clone();
                            let dispatches = dispatches.clone();
                            let received = received.clone();
                            let diagnostic_connection = dual_trace.then(|| connection.clone());
                            streams.spawn(async move {
                                let result: Result<()> = async {
                                    let bytes = recv.read_to_end(128).await?;
                                    let count = received.fetch_add(1, Ordering::AcqRel) + 1;
                                    if let Some(connection) = &diagnostic_connection {
                                        dual_stack::server_sample(connection, 1, count);
                                    }
                                    if bytes == b"held" {
                                        dispatches.fetch_add(1, Ordering::Release);
                                        held.notified().await;
                                    }
                                    send.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
                                    send.write_all(&bytes).await?;
                                    send.finish()?;
                                    if let Some(connection) = &diagnostic_connection {
                                        dual_stack::server_sample(connection, 2, count);
                                    }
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
        let hint = if mode == "native_auto_direct_relay" {
            Address::NativeAuto
        } else if mode == "relay_only" {
            Address::Relay
        } else {
            Address::Ip(serving.addresses()[0])
        };
        let connection = caller.connect_address(serving.id(), hint).await?;
        let fixture = Self {
            _directory: directory,
            relay,
            extra_relays,
            registrations,
            caller,
            serving,
            task,
            held,
            delivered,
            dispatches,
            received,
            server_connection,
        };
        Ok((fixture, connection))
    }

    async fn close(self, connection: &OpenedConnection) -> Result<()> {
        connection.close(0u32.into(), b"test complete");
        self.caller.close().await;
        self.serving.close().await;
        self.task.await?;
        let mut result: Result<()> = self.relay.shutdown().await.map_err(Into::into);
        for relay in self.extra_relays {
            let shutdown = relay.shutdown().await.map_err(Into::into);
            if result.is_ok() {
                result = shutdown;
            }
        }
        result
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_node_id_only_relay_contact_has_real_direct_candidates_without_lookup() -> Result<()>
{
    let (fixture, connection) = Fixture::start_mode("native_auto_direct_relay").await?;
    assert!(
        fixture
            .caller
            .addresses()
            .iter()
            .all(|a| a.ip().is_unspecified() && a.port() != 0)
    );
    assert_eq!(
        fixture
            .caller
            .device(connection.remote_id())?
            .lock()
            .await
            .address,
        Some(Address::NativeAuto)
    );
    let reply = connection
        .exchange_until(
            b"native contact",
            128,
            tokio::time::Instant::now() + WITHIN,
            false,
            true,
            || async { Ok(()) },
        )
        .await?;
    assert!(matches!(reply, Exchange::Reply(ref b) if b == b"native contact"));
    let mut paths = connection.paths_stream();
    assert!(
        tokio::time::timeout(WITHIN, paths.wait_any(|p| p.is_ip()))
            .await?
            .is_some(),
        "ID+configured Relay contact did not validate a native IP candidate"
    );
    connection.check_policy()?;
    assert_eq!(fixture.caller.isolated_channels(), 0);
    fixture.close(&connection).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_relay_redial_retains_registration_and_live_sibling_alpn_stream() -> Result<()> {
    let (fixture, connection) = Fixture::start_with("native_auto_direct_relay", true).await?;
    assert!(
        fixture.serving.addresses().is_empty(),
        "strict remote acquired an IP socket"
    );
    assert!(
        connection
            .paths()
            .iter()
            .any(|p| p.is_selected() && matches!(p.remote_addr(), iroh::TransportAddr::Relay(_)))
    );
    let sibling = fixture
        .caller
        .connect_terminal_address(fixture.serving.id(), Address::NativeAuto)
        .await?;
    assert_ne!(sibling.stable_id(), connection.stable_id());
    let (mut send, mut recv) = sibling.open_bi().await?;
    send.write_all(b"sibling").await?;
    let registered = fixture.registrations.0.load(Ordering::Acquire);
    assert_eq!(registered, 2, "unexpected initial Relay registrations");
    #[cfg(feature = "peer-relay")]
    {
        fixture
            .caller
            .reset_peer_relay_route(fixture.serving.id())
            .await?;
        assert!(
            fixture
                .caller
                .connect_address(fixture.serving.id(), Address::NativeAuto)
                .await
                .is_err(),
            "invalidated native route reused its old QUIC connection"
        );
    }
    let replacement = connection
        .redial_until(tokio::time::Instant::now() + WITHIN)
        .await?;
    assert_ne!(replacement.stable_id(), connection.stable_id());
    assert!(replacement._owner.is_none());
    drop(connection);
    send.finish()?;
    let mut expected = (7u32).to_be_bytes().to_vec();
    expected.extend_from_slice(b"sibling");
    assert_eq!(
        tokio::time::timeout(WITHIN, recv.read_to_end(128)).await??,
        expected
    );
    assert!(sibling.close_reason().is_none());
    let reply = replacement
        .exchange_until(
            b"recovered",
            128,
            tokio::time::Instant::now() + WITHIN,
            false,
            true,
            || async { Ok(()) },
        )
        .await?;
    assert!(matches!(reply, Exchange::Reply(ref b) if b == b"recovered"));
    assert_eq!(
        fixture.registrations.0.load(Ordering::Acquire),
        registered,
        "native redial replaced the live Relay registration"
    );
    assert_eq!(fixture.caller.isolated_channels(), 0);
    assert_eq!(
        replacement.route_evidence().selected_executor,
        "primary_endpoint"
    );
    sibling.close(0u32.into(), b"finished");
    fixture.close(&replacement).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_node_id_failure_cannot_substitute_another_peer_or_endpoint_policy() -> Result<()> {
    let (fixture, connection) = Fixture::start_with("native_auto_direct_relay", true).await?;
    let wrong =
        PrivateStore::initialize(&fixture._directory.path().join("unrelated"))?.identity()?;
    assert!(
        fixture
            .caller
            .connect_address(wrong.id(), Address::NativeAuto)
            .await
            .is_err()
    );
    assert!(
        fixture
            .caller
            .connect_address(fixture.serving.id(), Address::Relay)
            .await
            .is_err()
    );
    assert!(
        fixture
            .caller
            .connect_address(fixture.serving.id(), Address::Ip("127.0.0.1:9".parse()?))
            .await
            .is_err()
    );
    assert!(
        fixture
            .serving
            .connect_address(fixture.caller.id(), Address::NativeAuto)
            .await
            .is_err()
    );
    let reply = connection
        .exchange_until(
            b"original peer",
            128,
            tokio::time::Instant::now() + WITHIN,
            false,
            true,
            || async { Ok(()) },
        )
        .await?;
    assert!(matches!(reply, Exchange::Reply(ref b) if b == b"original peer"));
    fixture.close(&connection).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn platform_hints_reach_native_strict_relay_without_creating_ip_or_registration() -> Result<()>
{
    let (fixture, connection) = Fixture::start_events("relay_only", false, true).await?;
    let caller = fixture.caller._network_events.as_ref().unwrap();
    let server = fixture.serving._network_events.as_ref().unwrap();
    let caller_weak = caller.weak();
    let server_weak = server.weak();
    let observed = caller.delivered();
    let registered = fixture.registrations.0.load(Ordering::Acquire);
    for _ in 0..100 {
        DirectEndpoint::notify_network_change();
    }
    tokio::time::timeout(WITHIN, async {
        while caller.delivered() == observed {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert!(fixture.caller.addresses().is_empty() && fixture.serving.addresses().is_empty());
    let reply = connection
        .exchange_until(
            b"same strict relay",
            128,
            tokio::time::Instant::now() + WITHIN,
            false,
            true,
            || async { Ok(()) },
        )
        .await?;
    assert!(matches!(reply, Exchange::Reply(ref b) if b == b"same strict relay"));
    assert_eq!(fixture.registrations.0.load(Ordering::Acquire), registered);
    assert_eq!(fixture.caller.isolated_channels(), 0);
    fixture.close(&connection).await?;
    tokio::time::timeout(WITHIN, async {
        while caller_weak.upgrade().is_some() || server_weak.upgrade().is_some() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    DirectEndpoint::notify_network_change(); // Retired endpoints have no subscriber target.
    Ok(())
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
