use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

#[derive(Default)]
struct RelayTraffic {
    frozen: AtomicBool,
    discarded_outbound: AtomicU64,
    discarded_inbound: AtomicU64,
}

async fn forward(
    mut read: impl AsyncRead + Unpin,
    mut write: impl AsyncWrite + Unpin,
    traffic: &RelayTraffic,
    discarded: &AtomicU64,
) -> std::io::Result<()> {
    let mut buffer = [0; 8192];
    loop {
        let bytes = read.read(&mut buffer).await?;
        if bytes == 0 {
            return write.shutdown().await;
        }
        if traffic.frozen.load(Ordering::Acquire) {
            discarded.fetch_add(bytes as u64, Ordering::Relaxed);
        } else {
            write.write_all(&buffer[..bytes]).await?;
        }
    }
}

/// Keep the client's TCP sockets open while suppressing relay traffic on
/// that leg. A new QUIC connection using the same leg stalls as well.
async fn relay_gate(upstream: std::net::SocketAddr) -> (String, Arc<RelayTraffic>, Aborts<()>) {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let traffic = Arc::new(RelayTraffic::default());
    let traffic_for_proxy = traffic.clone();
    let proxy = tokio::spawn(async move {
        let mut connections = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                result = listener.accept() => {
                    let (client, _) = result.unwrap();
                    let traffic = traffic_for_proxy.clone();
                    connections.spawn(async move {
                        let relay = TcpStream::connect(upstream).await?;
                        let (client_read, client_write) = client.into_split();
                        let (relay_read, relay_write) = relay.into_split();
                        tokio::try_join!(
                            forward(client_read, relay_write, &traffic, &traffic.discarded_outbound),
                            forward(relay_read, client_write, &traffic, &traffic.discarded_inbound),
                        )?;
                        Ok::<_, std::io::Error>(())
                    });
                }
                _ = connections.join_next(), if !connections.is_empty() => {}
            }
        }
    });
    (url, traffic, Aborts(Some(proxy)))
}

fn relay_mode(url: &str) -> iroh::RelayMode {
    iroh::RelayMode::Custom(
        [Arc::new(iroh::RelayConfig::from(
            url.parse::<iroh::RelayUrl>().unwrap(),
        ))]
        .into_iter()
        .collect(),
    )
}

/// Verify the offered path from a separate client so the Node endpoint
/// under test has not already learned or validated its address.
async fn local_peer() -> iroh::Endpoint {
    iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(iroh::RelayMode::Disabled)
        .alpns(vec![ALPN.to_vec()])
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap()
        .bind()
        .await
        .unwrap()
}

fn local_addrs(endpoint: &iroh::Endpoint) -> Vec<String> {
    endpoint
        .addr()
        .addrs
        .iter()
        .filter_map(|addr| match addr {
            iroh::TransportAddr::Ip(addr) => Some(addr.to_string()),
            _ => None,
        })
        .collect()
}

async fn accept(endpoint: &iroh::Endpoint) -> iroh::endpoint::Connection {
    endpoint
        .accept()
        .await
        .unwrap()
        .accept()
        .unwrap()
        .await
        .unwrap()
}

async fn prove_direct_path(server: &iroh::Endpoint) {
    let control = local_peer().await;
    let began = tokio::time::Instant::now();
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            async {
                let connection = control.connect(server.addr(), ALPN).await.unwrap();
                assert!(connection.paths().iter().any(|p| p.is_selected() && !p.is_relay()));
                let (mut send, mut recv) = connection.open_bi().await.unwrap();
                let request = Request::Ls { path: "/direct-control".into() };
                send.write_all(&proto::encode_request(&request).unwrap()).await.unwrap();
                send.finish().unwrap();
                let reply = recv.read_to_end(MAX_FRAME).await.unwrap();
                assert!(matches!(proto::decode::<Response>(&reply).unwrap(), Response::Dir { path, .. } if path == "/direct-control"));
                connection.close(0u32.into(), b"control complete");
            },
            async {
                let connection = accept(server).await;
                let (send, recv) = connection.accept_bi().await.unwrap();
                reply_to_directory(send, recv, Duration::ZERO).await;
                connection.closed().await;
            },
        );
    })
    .await
    .expect("the independent direct directory control must succeed");
    eprintln!("relay-no-ack direct control: elapsed={:?}", began.elapsed());
}

async fn reply_to_directory(
    mut send: iroh::endpoint::SendStream,
    mut recv: iroh::endpoint::RecvStream,
    delay: Duration,
) {
    let frame = recv.read_to_end(MAX_FRAME).await.unwrap();
    let Request::Ls { path } = proto::question(&frame).unwrap() else {
        panic!("expected a directory request");
    };
    tokio::time::sleep(delay).await;
    let response = proto::encode(&Response::Dir {
        path,
        entries: Vec::new(),
        truncated: false,
    })
    .unwrap();
    send.write_all(&response).await.unwrap();
    send.finish().unwrap();
}

async fn replay(freeze_relay: bool, offer_direct: bool) {
    let mut config = iroh_relay::server::ServerConfig::default();
    config.relay = Some(iroh_relay::server::RelayConfig::new((
        std::net::Ipv4Addr::LOCALHOST,
        0,
    )));
    let relay = iroh_relay::server::Server::spawn(config).await.unwrap();
    let upstream = relay.http_addr().unwrap();
    let (gated_url, traffic, _proxy) = relay_gate(upstream).await;
    let server_key = iroh::SecretKey::generate();
    let server = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .secret_key(server_key.clone())
        .relay_mode(relay_mode(&format!("http://{upstream}")))
        .alpns(vec![ALPN.to_vec()])
        .clear_ip_transports()
        .bind()
        .await
        .unwrap();
    let client = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(relay_mode(&gated_url))
        .alpns(vec![ALPN.to_vec()])
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap()
        .bind()
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(8), async {
        tokio::join!(client.online(), server.online());
    })
    .await
    .unwrap();
    let (_root, node, mut peer, _unused) =
        fixture_on_relay(server.id().to_string(), &gated_url).await;
    let (line, original) = tokio::time::timeout(Duration::from_secs(8), async {
        tokio::join!(
            node.line_to(&client, &peer, wires::Proto::Main),
            accept(&server)
        )
    })
    .await
    .unwrap();
    let line = line.map_err(|e| unreached_words(&peer.name, e)).unwrap();
    assert!(
        line.conn
            .paths()
            .iter()
            .any(|path| path.is_selected() && path.is_relay())
    );

    let warm = Request::Ls {
        path: "/before-fault".into(),
    };
    let warm_deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    let (answer, served) = tokio::join!(
        node.ask_on_line_within(&client, &peer, &warm, &line, warm_deadline),
        tokio::time::timeout(Duration::from_secs(4), async {
            let (send, recv) = original.accept_bi().await.unwrap();
            reply_to_directory(send, recv, Duration::ZERO).await;
        }),
    );
    served.unwrap();
    assert!(matches!(answer.unwrap(), Response::Dir { path, .. } if path == "/before-fault"));

    let direct = if offer_direct {
        let endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
            .secret_key(server_key)
            .relay_mode(iroh::RelayMode::Disabled)
            .alpns(vec![ALPN.to_vec()])
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .bind()
            .await
            .unwrap();
        peer.addrs = local_addrs(&endpoint);
        assert!(!peer.addrs.is_empty());
        prove_direct_path(&endpoint).await;
        let serving = tokio::spawn(async move {
            let connection = accept(&endpoint).await;
            assert!(
                connection
                    .paths()
                    .iter()
                    .any(|p| p.is_selected() && !p.is_relay())
            );
            let (send, recv) = connection.accept_bi().await.unwrap();
            reply_to_directory(send, recv, Duration::ZERO).await;
            connection.closed().await;
        });
        Some(Aborts(Some(serving)))
    } else {
        None
    };
    let retries_before = node.wires.counts.reads_retried.load(Ordering::Relaxed);
    traffic.frozen.store(freeze_relay, Ordering::Release);
    let _slow_reply = if freeze_relay {
        None
    } else {
        Some(Aborts(Some(tokio::spawn({
            let original = original.clone();
            async move {
                let (send, recv) = original.accept_bi().await.unwrap();
                reply_to_directory(send, recv, Duration::from_millis(2_750)).await;
            }
        }))))
    };
    let began = tokio::time::Instant::now();
    let request = Request::Ls {
        path: "/after-fault".into(),
    };
    let answer = node
        .ask_on_line_within(
            &client,
            &peer,
            &request,
            &line,
            began + Duration::from_secs(10),
        )
        .await;
    let elapsed = began.elapsed();
    let blocked_outbound = traffic.discarded_outbound.load(Ordering::Relaxed);
    let blocked_inbound = traffic.discarded_inbound.load(Ordering::Relaxed);
    eprintln!(
        "relay-no-ack replay: direct={offer_direct}, elapsed={elapsed:?}, dropped_out={blocked_outbound}, dropped_in={blocked_inbound}, reply={answer:?}"
    );
    let retries = node.wires.counts.reads_retried.load(Ordering::Relaxed) - retries_before;
    if freeze_relay {
        assert!(blocked_outbound > 0);
        if direct.is_some() {
            assert!(
                matches!(answer.unwrap(), Response::Dir { path, .. } if path == "/after-fault")
            );
            assert_eq!(retries, 1);
            assert!(elapsed < Duration::from_secs(4));
            assert!(line.conn.close_reason().is_none());
        } else {
            assert!(answer.is_err());
        }
    } else {
        assert_eq!(blocked_outbound, 0);
        assert!(matches!(answer.unwrap(), Response::Dir { path, .. } if path == "/after-fault"));
        assert_eq!(
            retries, 0,
            "an acknowledged request may be slow without a path failure"
        );
        assert!(elapsed >= Duration::from_millis(2_750));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_written_directory_without_ack_fails_when_its_only_relay_is_silent() {
    replay(true, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_written_directory_without_ack_recovers_on_a_live_direct_path() {
    replay(true, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_acknowledged_directory_does_not_open_a_backup_for_a_slow_reply() {
    replay(false, true).await;
}
